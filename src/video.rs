// Video playback through libmpv, loaded at runtime with libloading so the build
// never hard-depends on mpv being installed (CI ships libmpv-2.dll next to the exe).
// Frames come out through mpv's software render API ("bgr0") and are converted to
// RGBA for iced's image widget — no OpenGL interop needed.
//
// The worker thread owns the mpv handle; the UI talks to it over a command channel
// and reads stats + the latest frame from shared slots (drained on UI ticks).

use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use libloading::{Library, Symbol};

// ------------------------------------------------ libmpv C API constants ---
// Stable since libmpv 1.x/2.x (client.h / render.h).

const MPV_FORMAT_FLAG: i32 = 3;
const MPV_FORMAT_INT64: i32 = 4;
const MPV_FORMAT_DOUBLE: i32 = 5;
const MPV_EVENT_NONE: i32 = 0;
const MPV_EVENT_END_FILE: i32 = 7;
const MPV_EVENT_FILE_LOADED: i32 = 8;
const MPV_END_FILE_REASON_EOF: i32 = 0;
const MPV_END_FILE_REASON_ERROR: i32 = 4;

const MPV_RENDER_PARAM_API_TYPE: i32 = 1;
const MPV_RENDER_PARAM_SW_SIZE: i32 = 17;
const MPV_RENDER_PARAM_SW_FORMAT: i32 = 18;
const MPV_RENDER_PARAM_SW_STRIDE: i32 = 19;
const MPV_RENDER_PARAM_SW_POINTER: i32 = 20;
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

#[repr(C)]
struct MpvEndFile {
    reason: i32,
    error: i32,
}

type MpvApiVersion = unsafe extern "C" fn() -> std::os::raw::c_ulong;
type MpvSetString = unsafe extern "C" fn(MpvHandle, *const std::os::raw::c_char, *const std::os::raw::c_char) -> i32;
type MpvErrorString = unsafe extern "C" fn(i32) -> *const std::os::raw::c_char;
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
type MpvRcSetUpdate = unsafe extern "C" fn(MpvHandle, Option<unsafe extern "C" fn(*mut std::os::raw::c_void)>, *mut std::os::raw::c_void);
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
    pub tracks: Vec<VTrack>,
    pub loaded: bool,
    pub ended: bool,
    pub width: i64,
    pub height: i64,
    pub err: Option<String>,
    pub filter_error: Option<String>,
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
    Pause,
    Equalizer([f32; 10], f32),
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
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.cmd.send(VCmd::Quit);
    }
}

impl Video {
    pub fn spawn(stats: Arc<Mutex<VStats>>, frame: FrameSlot) -> Result<Video, String> {
        let (tx, rx) = std::sync::mpsc::channel::<VCmd>();
        std::thread::Builder::new()
            .name("ronova-mpv".into())
            .spawn(move || {
                if let Err(err) = worker(rx, &stats, frame) {
                    stats.lock().unwrap().err = Some(err);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Video { cmd: tx })
    }
}

fn load_libmpv() -> Result<Library, String> {
    let name = if cfg!(windows) {
        "libmpv-2.dll"
    } else if cfg!(target_os = "macos") {
        "libmpv.2.dylib"
    } else {
        "libmpv.so.2"
    };
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let local = exe.with_file_name(name);
    if cfg!(windows) || local.is_file() {
        return unsafe { Library::new(&local) }
            .map_err(|err| format!("Could not load {}: {err}", local.display()));
    }
    unsafe { Library::new(name) }.map_err(|err| format!("Could not load {name}: {err}"))
}

unsafe extern "C" fn video_update(context: *mut std::os::raw::c_void) {
    // The flag is valid until the render context is freed. The callback can
    // run on mpv's threads, where calling another mpv function can deadlock.
    let needs_frame = unsafe { &*context.cast::<AtomicBool>() };
    needs_frame.store(true, Ordering::Release);
}

// --------------------------------------------------------------- worker ---

fn worker(rx: Receiver<VCmd>, stats: &Mutex<VStats>, frame: FrameSlot) -> Result<(), String> {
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

    let lib = load_libmpv()?;
    let api_version = sym!(lib, "mpv_client_api_version", MpvApiVersion);
    if unsafe { api_version() } >> 16 != 2 {
        return Err("Ronova requires libmpv client API version 2.".into());
    }
    let mpv_set_option_string = sym!(lib, "mpv_set_option_string", MpvSetString);
    let mpv_set_property_string = sym!(lib, "mpv_set_property_string", MpvSetString);
    let mpv_error_string = sym!(lib, "mpv_error_string", MpvErrorString);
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
    let mpv_render_context_set_update_callback = sym!(lib, "mpv_render_context_set_update_callback", MpvRcSetUpdate);
    let mpv_render_context_free: MpvRcFree = sym!(lib, "mpv_render_context_free", MpvRcFree);

    unsafe {
        let mpv = mpv_create();
        if mpv.is_null() {
            return Err("mpv_create failed".into());
        }

        let set_str = |mpv: MpvHandle, k: &str, v: &str| {
            let k = CString::new(k).unwrap();
            let v = CString::new(v).unwrap();
            mpv_set_property_string(mpv, k.as_ptr(), v.as_ptr())
        };
        let error_message = |code| {
            CStr::from_ptr(mpv_error_string(code)).to_string_lossy().into_owned()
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
        let run_command = |args: &[&str]| {
            let cargs: Vec<CString> = args.iter()
                .map(|a| CString::new(*a).map_err(|_| "Invalid NUL in video path or command.".to_owned()))
                .collect::<Result<_, _>>()?;
            let mut ptrs: Vec<*const std::os::raw::c_char> = cargs.iter().map(|c| c.as_ptr()).collect();
            ptrs.push(std::ptr::null());
            let result = mpv_command(mpv, ptrs.as_ptr());
            if result < 0 { Err(error_message(result)) } else { Ok(()) }
        };

        for (name, value) in [
            ("vo", "libmpv"),
            ("idle", "yes"),
            ("keep-open", "always"),
            ("hwdec", "auto"),
            ("sub-auto", "exact"),
            ("terminal", "no"),
            ("config", "no"),
        ] {
            let name = CString::new(name).unwrap();
            let value = CString::new(value).unwrap();
            let result = mpv_set_option_string(mpv, name.as_ptr(), value.as_ptr());
            if result < 0 {
                mpv_terminate_destroy(mpv);
                return Err(format!("Could not configure libmpv: {}", error_message(result)));
            }
        }
        let initialized = mpv_initialize(mpv);
        if initialized < 0 {
            mpv_terminate_destroy(mpv);
            return Err(format!("Could not initialize libmpv: {}", error_message(initialized)));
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

        let needs_frame = AtomicBool::new(false);
        mpv_render_context_set_update_callback(
            rc,
            Some(video_update),
            (&needs_frame as *const AtomicBool).cast_mut().cast(),
        );
        let format = CString::new(SW_FORMAT).unwrap();
        let mut buffer: Vec<u32> = Vec::new();
        let mut pending_resume = 0.0;
        let mut failure = None;
        let mut last_stats = std::time::Instant::now();

        'main: loop {
            // Process commands promptly while letting the thread wait between polls.
            let paused = stats.lock().unwrap().paused;
            let commands = match rx.recv_timeout(Duration::from_millis(if paused { 100 } else { 24 })) {
                Ok(cmd) => Some(cmd).into_iter().chain(rx.try_iter()),
                Err(RecvTimeoutError::Timeout) => None.into_iter().chain(rx.try_iter()),
                Err(RecvTimeoutError::Disconnected) => break,
            };
            for cmd in commands {
                match cmd {
                    VCmd::Quit => break 'main,
                    VCmd::Open(path, volume, start_pos) => {
                        set_f64(mpv, "volume", (volume * 100.0).clamp(0.0, 130.0));
                        set_flag(mpv, "mute", volume <= 0.0);
                        pending_resume = start_pos;
                        if let Err(err) = run_command(&["loadfile", &path, "replace"]) {
                            failure = Some(format!("Could not open video: {err}"));
                            break 'main;
                        }
                    }
                    VCmd::Toggle => {
                        if let Some(p) = get_flag(mpv, "pause") {
                            set_flag(mpv, "pause", !p);
                        }
                    }
                    VCmd::Pause => set_flag(mpv, "pause", true),
                    VCmd::Equalizer(bands, preamp) => {
                        let chain = equalizer_filter(bands, preamp);
                        if let Err(error) = run_command(&["af", "set", &chain]) {
                            stats.lock().unwrap().filter_error = Some(format!("Video equalizer: {error}"));
                        }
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
                        let _ = run_command(&["sub-add", &p, "select"]);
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
                    if pending_resume > 5.0 {
                        set_f64(mpv, "time-pos", pending_resume);
                        pending_resume = 0.0;
                    }
                    let mut st = stats.lock().unwrap();
                    st.loaded = true;
                    st.duration = get_f64(mpv, "duration").unwrap_or(0.0);
                    st.width = get_i64(mpv, "width").unwrap_or(0);
                    st.height = get_i64(mpv, "height").unwrap_or(0);
                }
                if id == MPV_EVENT_END_FILE {
                    if let Some(end) = (*ev).data.cast::<MpvEndFile>().as_ref() {
                        if end.reason == MPV_END_FILE_REASON_EOF {
                            stats.lock().unwrap().ended = true;
                        } else if end.reason == MPV_END_FILE_REASON_ERROR {
                            failure = Some(format!("Could not play video: {}", error_message(end.error)));
                            break 'main;
                        }
                    }
                }
            }

            // ---- stats (4x/sec is plenty; the UI reads the slot) ----
            if last_stats.elapsed() >= Duration::from_millis(200) {
                last_stats = std::time::Instant::now();
                let mut st = stats.lock().unwrap();
                if let Some(t) = get_f64(mpv, "time-pos") {
                    st.time = t;
                }
                if st.duration <= 0.0 {
                    st.duration = get_f64(mpv, "duration").unwrap_or(0.0);
                }
                st.paused = get_flag(mpv, "pause").unwrap_or(st.paused);
                st.ended = get_flag(mpv, "eof-reached").unwrap_or(st.ended);
                if let Some(json) = get_str(mpv, "track-list") {
                    st.tracks = parse_tracks(&json);
                }
            }

            if stats.lock().unwrap().loaded && needs_frame.swap(false, Ordering::AcqRel) {
                if let (Some(width), Some(height)) = (get_i64(mpv, "width"), get_i64(mpv, "height")) {
                    if width > 0 && height > 0 {
                        // Bound both dimensions and keep the target pointer aligned to a pixel.
                        let scale = (MAX_FRAME_W as f64 / width.max(height) as f64).min(1.0);
                        let out_w = ((width as f64 * scale) as usize).max(1);
                        let out_h = ((height as f64 * scale) as usize).max(1);
                        buffer.resize(out_w * out_h, 0);
                        let mut stride = out_w * std::mem::size_of::<u32>();
                        let mut size = [out_w as i32, out_h as i32];
                        let mut params = [
                            MpvRenderParam { ty: MPV_RENDER_PARAM_SW_SIZE, data: size.as_mut_ptr().cast() },
                            MpvRenderParam { ty: MPV_RENDER_PARAM_SW_FORMAT, data: format.as_ptr().cast_mut().cast() },
                            MpvRenderParam { ty: MPV_RENDER_PARAM_SW_STRIDE, data: (&mut stride as *mut usize).cast() },
                            MpvRenderParam { ty: MPV_RENDER_PARAM_SW_POINTER, data: buffer.as_mut_ptr().cast() },
                            MpvRenderParam { ty: 0, data: std::ptr::null_mut() },
                        ];
                        let result = mpv_render_context_render(rc, params.as_mut_ptr());
                        if result < 0 {
                            failure = Some(format!("Could not render video: {}", error_message(result)));
                            break;
                        }
                        let rgba = buffer.iter().flat_map(|pixel| {
                            let [b, g, r, _] = pixel.to_ne_bytes();
                            [r, g, b, 255]
                        }).collect::<Vec<_>>();
                        let handle =
                            iced::widget::image::Handle::from_rgba(out_w as u32, out_h as u32, rgba);
                        *frame.0.lock().unwrap() = Some(handle);
                    }
                }
            }
        }

        mpv_render_context_set_update_callback(rc, None, std::ptr::null_mut());
        mpv_render_context_free(rc);
        mpv_terminate_destroy(mpv);
        if let Some(err) = failure {
            return Err(err);
        }
    }
    Ok(())
}

fn equalizer_filter(bands: [f32; 10], preamp: f32) -> String {
    let mut filters = Vec::new();
    if preamp.abs() > 0.01 {
        filters.push(format!("volume={preamp:.2}dB"));
    }
    for (frequency, gain) in crate::models::EQ_FREQS.iter().zip(bands) {
        if gain.abs() > 0.01 {
            filters.push(format!("equalizer=f={frequency}:t=o:w=1:g={gain:.2}"));
        }
    }
    if filters.is_empty() { String::new() } else { format!("lavfi=[{}]", filters.join(",")) }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore = "requires libmpv 2 and RONOVA_TEST_VIDEO pointing to a clip at least 5s long"]
    fn load_render_seek_and_close() {
        let path = std::env::var("RONOVA_TEST_VIDEO").expect("provide an absolute video path");
        let stats = Arc::new(Mutex::new(VStats::default()));
        let frame = FrameSlot(Arc::new(Mutex::new(None)));
        let (commands, rx) = std::sync::mpsc::channel();
        let worker_stats = stats.clone();
        let worker_frame = frame.clone();
        let thread = std::thread::spawn(move || {
            let result = worker(rx, &worker_stats, worker_frame);
            if let Err(err) = &result {
                worker_stats.lock().unwrap().err = Some(err.clone());
            }
            result
        });

        let wait_for = |predicate: &dyn Fn(&VStats) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(6);
            loop {
                let snapshot = stats.lock().unwrap().clone();
                assert!(snapshot.err.is_none(), "{:?}", snapshot.err);
                if predicate(&snapshot) {
                    break;
                }
                assert!(Instant::now() < deadline, "Timed out: {snapshot:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };

        let mut bands = [0.0; 10];
        bands[3] = 3.0;
        commands.send(VCmd::Equalizer(bands, -2.0)).unwrap();
        commands.send(VCmd::Open(path, 0.0, 0.0)).unwrap();
        wait_for(&|st| st.loaded && st.duration >= 5.0 && frame.0.lock().unwrap().is_some());
        assert!(stats.lock().unwrap().filter_error.is_none());
        commands.send(VCmd::Equalizer([0.0; 10], 0.0)).unwrap();
        commands.send(VCmd::Toggle).unwrap();
        wait_for(&|st| st.paused);
        assert!(stats.lock().unwrap().filter_error.is_none());
        frame.0.lock().unwrap().take();
        commands.send(VCmd::Seek(2.5)).unwrap();
        wait_for(&|st| (st.time - 2.5).abs() < 0.3 && frame.0.lock().unwrap().is_some());
        commands.send(VCmd::Quit).unwrap();
        thread.join().unwrap().unwrap();
    }
}
