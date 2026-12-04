// Video playback through libmpv, loaded at runtime with libloading so the build
// never hard-depends on mpv being installed (CI ships libmpv-2.dll next to the exe).
// Frames come out through mpv's software render API ("bgr0") and are converted to
// RGBA for iced's image widget — no OpenGL interop needed.
//
// The worker thread owns the mpv handle; the UI talks to it over a command channel
// and reads stats + the latest frame from shared slots (drained on UI ticks).

use std::ffi::{CStr, CString};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use libloading::{Library, Symbol};

// ------------------------------------------------ libmpv C API constants ---
// Stable since libmpv 1.x/2.x (client.h / render.h).

const MPV_FORMAT_STRING: i32 = 1;
const MPV_FORMAT_FLAG: i32 = 3;
const MPV_FORMAT_INT64: i32 = 4;
const MPV_FORMAT_DOUBLE: i32 = 5;
const MPV_EVENT_NONE: i32 = 0;
const MPV_EVENT_END_FILE: i32 = 7;
const MPV_EVENT_FILE_LOADED: i32 = 8;
const MPV_END_FILE_REASON_EOF: i32 = 0;

const MPV_RENDER_PARAM_API_TYPE: i32 = 1;
const MPV_RENDER_PARAM_SW_SIZE: i32 = 12;
const MPV_RENDER_PARAM_SW_FORMAT: i32 = 13;
const MPV_RENDER_PARAM_SW_STRIDE: i32 = 14;
const MPV_RENDER_PARAM_SW_POINTER: i32 = 15;
const MPV_RENDER_API_TYPE_SW: &str = "sw";
const SW_FORMAT: &str = "bgr0";

const MAX_FRAME_W: i64 = 1280;

#[repr(C)]
struct MpvRenderParam {
    ty: i32,
    data: *mut std::os::raw::c_void,
}

#[repr(C)]
struct MpvEvent {
    event_id: i32,
    error: i32,
    reply_userdata: u64,
    data: *mut std::os::raw::c_void,
}

type MpvHandle = *mut std::os::raw::c_void;
type MpvCreate = unsafe extern "C" fn() -> MpvHandle;
type MpvInit = unsafe extern "C" fn(MpvHandle) -> i32;
type MpvTerm = unsafe extern "C" fn(MpvHandle);
type MpvCommand = unsafe extern "C" fn(MpvHandle, *const *const std::os::raw::c_char) -> i32;
type MpvSetProp = unsafe extern "C" fn(MpvHandle, *const std::os::raw::c_char, i32, *mut std::os::raw::c_void) -> i32;
type MpvGetProp = unsafe extern "C" fn(MpvHandle, *const std::os::raw::c_char, i32, *mut std::os::raw::c_void) -> i32;
type MpvGetStr = unsafe extern "C" fn(MpvHandle, *const std::os::raw::c_char) -> *mut std::os::raw::c_char;
type MpvFree = unsafe extern "C" fn(*mut std::os::raw::c_void);
type MpvWaitEvent = unsafe extern "C" fn(MpvHandle, f64) -> *mut MpvEvent;
type MpvRcCreate = unsafe extern "C" fn(*mut MpvHandle, MpvHandle, *mut MpvRenderParam) -> i32;
type MpvRcRender = unsafe extern "C" fn(*mut std::os::raw::c_void, *mut MpvRenderParam) -> i32;
type MpvRcFree = unsafe extern "C" fn(*mut std::os::raw::c_void);

// ------------------------------------------------------------ public API ---

#[derive(Clone, Debug)]
pub struct VTrack {
    pub id: i64,
    pub kind: String, // "audio" | "sub"
    pub label: String,
    pub selected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct VStats {
    pub time: f64,
    pub duration: f64,
    pub paused: bool,
    pub speed: f64,
    pub tracks: Vec<VTrack>,
    pub loaded: bool,
    pub ended: bool,
    pub width: i64,
    pub height: i64,
    pub err: Option<String>,
}

/// A frame-slot wrapper (so the App can hold it without needing Debug on Handle).
#[derive(Clone)]
pub struct FrameSlot(pub Arc<Mutex<Option<iced::widget::image::Handle>>>);
impl std::fmt::Debug for FrameSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FrameSlot")
    }
}

#[derive(Debug)]
pub enum VCmd {
    Open(String, f64, f64), // path, volume 0..1, resume position
    Toggle,
    Pause(bool),
    Seek(f64),
    SeekBy(f64),
    Speed(f64),
    Volume(f64),
    AddSub(String),
    SelectAudio(i64),
    SelectSub(i64),
    Quit,
}

pub struct Video {
    pub cmd: Sender<VCmd>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.cmd.send(VCmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Video {
    /// Spawn the mpv worker. Err(msg) when no usable libmpv was found.
    pub fn spawn(stats: Arc<Mutex<VStats>>, frame: FrameSlot) -> Result<Video, String> {
        let (tx, rx) = std::sync::mpsc::channel::<VCmd>();
        let stats2 = Arc::clone(&stats);
        let stats3 = Arc::clone(&stats);
        let frame2 = FrameSlot(Arc::clone(&frame.0));
        let handle = std::thread::Builder::new()
            .name("ronova-mpv".into())
            .spawn(move || {
                if let Err(e) = worker(rx, stats2, frame2) {
                    *stats3.lock().unwrap() = VStats { err: Some(e), ..Default::default() };
                }
            })
            .map_err(|e| e.to_string())?;
        // The worker reports setup failures through the stats slot; check after a short wait.
        std::thread::sleep(Duration::from_millis(200));
        if let Some(err) = stats.lock().unwrap().err.clone() {
            return Err(err);
        }
        Ok(Video { cmd: tx, thread: Some(handle) })
    }
}

fn find_libmpv() -> Option<std::path::PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["libmpv-2.dll", "libmpv.dll"]
    } else if cfg!(target_os = "macos") {
        &["libmpv.2.dylib", "libmpv.dylib"]
    } else {
        &["libmpv.so.2", "libmpv.so"]
    };
    // 1) next to the executable, 2) working dir, 3) system search path
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for n in names {
                let p = dir.join(n);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    for n in names {
        let p = std::path::Path::new(n);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

// --------------------------------------------------------------- worker ---

fn worker(rx: Receiver<VCmd>, stats: Arc<Mutex<VStats>>, frame: FrameSlot) -> Result<(), String> {
    macro_rules! sym {
        ($libname:ident, $name:literal, $ty:ty) => {{
            let f: Symbol<$ty> = unsafe {
                $libname
                    .get(concat!($name, "\0").as_bytes())
                    .map_err(|e| format!("missing symbol {}: {}", $name, e))?
            };
            *f
        }};
    }

    let path = find_libmpv().ok_or_else(|| {
        "libmpv was not found. Put libmpv-2.dll next to Ronova.exe — the installer and the portable zip both ship it.".to_string()
    })?;
    let lib = unsafe { Library::new(&path) }.map_err(|e| format!("Could not load {}: {e}", path.display()))?;

    let mpv_create: MpvCreate = sym!(lib, "mpv_create", MpvCreate);
    let mpv_initialize: MpvInit = sym!(lib, "mpv_initialize", MpvInit);
    let mpv_terminate_destroy: MpvTerm = sym!(lib, "mpv_terminate_destroy", MpvTerm);
    let mpv_command: MpvCommand = sym!(lib, "mpv_command", MpvCommand);
    let mpv_set_property: MpvSetProp = sym!(lib, "mpv_set_property", MpvSetProp);
    let mpv_get_property: MpvGetProp = sym!(lib, "mpv_get_property", MpvGetProp);
    let mpv_get_property_string: MpvGetStr = sym!(lib, "mpv_get_property_string", MpvGetStr);
    let mpv_free: MpvFree = sym!(lib, "mpv_free", MpvFree);
    let mpv_wait_event: MpvWaitEvent = sym!(lib, "mpv_wait_event", MpvWaitEvent);
    let mpv_render_context_create: MpvRcCreate = sym!(lib, "mpv_render_context_create", MpvRcCreate);
    let mpv_render_context_render: MpvRcRender = sym!(lib, "mpv_render_context_render", MpvRcRender);
    let mpv_render_context_free: MpvRcFree = sym!(lib, "mpv_render_context_free", MpvRcFree);

    unsafe {
        let mpv = mpv_create();
        if mpv.is_null() {
            return Err("mpv_create failed".into());
        }

        let set_str = |mpv: MpvHandle, k: &str, v: &str| {
            let k = CString::new(k).unwrap();
            let v = CString::new(v).unwrap();
            mpv_set_property(mpv, k.as_ptr(), MPV_FORMAT_STRING, v.as_ptr() as *mut _);
        };
        let set_flag = |mpv: MpvHandle, k: &str, v: bool| {
            let k = CString::new(k).unwrap();
            let mut val: i32 = v as i32;
            mpv_set_property(mpv, k.as_ptr(), MPV_FORMAT_FLAG, &mut val as *mut i32 as *mut _);
        };
        let set_f64 = |mpv: MpvHandle, k: &str, v: f64| {
            let k = CString::new(k).unwrap();
            let mut val = v;
            mpv_set_property(mpv, k.as_ptr(), MPV_FORMAT_DOUBLE, &mut val as *mut f64 as *mut _);
        };
        let get_f64 = |mpv: MpvHandle, name: &str| -> Option<f64> {
            let k = CString::new(name).unwrap();
            let mut v: f64 = 0.0;
            if mpv_get_property(mpv, k.as_ptr(), MPV_FORMAT_DOUBLE, &mut v as *mut f64 as *mut _) == 0 {
                Some(v)
            } else {
                None
            }
        };
        let get_flag = |mpv: MpvHandle, name: &str| -> Option<bool> {
            let k = CString::new(name).unwrap();
            let mut v: i32 = 0;
            if mpv_get_property(mpv, k.as_ptr(), MPV_FORMAT_FLAG, &mut v as *mut i32 as *mut _) == 0 {
                Some(v != 0)
            } else {
                None
            }
        };
        let get_i64 = |mpv: MpvHandle, name: &str| -> Option<i64> {
            let k = CString::new(name).unwrap();
            let mut v: i64 = 0;
            if mpv_get_property(mpv, k.as_ptr(), MPV_FORMAT_INT64, &mut v as *mut i64 as *mut _) == 0 {
                Some(v)
            } else {
                None
            }
        };
        let get_str = |mpv: MpvHandle, name: &str| -> Option<String> {
            let k = CString::new(name).unwrap();
            let p = mpv_get_property_string(mpv, k.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p as *const std::os::raw::c_char).to_string_lossy().into_owned();
            mpv_free(p as *mut _);
            Some(s)
        };
        let run_command = |mpv: MpvHandle, args: Vec<&str>| {
            let cargs: Vec<CString> = args.iter().map(|a| CString::new(*a).unwrap()).collect();
            let mut ptrs: Vec<*const std::os::raw::c_char> = cargs.iter().map(|c| c.as_ptr()).collect();
            ptrs.push(std::ptr::null());
            mpv_command(mpv, ptrs.as_ptr())
        };

        set_str(mpv, "vo", "libmpv");
        set_str(mpv, "idle", "yes");
        set_str(mpv, "keep-open", "always");
        set_str(mpv, "hwdec", "auto");
        set_str(mpv, "volume", "100");
        set_str(mpv, "mute", "no");
        set_str(mpv, "sub-auto", "no");
        set_str(mpv, "terminal", "no");
        if mpv_initialize(mpv) != 0 {
            mpv_terminate_destroy(mpv);
            return Err("mpv_initialize failed".into());
        }

        // software render context
        let api = CString::new(MPV_RENDER_API_TYPE_SW).unwrap();
        let mut params = [
            MpvRenderParam { ty: MPV_RENDER_PARAM_API_TYPE, data: api.as_ptr() as *mut _ },
            MpvRenderParam { ty: 0, data: std::ptr::null_mut() },
        ];
        let mut rc: MpvHandle = std::ptr::null_mut();
        if mpv_render_context_create(&mut rc, mpv, params.as_mut_ptr()) != 0 {
            mpv_terminate_destroy(mpv);
            return Err("mpv software rendering is unavailable in this libmpv build.".into());
        }

        // render target buffer
        let mut out_w: usize = 960;
        let mut out_h: usize = 540;
        let mut buf: Vec<u8> = vec![0; out_w * out_h * 4];

        let mut has_file = false;
        let mut last_stats = 0u64;
        let start = std::time::Instant::now();

        'main: loop {
            // ---- commands ----
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    VCmd::Quit => break 'main,
                    VCmd::Open(path, volume, start_pos) => {
                        has_file = true;
                        set_f64(mpv, "volume", (volume * 100.0).clamp(0.0, 130.0));
                        set_flag(mpv, "mute", volume <= 0.0);
                        if start_pos > 5.0 {
                            set_str(mpv, "start", &format!("{}", start_pos));
                        }
                        run_command(mpv, vec!["loadfile", &path, "replace"]);
                        let mut st = stats.lock().unwrap();
                        st.ended = false;
                        st.loaded = false;
                    }
                    VCmd::Toggle => {
                        if let Some(p) = get_flag(mpv, "pause") {
                            set_flag(mpv, "pause", !p);
                        }
                    }
                    VCmd::Pause(p) => {
                        set_flag(mpv, "pause", p);
                    }
                    VCmd::Seek(t) => {
                        set_f64(mpv, "time-pos", t.max(0.0));
                    }
                    VCmd::SeekBy(d) => {
                        if let Some(t) = get_f64(mpv, "time-pos") {
                            set_f64(mpv, "time-pos", (t + d).max(0.0));
                        }
                    }
                    VCmd::Speed(s) => {
                        set_f64(mpv, "speed", s);
                    }
                    VCmd::Volume(v) => {
                        set_f64(mpv, "volume", (v * 100.0).clamp(0.0, 130.0));
                        set_flag(mpv, "mute", v <= 0.0);
                        ()
                    }
                    VCmd::AddSub(p) => {
                        run_command(mpv, vec!["sub-add", &p, "select"]);
                    }
                    VCmd::SelectAudio(id) => {
                        set_str(mpv, "aid", &id.to_string());
                    }
                    VCmd::SelectSub(id) => {
                        set_str(mpv, "sid", &id.to_string());
                    }
                }
            }

            // ---- events ----
            loop {
                let ev = mpv_wait_event(mpv, 0.0);
                if ev.is_null() {
                    break;
                }
                let id = (*ev).event_id;
                if id == MPV_EVENT_NONE {
                    break;
                }
                if id == MPV_EVENT_FILE_LOADED {
                    let mut st = stats.lock().unwrap();
                    st.loaded = true;
                    st.duration = get_f64(mpv, "duration").unwrap_or(0.0);
                    st.width = get_i64(mpv, "width").unwrap_or(0);
                    st.height = get_i64(mpv, "height").unwrap_or(0);
                }
                if id == MPV_EVENT_END_FILE {
                    let reason = if (*ev).data.is_null() { -1 } else { *((*ev).data as *const i32) };
                    if reason == MPV_END_FILE_REASON_EOF {
                        stats.lock().unwrap().ended = true;
                    }
                }
            }

            // ---- stats (4x/sec is plenty; the UI reads the slot) ----
            let now_ms = start.elapsed().as_millis() as u64;
            if now_ms.saturating_sub(last_stats) > 250 {
                last_stats = now_ms;
                let mut st = stats.lock().unwrap();
                if let Some(t) = get_f64(mpv, "time-pos") {
                    st.time = t;
                }
                if st.duration <= 0.0 {
                    st.duration = get_f64(mpv, "duration").unwrap_or(0.0);
                }
                st.paused = get_flag(mpv, "pause").unwrap_or(st.paused);
                st.speed = get_f64(mpv, "speed").unwrap_or(st.speed);
                if let Some(json) = get_str(mpv, "track-list") {
                    st.tracks = parse_tracks(&json);
                }
            }

            // ---- render a frame (~25 fps when playing) ----
            let paused = stats.lock().unwrap().paused;
            if has_file && !paused {
                if let (Some(w), Some(h)) = (get_i64(mpv, "width"), get_i64(mpv, "height")) {
                    if w > 0 && h > 0 {
                        let tw = w.min(MAX_FRAME_W) as usize;
                        let th = (((h * tw as i64) / w.max(1)).max(1)) as usize;
                        if tw != out_w || th != out_h {
                            out_w = tw;
                            out_h = th;
                            buf = vec![0; out_w * out_h * 4];
                        }
                        let mut stride = (out_w * 4) as i32;
                        let mut size = [out_w as i32, out_h as i32];
                        let fmt = CString::new(SW_FORMAT).unwrap();
                        let mut rparams = [
                            MpvRenderParam { ty: MPV_RENDER_PARAM_SW_SIZE, data: size.as_mut_ptr() as *mut _ },
                            MpvRenderParam { ty: MPV_RENDER_PARAM_SW_FORMAT, data: fmt.as_ptr() as *mut _ },
                            MpvRenderParam { ty: MPV_RENDER_PARAM_SW_STRIDE, data: &mut stride as *mut i32 as *mut _ },
                            MpvRenderParam { ty: MPV_RENDER_PARAM_SW_POINTER, data: buf.as_mut_ptr() as *mut _ },
                            MpvRenderParam { ty: 0, data: std::ptr::null_mut() },
                        ];
                        let r = mpv_render_context_render(rc, rparams.as_mut_ptr());
                        if r == 0 {
                            // bgr0 -> rgba in place
                            for px in buf.chunks_exact_mut(4) {
                                px.swap(0, 2);
                                px[3] = 255;
                            }
                            let handle =
                                iced::widget::image::Handle::from_rgba(out_w as u32, out_h as u32, buf.clone());
                            *frame.0.lock().unwrap() = Some(handle);
                        }
                    }
                }
            }

            std::thread::sleep(Duration::from_millis(40));
        }

        if !rc.is_null() {
            mpv_render_context_free(rc);
        }
        mpv_terminate_destroy(mpv);
        stats.lock().unwrap().loaded = false;
    }
    Ok(())
}

fn parse_tracks(json: &str) -> Vec<VTrack> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let mut out = vec![];
    if let Some(arr) = v.as_array() {
        for t in arr {
            let ty = t.get("type").and_then(|x| x.as_str()).unwrap_or("");
            if ty != "audio" && ty != "sub" {
                continue;
            }
            let id = t.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
            let lang = t.get("lang").and_then(|x| x.as_str()).unwrap_or("");
            let title = t.get("title").and_then(|x| x.as_str()).unwrap_or("");
            let mut label = if title.is_empty() { lang.to_string() } else { title.to_string() };
            if label.is_empty() {
                label = format!("Track {id}");
            }
            let selected = t.get("selected").and_then(|x| x.as_bool()).unwrap_or(false);
            out.push(VTrack { id, kind: ty.to_string(), label, selected });
        }
    }
    out
}
