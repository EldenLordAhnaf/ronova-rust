// The iced application: state + update logic. This is the direct port of
// src/store.tsx (with every bug fix from the final TS revision):
//   - load() skips dead IDs and never dead-ends Next/Previous
//   - queues started from a playlist stay in sync with it (queue_src)
//   - prev() always navigates back (no >3 s restart), shuffle history only holds real tracks
//   - the error auto-skip is bounded by a streak counter (no infinite loops)
//   - the playing track is never interrupted by playlist edits

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::futures::{channel::mpsc::UnboundedReceiver, lock::Mutex as AsyncMutex, stream, StreamExt};
use iced::Task;
use iced::window;

use crate::{convert, desktop};
use crate::library::{self, Db, LibraryIndex, OpenRequest};
use crate::models::*;
use crate::player::{self, Player};
use crate::video::{self, FrameSlot, VStats, Video};

// tiny xorshift so we don't need a rand crate for shuffle
static RNG: AtomicU64 = AtomicU64::new(0x9E3779B97F4A7C15);
fn rnd(n: usize) -> usize {
    if n <= 1 {
        return 0;
    }
    let mut x = RNG.load(Ordering::Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    RNG.store(x, Ordering::Relaxed);
    (x as usize) % n
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Music,
    Videos,
    Convert,
}

#[derive(Clone, Debug, PartialEq)]
pub enum View {
    MusicPlaying,
    MusicEq,
    MusicFavourites,
    Albums,
    Album(String),
    Artists,
    Artist(String),
    Songs,
    Playlists,
    Playlist(String),
    Videos,
    VideoPlaying,
    VideoFolders,
    VideoFolder(String),
    VideoEq,
    VideoFavourites,
    Convert,
    Settings,
}

impl View {
    fn tab(&self) -> Option<Tab> {
        match self {
            Self::Videos | Self::VideoPlaying | Self::VideoFolders | Self::VideoFolder(_)
            | Self::VideoEq | Self::VideoFavourites => Some(Tab::Videos),
            Self::Convert => Some(Tab::Convert),
            Self::Settings => None,
            _ => Some(Tab::Music),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Tick,
    VideoTick,
    Desktop(desktop::Event),
    WindowClose(window::Id),
    NoOp,
    RawEvent(RawEvent),
    // playback
    PlayList(Vec<String>, usize, Option<String>),
    PlayLibraryTrack(String),
    Toggle,
    Next(bool),
    Prev,
    SeekTo(f64),
    SetVolume(f32),
    Patch(Patch),
    SetEqBand(usize, f32),
    SetPreamp(f32),
    Enqueue(String),
    QueueRemove(usize),
    // navigation
    Go(View),
    SwitchTab(Tab),
    Favourite(Tab, String),
    CompactMusic(bool),
    VideoEqBand(usize, f32),
    VideoPreamp(f32),
    VideoEqPreset([f32; 10], f32),
    #[cfg(windows)]
    ConvertPickFiles,
    ConvertAdd(Vec<std::path::PathBuf>),
    ConvertInput(String),
    ConvertAddInput,
    #[cfg(windows)]
    ConvertPickFolder,
    ConvertOutput(String),
    ConvertPreset(convert::Preset),
    ConvertStart,
    ConvertCancel,
    ConvertClear,
    Search(String),
    LibraryPage(usize),
    ToggleQueue,
    ToggleFull,
    // playlists
    PlaylistModal(Option<String>), // open for track id / close
    NewPlaylistName(String),
    PlaylistCreate,
    PlaylistDelete(String),
    PlaylistAdd(String, String),
    PlaylistRemoveTrack(String, String),
    // library
    PickFolders,
    ScanStart(Vec<String>),
    RemoveFolder(String),
    RescanAll,
    ClearLibrary,
    Reveal(String),
    // videos
    OpenVideo(VideoItem),
    VideoClose,
    VideoToggle,
    VideoSeek(f64),
    VideoSeekBy(f64),
    VideoSpeed(f64),
    VideoSub(i64),
    VideoAudio(i64),
    PickSubtitle,
    AddSubtitle(String),
    VideoMarker,
    VideoFullscreen,
    VideoPanel(usize),
    // misc
    OpenDataFolder,
}

#[derive(Clone, Debug)]
pub enum Patch {
    Shuffle(bool),
    Repeat(Repeat),
    Theme(String),
    #[cfg(windows)]
    CloseToTray(bool),
    Dsp(String),
    Viz(String),
}

/// Raw UI events from the subscription (keyboard + drag&drop). The subscription
/// cannot capture app state, so interpretation happens in update().
#[derive(Clone, Debug)]
pub enum RawEvent {
    Key(iced::keyboard::Key),
    Dropped(std::path::PathBuf),
}

#[derive(Clone)]
pub struct VizData {
    pub freq: Vec<f32>,
    pub wave: Vec<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct ScanUi {
    pub label: String,
    pub done: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Default)]
pub struct VideoUi {
    pub t: f64,
    pub d: f64,
    pub paused: bool,
    pub rate: f64,
    pub panel: usize, // 0 none, 1 eq, 2 subs, 3 speed, 4 audio, 5 markers
}

type Cover = iced::widget::image::Handle;

pub struct App {
    pub db: Db,
    pub player: Player,
    pub player_rx: Receiver<player::Event>,
    desktop_events: Arc<AsyncMutex<UnboundedReceiver<desktop::Event>>>,
    #[cfg(windows)]
    tray_icon: Option<tray_icon::TrayIcon>,
    pub hidden: bool,
    external_selection: VecDeque<OpenRequest>,
    open_after: Option<Instant>,
    next_video: VecDeque<OpenRequest>,
    after_videos: Vec<OpenRequest>,
    pub scan_result_rx: Option<Receiver<Result<library::ScanResult, String>>>,
    pub scan_progress_rx: Option<Receiver<(usize, usize)>>,
    queued_scan: Vec<String>,
    pub version: &'static str,

    pub tracks: Vec<Track>,
    pub videos: Vec<VideoItem>,
    pub playlists: Vec<Playlist>,
    pub folders: Vec<String>,
    covers: RefCell<VecDeque<(String, Option<Cover>)>>,
    pub library_index: LibraryIndex,
    pub library_page: usize,
    pub settings: Settings,

    pub view: View,
    pub tab: Tab,
    music_view: View,
    video_view: View,
    pub query: String,
    pub music_favourites: HashSet<String>,
    pub video_favourites: HashSet<String>,
    pub converter: convert::Converter,
    quit_after_conversion: bool,

    pub queue: Vec<String>,
    pub qi: i32,
    pub queue_src: Option<String>,
    pub hist: Vec<usize>,
    pub err_streak: u32,
    pub playing: bool,
    pub time: f64,
    pub dur: f64,
    pub queue_open: bool,

    pub video: Option<VideoItem>,
    pub video_ctl: Option<Video>,
    pub video_stats: Arc<Mutex<VStats>>,
    pub video_frame: FrameSlot,
    pub video_ui: VideoUi,
    pub video_fullscreen: bool,
    pub last_video_save: Instant,

    pub scan: Option<ScanUi>,
    pub toast: Option<(String, Instant)>,
    pub pending_auto_next: Option<Instant>,
    pub pending_play_after_scan: Option<Vec<String>>,
    pub playlist_picker: Option<String>,
    pub new_playlist_name: String,
    pub lyrics: Vec<(f64, String)>,
    pub viz: Arc<Mutex<VizData>>,
}

impl App {
    pub fn init(
        desktop_events: UnboundedReceiver<desktop::Event>,
    ) -> (App, Task<Msg>) {
        let db = Db::open().expect("could not open the Ronova library database");
        let tracks = db.all_tracks();
        let videos = db.all_videos();
        let playlists = db.all_playlists();
        let folders = db.kv_get::<Vec<String>>("folders").unwrap_or_default();
        let settings: Settings = db.kv_get("settings").unwrap_or_default();
        let library_index = LibraryIndex::new(&tracks);
        let music_favourites = db.kv_get("music_favourites").unwrap_or_default();
        let video_favourites = db.kv_get("video_favourites").unwrap_or_default();

        let (player, player_rx) = Player::new();
        player.set_volume(settings.volume);
        player.set_eq(settings.eq, settings.preamp);

        let app = App {
            db,
            player,
            player_rx,
            desktop_events: Arc::new(AsyncMutex::new(desktop_events)),
            #[cfg(windows)]
            tray_icon: None,
            hidden: false,
            external_selection: VecDeque::new(),
            open_after: None,
            next_video: VecDeque::new(),
            after_videos: Vec::new(),
            scan_result_rx: None,
            scan_progress_rx: None,
            queued_scan: Vec::new(),
            version: env!("CARGO_PKG_VERSION"),
            tracks,
            videos,
            playlists,
            folders,
            covers: RefCell::new(VecDeque::new()),
            library_index,
            library_page: 0,
            settings,
            view: View::Songs,
            tab: Tab::Music,
            music_view: View::Songs,
            video_view: View::Videos,
            query: String::new(),
            music_favourites,
            video_favourites,
            converter: convert::Converter::default(),
            quit_after_conversion: false,
            queue: vec![],
            qi: -1,
            queue_src: None,
            hist: vec![],
            err_streak: 0,
            playing: false,
            time: 0.0,
            dur: 0.0,
            queue_open: false,
            video: None,
            video_ctl: None,
            video_stats: Arc::new(Mutex::new(VStats::default())),
            video_frame: FrameSlot(Arc::new(Mutex::new(None))),
            video_ui: VideoUi::default(),
            video_fullscreen: false,
            last_video_save: Instant::now(),
            scan: None,
            toast: None,
            pending_auto_next: None,
            pending_play_after_scan: None,
            playlist_picker: None,
            new_playlist_name: String::new(),
            lyrics: vec![],
            viz: Arc::new(Mutex::new(VizData { freq: vec![0.0; 64], wave: vec![0.0; 64] })),
        };
        (app, Task::none())
    }

    #[cfg(windows)]
    pub fn with_tray(mut self, tray: Result<tray_icon::TrayIcon, Box<dyn std::error::Error>>) -> Self {
        match tray {
            Ok(icon) => self.tray_icon = Some(icon),
            Err(err) => self.toast(format!("The Windows tray is unavailable: {err}")),
        }
        self
    }

    #[cfg(windows)]
    pub fn tray_available(&self) -> bool {
        self.tray_icon.is_some()
    }

    fn restore_window(&mut self) -> Task<Msg> {
        let was_hidden = self.hidden;
        self.hidden = false;
        window::get_latest().then(move |id| {
            let Some(id) = id else { return Task::none() };
            let show = if was_hidden { window::change_mode(id, window::Mode::Windowed) } else { Task::none() };
            show.chain(window::minimize(id, false)).chain(window::gain_focus(id))
        })
    }

    fn exit(&mut self) -> Task<Msg> {
        self.close_video(true);
        if self.converter.batch.is_some() {
            self.quit_after_conversion = true;
            self.converter.cancel();
            return Task::none();
        }
        iced::exit()
    }

    fn navigate(&mut self, view: View) {
        if self.view == view {
            return;
        }
        let tab = view.tab().unwrap_or(self.tab);
        if self.tab == Tab::Videos && tab != Tab::Videos {
            if let Some(video) = &self.video_ctl {
                let _ = video.cmd.send(video::VCmd::Pause);
            }
            self.save_video_position();
        }
        self.tab = tab;
        match view.tab() {
            Some(Tab::Music) => self.music_view = view.clone(),
            Some(Tab::Videos) => self.video_view = view.clone(),
            _ => {}
        }
        self.view = view;
        self.query.clear();
        self.library_page = 0;
        self.queue_open = false;
        self.player.set_analyser(self.viz_visible() && self.playing);
    }

    fn viz_visible(&self) -> bool {
        self.view == View::MusicPlaying && self.video.is_none() && !self.hidden
    }

    fn update_video_eq(&self) {
        if let Some(video) = &self.video_ctl {
            let _ = video.cmd.send(video::VCmd::Equalizer(self.settings.video_eq, self.settings.video_preamp));
        }
        let _ = self.db.kv_set("settings", &self.settings);
    }

    // ------------------------------------------------------------ theme ---

    pub fn palette(&self) -> &'static Palette {
        &theme_by_id(&self.settings.theme_id).palette
    }

    pub fn iced_theme(&self) -> iced::Theme {
        let theme = theme_by_id(&self.settings.theme_id);
        let p = &theme.palette;
        iced::Theme::custom(
            theme.name.to_string(),
            iced::theme::Palette {
                background: p.base,
                text: p.text,
                primary: p.primary,
                success: p.success,
                danger: p.danger,
            },
        )
    }

    // ------------------------------------------------------------ helpers ---

    fn toast(&mut self, m: impl Into<String>) {
        self.toast = Some((m.into(), Instant::now()));
    }

    pub fn matches_music(&self, track: &Track, favourites: bool, query: &str) -> bool {
        (!favourites || self.music_favourites.contains(&track.id))
            && (query.is_empty() || [&track.title, &track.artist, &track.album]
                .iter().any(|value| value.to_lowercase().contains(query)))
    }

    pub fn track_by_id(&self, id: &str) -> Option<&Track> {
        self.library_index.track_ids.get(id).map(|&index| &self.tracks[index])
    }

    pub fn cover(&self, key: Option<&str>) -> Option<Cover> {
        const COVER_LIMIT: usize = 96;
        let key = key?;
        let mut covers = self.covers.borrow_mut();
        let cached = covers.iter().position(|(id, _)| id == key)
            .and_then(|index| covers.remove(index));
        let entry = cached.unwrap_or_else(|| {
            (key.to_owned(), self.db.art(key).and_then(|bytes| decode_image(&bytes)))
        });
        let cover = entry.1.clone();
        if covers.len() >= COVER_LIMIT {
            covers.pop_front();
        }
        covers.push_back(entry);
        cover
    }

    pub fn live_ids<'a, I: IntoIterator<Item = &'a String>>(&self, ids: I) -> Vec<String> {
        ids.into_iter().filter(|id| self.library_index.track_ids.contains_key(*id)).cloned().collect()
    }

    fn load_lyrics(&mut self, t: &Track) {
        self.lyrics = t
            .lrc
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| parse_lrc(&s))
            .unwrap_or_default();
    }

    // ------------------------------------------------------- playback core ---

    pub fn load(&mut self, i: i32) {
        let n = self.queue.len();
        if n == 0 {
            return;
        }
        // Walk forward past IDs that are no longer in the library, so Next/Previous
        // never dead-ends on a removed track (ported fix).
        let mut at = ((i % n as i32) + n as i32) % n as i32;
        let mut steps = 0;
        let mut chosen: Option<Track> = None;
        while steps < n {
            let id = &self.queue[at as usize];
            if let Some(t) = self.track_by_id(id) {
                chosen = Some(t.clone());
                break;
            }
            at = (at + 1) % n as i32;
            steps += 1;
        }
        let Some(t) = chosen else {
            self.player.stop();
            self.playing = false;
            self.qi = -1;
            self.toast("None of the queued tracks are in the library anymore.");
            return;
        };
        self.qi = at;
        self.close_video(true);
        self.player.play(&t, 0.0);
        self.playing = true;
        self.time = 0.0;
        self.dur = t.duration;
        self.load_lyrics(&t);
    }

    pub fn play_list(&mut self, ids: Vec<String>, start: usize, src: Option<String>) {
        self.queue = ids;
        self.queue_src = src;
        self.hist.clear();
        self.load(start as i32);
    }

    pub fn next(&mut self, auto: bool) {
        let n = self.queue.len();
        if n == 0 {
            return;
        }
        let mut i = self.qi;
        if auto && self.settings.repeat == Repeat::One {
            self.player.pause(false);
            self.player.seek(0.0);
            self.playing = true;
            return;
        }
        if self.settings.shuffle && n > 1 {
            if i >= 0 {
                self.hist.push(i as usize);
            }
            let mut r = i;
            while r == i {
                r = rnd(n) as i32;
            }
            i = r;
        } else {
            i += 1;
            if i >= n as i32 {
                if self.settings.repeat == Repeat::All || !auto {
                    i = 0;
                } else {
                    self.playing = false;
                    return;
                }
            }
        }
        self.load(i);
    }

    pub fn prev(&mut self) {
        let n = self.queue.len();
        if n == 0 {
            return;
        }
        let i = self.qi;
        if self.settings.shuffle {
            if let Some(h) = self.hist.pop() {
                if h < n {
                    self.load(h as i32);
                    return;
                }
            }
        }
        self.load(if i < 0 { n as i32 - 1 } else { (i - 1 + n as i32) % n as i32 });
    }

    pub fn toggle(&mut self) {
        if self.qi < 0 {
            let ids: Vec<String> = self.tracks.iter().map(|t| t.id.clone()).collect();
            if !ids.is_empty() {
                self.play_list(ids, 0, None);
            }
            return;
        }
        if self.player.is_paused() {
            self.player.pause(false);
            self.playing = true;
        } else {
            self.player.pause(true);
            self.playing = false;
        }
    }

    pub fn seek(&mut self, t: f64) {
        self.player.seek(t);
        self.time = t;
    }

    // Keep the queue in step with the playlist it was started from (ported fix).
    pub fn sync_queue_from_playlist(&mut self) {
        let Some(src) = self.queue_src.clone() else { return };
        let Some(pl) = self.playlists.iter().find(|p| p.id == src) else {
            self.queue_src = None; // playlist deleted: keep playing the snapshot
            return;
        };
        let ids = self.live_ids(pl.track_ids.iter());
        if ids == self.queue {
            return;
        }
        let cur = if self.qi >= 0 { self.queue.get(self.qi as usize).cloned() } else { None };
        if let Some(c) = &cur {
            if !ids.contains(c) {
                // the playing track was removed from the playlist: keep the snapshot
                self.queue_src = None;
                return;
            }
        }
        let ni = match cur {
            Some(c) => ids.iter().position(|x| x == &c).map(|p| p as i32).unwrap_or(-1),
            None => -1,
        };
        self.queue = ids;
        self.qi = ni;
        self.hist.clear();
    }

    // -------------------------------------------------------- queue edits ---

    pub fn enqueue(&mut self, id: String) {
        self.queue.push(id);
        self.queue_src = None;
        if self.qi < 0 {
            self.load(0);
        }
    }

    pub fn remove_from_queue(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        self.queue.remove(i);
        self.queue_src = None;
        let qi = self.qi;
        if (i as i32) < qi {
            self.qi -= 1;
        } else if i as i32 == qi {
            if !self.queue.is_empty() {
                self.load((i as i32).min(self.queue.len() as i32 - 1));
            } else {
                self.player.stop();
                self.qi = -1;
                self.playing = false;
            }
        }
    }

    // --------------------------------------------------------- playlists ---

    pub fn save_playlists(&mut self) {
        let _ = self.db.put_playlists(&self.playlists);
        self.sync_queue_from_playlist();
    }

    // ----------------------------------------------------------- library ---

    pub fn start_scan(&mut self, paths: Vec<String>, label: &str) {
        if paths.is_empty() {
            return;
        }
        if self.scan.is_some() {
            for path in paths {
                if !self.queued_scan.contains(&path) {
                    self.queued_scan.push(path);
                }
            }
            return;
        }
        let (prog_tx, prog_rx) = std::sync::mpsc::channel();
        let (res_tx, res_rx) = std::sync::mpsc::channel();
        self.scan = Some(ScanUi { label: label.into(), done: 0, total: 0 });
        self.scan_progress_rx = Some(prog_rx);
        self.scan_result_rx = Some(res_rx);
        std::thread::Builder::new()
            .name("ronova-scan".into())
            .spawn(move || {
                let r = library::scan(&paths, prog_tx);
                let _ = res_tx.send(r);
            })
            .ok();
    }

    pub fn apply_scan_result(&mut self, r: library::ScanResult) {
        let old_t: HashMap<String, Track> = self.tracks.iter().map(|t| (t.id.clone(), t.clone())).collect();
        let new_ids: HashSet<String> = r.tracks.iter().map(|t| t.id.clone()).collect();
        let roots = r.roots.clone();
        let gone_t: Vec<String> = self
            .tracks
            .iter()
            .filter(|t| roots.iter().any(|root| is_under(&t.path, root)) && !new_ids.contains(&t.id))
            .map(|t| t.id.clone())
            .collect();
        let mut new_tracks: Vec<Track> = r
            .tracks
            .into_iter()
            .map(|mut t| {
                t.date_added = old_t.get(&t.id).map(|o| o.date_added).filter(|d| *d > 0).unwrap_or(now_ms());
                t
            })
            .collect();
        let _ = self.db.put_tracks(&new_tracks);
        let _ = self.db.del_tracks(&gone_t);
        self.tracks.retain(|t| !new_ids.contains(&t.id) && !gone_t.contains(&t.id));
        new_tracks.sort_by(|a, b| b.date_added.cmp(&a.date_added));
        self.tracks.append(&mut new_tracks);

        self.library_index = LibraryIndex::new(&self.tracks);
        let _ = self.db.put_art(&r.arts);
        self.covers.get_mut().retain(|(key, _)| !r.arts.contains_key(key));

        // videos: preserve what we already knew (position, chapters, dates), fill probe data later
        let old_v: HashMap<String, VideoItem> = self.videos.iter().map(|v| (v.id.clone(), v.clone())).collect();
        let v_ids: HashSet<String> = r.videos.iter().map(|v| v.id.clone()).collect();
        let gone_v: Vec<String> = self
            .videos
            .iter()
            .filter(|v| roots.iter().any(|root| is_under(&v.path, root)) && !v_ids.contains(&v.id))
            .map(|v| v.id.clone())
            .collect();
        let mut new_videos: Vec<VideoItem> = r
            .videos
            .into_iter()
            .map(|mut v| {
                let o = old_v.get(&v.id);
                v.duration = o.map(|o| o.duration).unwrap_or(v.duration);
                v.width = o.map(|o| o.width).unwrap_or(0);
                v.height = o.map(|o| o.height).unwrap_or(0);
                v.date_added = o.map(|o| o.date_added).filter(|d| *d > 0).unwrap_or(now_ms());
                v.position = o.and_then(|o| o.position);
                v.chapters = o.and_then(|o| o.chapters.clone());
                v
            })
            .collect();
        let _ = self.db.put_videos(&new_videos);
        let _ = self.db.del_videos(&gone_v);
        self.videos.retain(|v| !v_ids.contains(&v.id) && !gone_v.contains(&v.id));
        new_videos.sort_by(|a, b| b.date_added.cmp(&a.date_added));
        self.videos.append(&mut new_videos);

        let mut folders = self.folders.clone();
        for root in roots {
            if std::path::Path::new(&root).is_dir() && !folders.contains(&root) {
                folders.push(root);
            }
        }
        self.folders = folders;
        let _ = self.db.kv_set("folders", &self.folders);

        let (n_t, n_v) = (self.tracks.len(), self.videos.len());
        self.sync_queue_from_playlist();
        if let Some(ids) = self.pending_play_after_scan.take() {
            let live = self.live_ids(ids.iter());
            if !live.is_empty() {
                self.play_list(live, 0, None);
            }
        }
        self.scan = None;
        self.scan_progress_rx = None;
        self.scan_result_rx = None;
        self.toast(format!("Library updated: {n_t} tracks, {n_v} videos."));
    }

    pub fn remove_folder(&mut self, root: String) {
        let gone_t: Vec<String> = self.tracks.iter().filter(|t| is_under(&t.path, &root)).map(|t| t.id.clone()).collect();
        let gone_v: Vec<String> = self.videos.iter().filter(|v| is_under(&v.path, &root)).map(|v| v.id.clone()).collect();
        let _ = self.db.del_tracks(&gone_t);
        let _ = self.db.del_videos(&gone_v);
        self.tracks.retain(|t| !is_under(&t.path, &root));
        self.library_index = LibraryIndex::new(&self.tracks);
        self.videos.retain(|v| !is_under(&v.path, &root));
        self.folders.retain(|f| f != &root);
        let _ = self.db.kv_set("folders", &self.folders);
        self.sync_queue_from_playlist();
    }

    pub fn clear_library(&mut self) {
        self.player.stop();
        self.close_video(false);
        self.external_selection.clear();
        self.open_after = None;
        self.next_video.clear();
        self.after_videos.clear();
        self.queued_scan.clear();
        self.pending_play_after_scan = None;
        self.scan = None;
        self.scan_progress_rx = None;
        self.scan_result_rx = None;
        let _ = self.db.wipe();
        let _ = self.db.kv_set("folders", &Vec::<String>::new());
        self.tracks.clear();
        self.videos.clear();
        self.playlists.clear();
        self.covers.get_mut().clear();
        self.library_index = LibraryIndex::new(&self.tracks);
        self.library_page = 0;
        self.folders.clear();
        self.queue.clear();
        self.qi = -1;
        self.queue_src = None;
        self.playing = false;
        self.music_favourites.clear();
        self.video_favourites.clear();
        self.video_view = View::Videos;
        self.navigate(View::Songs);
    }

    // ------------------------------------------------------------ videos ---

    pub fn open_video(&mut self, v: VideoItem) {
        self.close_video(true);
        self.player.stop();
        self.playing = false;

        let stats = Arc::clone(&self.video_stats);
        let frame = self.video_frame.clone();
        match Video::spawn(stats, frame) {
            Ok(ctl) => {
                let volume = if self.settings.volume <= 0.01 { 0.0 } else { self.settings.volume };
                let pos = v.position.unwrap_or(0.0);
                let _ = ctl.cmd.send(video::VCmd::Open(v.path.clone(), volume as f64, pos));
                self.video_ui = VideoUi { rate: 1.0, ..Default::default() };
                self.last_video_save = Instant::now();
                self.video = Some(v);
                self.video_ctl = Some(ctl);
                self.update_video_eq();
                self.navigate(View::VideoPlaying);
            }
            Err(e) => self.toast(e),
        }
    }

    pub fn close_video(&mut self, save: bool) {
        if save {
            self.save_video_position();
        }
        self.video_ctl = None;
        if self.video.take().is_some() {
            // Drop the last frame. The previous worker still owns its own slots until it exits.
            self.video_stats = Arc::new(Mutex::new(VStats::default()));
            self.video_frame = FrameSlot(Arc::new(Mutex::new(None)));
        }
    }

    pub fn save_video_position(&mut self) {
        let (time, duration, loaded, ended, width, height) = {
            let st = self.video_stats.lock().unwrap();
            (st.time, st.duration, st.loaded, st.ended, st.width, st.height)
        };
        let Some(v) = self.video.as_mut() else { return };
        if !loaded || duration <= 0.0 {
            return;
        }
        v.duration = duration;
        v.width = width;
        v.height = height;
        v.position = if ended { None } else { Some(time) };
        let saved = v.clone();
        let _ = self.db.put_videos(std::slice::from_ref(&saved));
        if let Some(item) = self.videos.iter_mut().find(|item| item.id == saved.id) {
            *item = saved;
        } else {
            self.videos.push(saved);
        }
    }

    // ------------------------------------------------- files from outside ---

    fn open_external_video(&mut self, vid: OpenRequest) {
        let known = self.videos.iter().find(|v| v.path == vid.path).cloned();
        let item = known.unwrap_or_else(|| VideoItem {
            id: vid.path.clone(),
            size: std::fs::metadata(&vid.path).map(|file| i64::try_from(file.len()).unwrap_or(i64::MAX)).unwrap_or(0),
            path: vid.path,
            title: vid.title,
            ext: vid.ext,
            mtime: 0,
            duration: 0.0,
            width: 0,
            height: 0,
            subs: vec![],
            date_added: now_ms(),
            position: None,
            chapters: None,
        });
        self.open_video(item);
    }

    fn open_external(&mut self, items: Vec<OpenRequest>) {
        self.next_video.clear();
        self.after_videos.clear();
        self.pending_play_after_scan = None;
        let mut videos = items.iter().filter(|i| i.kind == "video").cloned();
        if let Some(first) = videos.next() {
            self.next_video.extend(videos);
            self.after_videos = items.into_iter().filter(|i| i.kind == "audio").collect();
            // A mixed selection shows the video player first, then plays the selected songs.
            self.open_external_video(first);
            return;
        }
        self.open_external_audio(items);
    }

    fn open_external_audio(&mut self, items: Vec<OpenRequest>) {
        let audio: Vec<String> = items.iter().filter(|i| i.kind == "audio").map(|i| i.path.clone()).collect();
        if audio.is_empty() {
            return;
        }
        if self.tab != Tab::Music {
            self.navigate(View::MusicPlaying);
        }
        let missing: Vec<String> = audio.iter()
            .filter(|path| !self.library_index.track_ids.contains_key(*path))
            .cloned()
            .collect();
        if !missing.is_empty() {
            self.pending_play_after_scan = Some(audio.clone());
            self.start_scan(missing, "Reading tags");
        } else {
            let live = self.live_ids(audio.iter());
            self.play_list(live, 0, None);
        }
    }
}

// ---------------------------------------------------------------- update ---

pub fn update(app: &mut App, msg: Msg) -> Task<Msg> {
    match msg {
        Msg::NoOp => Task::none(),
        Msg::Desktop(desktop::Event::Open(files)) => {
            if !files.is_empty() {
                app.external_selection.extend(files);
                // Explorer may launch one process per selected file.
                app.open_after = Some(Instant::now() + Duration::from_millis(150));
            }
            app.restore_window()
        }
        #[cfg(windows)]
        Msg::Desktop(desktop::Event::Restore) => app.restore_window(),
        #[cfg(windows)]
        Msg::Desktop(desktop::Event::TogglePlayback) => {
            if let Some(video) = &app.video_ctl {
                if !app.hidden {
                    let _ = video.cmd.send(video::VCmd::Toggle);
                }
            } else {
                app.toggle();
            }
            Task::none()
        }
        #[cfg(windows)]
        Msg::Desktop(desktop::Event::Quit) => app.exit(),
        Msg::WindowClose(id) => {
            #[cfg(windows)]
            if app.settings.close_to_tray && app.tray_available() {
                app.hidden = true;
                app.player.set_analyser(false);
                app.video_fullscreen = false;
                if let Some(video) = &app.video_ctl {
                    let _ = video.cmd.send(video::VCmd::Pause);
                }
                app.save_video_position();
                return window::change_mode(id, window::Mode::Hidden);
            }
            let _ = id;
            app.exit()
        }
        Msg::RawEvent(RawEvent::Key(key)) => raw_key(app, key),
        Msg::RawEvent(RawEvent::Dropped(path)) => {
            if app.view == View::Convert {
                return update(app, Msg::ConvertAdd(vec![path]));
            } else if path.is_dir() {
                app.start_scan(vec![path.to_string_lossy().into_owned()], "Scanning folders");
            } else if let Some(req) = library::describe_path(&path) {
                app.external_selection.push_back(req);
                app.open_after = Some(Instant::now() + Duration::from_millis(150));
            }
            Task::none()
        }
        Msg::Tick => tick(app),
        Msg::VideoTick => {
            let (st, filter_error) = {
                let mut stats = app.video_stats.lock().unwrap();
                let error = stats.filter_error.take();
                (stats.clone(), error)
            };
            if let Some(error) = filter_error {
                app.toast(error);
            }
            app.video_ui.t = st.time;
            app.video_ui.d = st.duration;
            app.video_ui.paused = st.paused;
            if let Some(err) = st.err {
                app.close_video(false);
                app.next_video.clear();
                app.after_videos.clear();
                app.toast(err);
                app.video_fullscreen = false;
                return exit_fullscreen();
            }
            if st.ended && app.tab == Tab::Videos {
                if let Some(next) = app.next_video.pop_front() {
                    app.open_external_video(next);
                    return Task::none();
                }
                if !app.after_videos.is_empty() {
                    let files = std::mem::take(&mut app.after_videos);
                    app.close_video(true);
                    app.open_external_audio(files);
                    app.video_fullscreen = false;
                    return exit_fullscreen();
                }
            }
            if app.last_video_save.elapsed() > Duration::from_secs(5) {
                app.last_video_save = Instant::now();
                app.save_video_position();
            }
            Task::none()
        }
        Msg::PlayLibraryTrack(id) => {
            let favourites = app.view == View::MusicFavourites;
            let query = app.query.trim().to_lowercase();
            let ids: Vec<_> = app.library_index.songs.iter()
                .map(|&index| &app.tracks[index])
                .filter(|track| app.matches_music(track, favourites, &query))
                .map(|track| track.id.clone())
                .collect();
            if let Some(index) = ids.iter().position(|item| item == &id) {
                app.play_list(ids, index, None);
            }
            Task::none()
        }
        Msg::PlayList(ids, start, src) => {
            app.play_list(ids, start, src);
            Task::none()
        }
        Msg::Toggle => {
            if app.video.is_some() {
                app.close_video(true);
                if app.qi >= 0 {
                    app.load(app.qi);
                    return Task::none();
                }
            }
            app.toggle();
            Task::none()
        }
        Msg::Next(auto) => {
            app.next(auto);
            Task::none()
        }
        Msg::Prev => {
            app.prev();
            Task::none()
        }
        Msg::SeekTo(t) => {
            app.seek(t);
            Task::none()
        }
        Msg::SetVolume(v) => {
            app.settings.volume = v;
            app.player.set_volume(v);
            if let Some(ctl) = &app.video_ctl {
                let _ = ctl.cmd.send(video::VCmd::Volume(v as f64));
            }
            save_settings(app);
            Task::none()
        }
        Msg::Patch(p) => {
            match p {
                Patch::Shuffle(b) => app.settings.shuffle = b,
                Patch::Repeat(r) => app.settings.repeat = r,
                Patch::Theme(id) => app.settings.theme_id = theme_by_id(&id).id.into(),
                #[cfg(windows)]
                Patch::CloseToTray(enabled) => app.settings.close_to_tray = enabled,
                Patch::Viz(id) => app.settings.viz_id = id,
                Patch::Dsp(id) => {
                    let def = BUILTIN_DSP.iter().find(|d| d.id == id);
                    app.settings.dsp_id = id;
                    if let Some(d) = def {
                        app.settings.eq = d.eq;
                        app.settings.preamp = d.preamp;
                        app.player.set_eq(d.eq, d.preamp);
                    }
                }
            }
            save_settings(app);
            Task::none()
        }
        Msg::SetEqBand(i, v) => {
            if i < 10 {
                app.settings.eq[i] = v;
                app.player.set_eq(app.settings.eq, app.settings.preamp);
                app.settings.dsp_id = "dsp-custom".into();
                save_settings(app);
            }
            Task::none()
        }
        Msg::SetPreamp(v) => {
            app.settings.preamp = v;
            app.player.set_eq(app.settings.eq, app.settings.preamp);
            save_settings(app);
            Task::none()
        }
        Msg::Enqueue(id) => {
            app.enqueue(id);
            Task::none()
        }
        Msg::QueueRemove(i) => {
            app.remove_from_queue(i);
            Task::none()
        }
        Msg::Go(view) => {
            app.navigate(view);
            Task::none()
        }
        Msg::SwitchTab(tab) => {
            let view = match tab {
                Tab::Music => app.music_view.clone(),
                Tab::Videos => app.video_view.clone(),
                Tab::Convert => View::Convert,
            };
            app.navigate(view);
            Task::none()
        }
        Msg::Favourite(tab, id) => {
            let (favourites, key) = match tab {
                Tab::Music => (&mut app.music_favourites, "music_favourites"),
                Tab::Videos => (&mut app.video_favourites, "video_favourites"),
                Tab::Convert => return Task::none(),
            };
            if !favourites.remove(&id) {
                favourites.insert(id);
            }
            let _ = app.db.kv_set(key, favourites);
            Task::none()
        }
        Msg::CompactMusic(compact) => {
            app.settings.compact_music = compact;
            save_settings(app);
            Task::none()
        }
        Msg::VideoEqBand(index, value) => {
            if let Some(band) = app.settings.video_eq.get_mut(index) {
                *band = value;
                app.update_video_eq();
            }
            Task::none()
        }
        Msg::VideoPreamp(value) => {
            app.settings.video_preamp = value;
            app.update_video_eq();
            Task::none()
        }
        Msg::VideoEqPreset(bands, preamp) => {
            app.settings.video_eq = bands;
            app.settings.video_preamp = preamp;
            app.update_video_eq();
            Task::none()
        }
        #[cfg(windows)]
        Msg::ConvertPickFiles => Task::perform(pick_convert_files(), Msg::ConvertAdd),
        Msg::ConvertAdd(paths) => {
            if !paths.is_empty() && app.converter.add(paths) == 0 && app.converter.batch.is_none() {
                app.toast("Choose a local media file that is not already in the batch.");
            }
            Task::none()
        }
        Msg::ConvertInput(value) => {
            app.converter.input = value;
            Task::none()
        }
        Msg::ConvertAddInput => {
            let input = app.converter.input.trim();
            if app.converter.add(vec![std::path::PathBuf::from(input)]) > 0 {
                app.converter.input.clear();
            } else {
                app.toast("Choose a local media file that is not already in the batch.");
            }
            Task::none()
        }
        #[cfg(windows)]
        Msg::ConvertPickFolder => Task::perform(rfd_pick_folders(), |folders| {
            folders.first().map_or(Msg::NoOp, |folder| Msg::ConvertOutput(folder.to_string_lossy().into_owned()))
        }),
        Msg::ConvertOutput(value) => {
            app.converter.output = value;
            Task::none()
        }
        Msg::ConvertPreset(preset) => {
            if app.converter.batch.is_none() {
                app.converter.preset = preset;
            }
            Task::none()
        }
        Msg::ConvertStart => {
            if let Err(error) = app.converter.start() {
                app.toast(error.to_string());
            }
            Task::none()
        }
        Msg::ConvertCancel => {
            app.converter.cancel();
            Task::none()
        }
        Msg::ConvertClear => {
            if app.converter.batch.is_none() {
                app.converter.jobs.clear();
            }
            Task::none()
        }
        Msg::Search(q) => {
            app.query = q;
            app.library_page = 0;
            Task::none()
        }
        Msg::LibraryPage(page) => {
            app.library_page = page;
            iced::widget::scrollable::snap_to(
                iced::widget::scrollable::Id::new("library-page"),
                iced::widget::scrollable::RelativeOffset::START,
            )
        }
        Msg::ToggleQueue => {
            app.queue_open = !app.queue_open;
            Task::none()
        }
        Msg::ToggleFull => {
            let view = if app.view == View::MusicPlaying { View::Songs } else { View::MusicPlaying };
            app.navigate(view);
            Task::none()
        }
        Msg::PlaylistModal(track) => {
            app.playlist_picker = track;
            app.new_playlist_name.clear();
            Task::none()
        }
        Msg::NewPlaylistName(s) => {
            app.new_playlist_name = s;
            Task::none()
        }
        Msg::PlaylistCreate => {
            let name = app.new_playlist_name.trim().to_string();
            if !name.is_empty() {
                let id = format!("pl-{}", now_ms());
                let first = app.playlist_picker.clone();
                app.playlists.push(Playlist {
                    id: id.clone(),
                    name,
                    track_ids: first.into_iter().collect(),
                    date_created: now_ms(),
                });
                app.playlist_picker = None;
                app.new_playlist_name.clear();
                app.save_playlists();
            }
            Task::none()
        }
        Msg::PlaylistDelete(id) => {
            app.playlists.retain(|p| p.id != id);
            let _ = app.db.del_playlists(&[id]);
            app.sync_queue_from_playlist();
            Task::none()
        }
        Msg::PlaylistAdd(pl_id, tid) => {
            if let Some(p) = app.playlists.iter_mut().find(|p| p.id == pl_id) {
                if !p.track_ids.contains(&tid) {
                    p.track_ids.push(tid);
                }
            }
            app.playlist_picker = None;
            app.save_playlists();
            Task::none()
        }
        Msg::PlaylistRemoveTrack(pl_id, tid) => {
            if let Some(p) = app.playlists.iter_mut().find(|p| p.id == pl_id) {
                p.track_ids.retain(|t| t != &tid);
            }
            app.save_playlists();
            Task::none()
        }
        Msg::PickFolders => Task::perform(
            async {
                rfd_pick_folders().await.into_iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<String>>()
            },
            |paths| Msg::ScanStart(paths),
        ),
        Msg::ScanStart(paths) => {
            app.start_scan(paths, "Scanning folders");
            Task::none()
        }
        Msg::RemoveFolder(root) => {
            app.remove_folder(root);
            Task::none()
        }
        Msg::RescanAll => {
            let paths = app.folders.clone();
            app.start_scan(paths, "Rescanning");
            Task::none()
        }
        Msg::ClearLibrary => {
            app.clear_library();
            Task::none()
        }
        Msg::Reveal(path) => {
            library::reveal_in_folder(&path);
            Task::none()
        }
        Msg::OpenVideo(v) => {
            app.next_video.clear();
            app.after_videos.clear();
            app.open_video(v);
            Task::none()
        }
        Msg::VideoClose => {
            app.close_video(true);
            app.next_video.clear();
            app.after_videos.clear();
            app.video_fullscreen = false;
            app.navigate(View::Videos);
            exit_fullscreen()
        }
        Msg::VideoToggle => {
            if let Some(ctl) = &app.video_ctl {
                let _ = ctl.cmd.send(video::VCmd::Toggle);
            }
            Task::none()
        }
        Msg::VideoSeek(t) => {
            if let Some(ctl) = &app.video_ctl {
                let _ = ctl.cmd.send(video::VCmd::Seek(t));
            }
            Task::none()
        }
        Msg::VideoSeekBy(d) => {
            if let Some(ctl) = &app.video_ctl {
                let _ = ctl.cmd.send(video::VCmd::SeekBy(d));
            }
            Task::none()
        }
        Msg::VideoSpeed(r) => {
            app.video_ui.rate = r;
            if let Some(ctl) = &app.video_ctl {
                let _ = ctl.cmd.send(video::VCmd::Speed(r));
            }
            Task::none()
        }
        Msg::VideoSub(id) => {
            if let Some(ctl) = &app.video_ctl {
                let _ = ctl.cmd.send(video::VCmd::SelectSub(id));
            }
            Task::none()
        }
        Msg::VideoAudio(id) => {
            if let Some(ctl) = &app.video_ctl {
                let _ = ctl.cmd.send(video::VCmd::SelectAudio(id));
            }
            Task::none()
        }
        Msg::PickSubtitle => Task::perform(
            async { rfd_pick_subtitle().await.map(|p| p.to_string_lossy().to_string()) },
            |p| match p {
                Some(path) => Msg::AddSubtitle(path),
                None => Msg::NoOp,
            },
        ),
        Msg::AddSubtitle(path) => {
            if let Some(ctl) = &app.video_ctl {
                let _ = ctl.cmd.send(video::VCmd::AddSub(path.clone()));
            }
            if let Some(v) = app.video.as_mut() {
                if !v.subs.contains(&path) {
                    v.subs.push(path);
                    app.save_video_position();
                }
            }
            Task::none()
        }
        Msg::VideoMarker => {
            let t = app.video_stats.lock().unwrap().time;
            if let Some(v) = app.video.as_mut() {
                let n = v.chapters.as_ref().map(|c| c.len()).unwrap_or(0) + 1;
                let ch = v.chapters.get_or_insert_with(Vec::new);
                ch.push(Chapter { t, label: format!("Marker {n}") });
                ch.sort_by(|a, b| a.t.total_cmp(&b.t));
                app.save_video_position();
            }
            Task::none()
        }
        Msg::VideoFullscreen => {
            app.video_fullscreen = !app.video_fullscreen;
            let mode = if app.video_fullscreen {
                window::Mode::Fullscreen
            } else {
                window::Mode::Windowed
            };
            // the main window id is managed by iced; ask for the newest one
            Task::then(window::get_latest(), move |id| match id {
                Some(id) => window::change_mode(id, mode),
                None => Task::none(),
            })
        }
        Msg::VideoPanel(p) => {
            app.video_ui.panel = if app.video_ui.panel == p { 0 } else { p };
            Task::none()
        }
        Msg::OpenDataFolder => {
            #[cfg(target_os = "windows")]
            {
                let _ = std::process::Command::new("explorer").arg(library::data_dir()).spawn();
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = std::process::Command::new("xdg-open").arg(library::data_dir()).spawn();
            }
            Task::none()
        }
    }
}

fn save_settings(app: &mut App) {
    let _ = app.db.kv_set("settings", &app.settings);
}

// -------------------------------------------------------------- housekeeping ---

fn tick(app: &mut App) -> Task<Msg> {
    app.converter.poll();
    if app.quit_after_conversion && app.converter.batch.is_none() {
        return iced::exit();
    }
    // player events
    let mut ended = false;
    loop {
        match app.player_rx.try_recv() {
            Ok(player::Event::Ended) => ended = true,
            Ok(player::Event::Error(e)) => {
                app.err_streak += 1;
                let n = app.queue.len();
                if app.err_streak >= (n.max(1) as u32) {
                    app.err_streak = 0;
                    app.playing = false;
                    app.toast("Playback stopped: none of the queued files could be played.");
                } else {
                    app.toast(e);
                    app.pending_auto_next = Some(Instant::now() + Duration::from_millis(600));
                }
            }
            Err(_) => break,
        }
    }
    if ended {
        app.next(true);
    }
    if let Some(at) = app.pending_auto_next {
        if Instant::now() >= at {
            app.pending_auto_next = None;
            app.next(true);
        }
    }

    // live position
    app.time = app.player.position();
    if app.player.duration() > 0.0 {
        app.dur = app.player.duration();
    }
    app.playing = !app.player.is_paused() && app.player.has_track() && app.qi >= 0;

    // scan progress
    if let Some(rx) = &app.scan_progress_rx {
        while let Ok((done, total)) = rx.try_recv() {
            if let Some(s) = app.scan.as_mut() {
                s.done = done;
                s.total = total;
                s.label = "Reading tags".into();
            }
        }
    }
    // scan result
    if let Some(rx) = &app.scan_result_rx {
        if let Ok(res) = rx.try_recv() {
            match res {
                Ok(r) => app.apply_scan_result(r),
                Err(e) => {
                    app.scan = None;
                    app.scan_progress_rx = None;
                    app.scan_result_rx = None;
                    app.pending_play_after_scan = None;
                    app.toast(format!("Scan failed: {e}"));
                }
            }
        }
    }

    if app.scan.is_none() && app.open_after.is_some_and(|deadline| Instant::now() >= deadline) {
        app.open_after = None;
        let items = app.external_selection.drain(..).collect();
        app.open_external(items);
    }
    if app.scan.is_none() && !app.queued_scan.is_empty() {
        let paths = std::mem::take(&mut app.queued_scan);
        app.start_scan(paths, "Scanning library");
    }

    // toast expiry
    if let Some((_, at)) = &app.toast {
        if at.elapsed() > Duration::from_millis(3500) {
            app.toast = None;
        }
    }

    app.player.set_analyser(app.viz_visible() && app.playing);
    if app.viz_visible() {
        let mut viz = app.viz.lock().unwrap();
        if app.playing {
            let (freq, wave) = app.player.spectrum();
            viz.freq = freq;
            viz.wave = wave;
        } else {
            for v in viz.freq.iter_mut() {
                *v *= 0.7;
            }
        }
    }
    Task::none()
}

// ------------------------------------------------------- subscription ---

pub fn subscription(app: &App) -> iced::Subscription<Msg> {
    let events = stream::unfold(Arc::clone(&app.desktop_events), |receiver| async move {
        let event = receiver.lock().await.next().await?;
        Some((Msg::Desktop(event), receiver))
    });
    let mut subs = vec![
        iced::Subscription::run_with_id("desktop-events", events),
        window::close_requests().map(Msg::WindowClose),
    ];
    if app.playing || app.player.has_track() || app.scan.is_some() || app.open_after.is_some()
        || app.toast.is_some() || app.pending_auto_next.is_some() || !app.queued_scan.is_empty()
        || app.converter.batch.is_some() || app.quit_after_conversion
    {
        let interval = if app.hidden && app.open_after.is_none() { 250 } else { 100 };
        subs.push(iced::time::every(Duration::from_millis(interval)).map(|_| Msg::Tick));
    }
    if app.video.is_some() && !app.hidden {
        let interval = if app.view == View::VideoPlaying && !app.video_ui.paused { 40 } else { 150 };
        subs.push(iced::time::every(Duration::from_millis(interval)).map(|_| Msg::VideoTick));
    }
    subs.push(iced::event::listen_with(|event, status, _window| match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. })
            if status == iced::event::Status::Ignored => Some(Msg::RawEvent(RawEvent::Key(key))),
        iced::Event::Window(window::Event::FileDropped(path)) => Some(Msg::RawEvent(RawEvent::Dropped(path))),
        _ => None,
    }));
    iced::Subscription::batch(subs)
}

// ------------------------------------------------------------- utilities ---

/// Leave fullscreen on the main window (its id is managed by iced; ask for it).
fn exit_fullscreen() -> Task<Msg> {
    Task::then(window::get_latest(), |id| match id {
        Some(id) => window::change_mode(id, window::Mode::Windowed),
        None => Task::none(),
    })
}

fn raw_key(app: &mut App, key: iced::keyboard::Key) -> Task<Msg> {
    use iced::keyboard::{Key, key::Named};
    if app.video.is_some() && app.view == View::VideoPlaying {
        let msg = match key {
            Key::Named(Named::Space) => Some(Msg::VideoToggle),
            Key::Named(Named::ArrowLeft) => Some(Msg::VideoSeekBy(-5.0)),
            Key::Named(Named::ArrowRight) => Some(Msg::VideoSeekBy(5.0)),
            Key::Named(Named::ArrowUp) => Some(Msg::SetVolume((app.settings.volume + 0.05).min(1.0))),
            Key::Named(Named::ArrowDown) => Some(Msg::SetVolume((app.settings.volume - 0.05).max(0.0))),
            Key::Named(Named::Escape) if app.video_fullscreen => Some(Msg::VideoFullscreen),
            Key::Named(Named::Escape) => Some(Msg::VideoClose),
            Key::Character(c) => match c.as_str() {
                "k" => Some(Msg::VideoToggle),
                "j" => Some(Msg::VideoSeekBy(-10.0)),
                "l" => Some(Msg::VideoSeekBy(10.0)),
                "m" => Some(Msg::SetVolume(if app.settings.volume > 0.0 { 0.0 } else { 0.8 })),
                "b" => Some(Msg::VideoMarker),
                _ => None,
            },
            _ => None,
        };
        return match msg {
            Some(m) => update(app, m),
            None => Task::none(),
        };
    }
    match key {
        Key::Named(Named::Escape) if app.view == View::MusicPlaying => update(app, Msg::ToggleFull),
        Key::Named(Named::Space) if app.tab == Tab::Music => update(app, Msg::Toggle),
        _ => Task::none(),
    }
}

pub fn parse_lrc(src: &str) -> Vec<(f64, String)> {
    let mut out = vec![];
    for line in src.lines() {
        let text: String = {
            let mut s = line.to_string();
            while let Some(start) = s.find('[') {
                if let Some(end) = s[start..].find(']') {
                    s.replace_range(start..=start + end, "");
                } else {
                    break;
                }
            }
            s.trim().to_string()
        };
        let mut times = vec![];
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'[' {
                if let Some(end) = line[i..].find(']') {
                    let inner = &line[i + 1..i + end];
                    let parts: Vec<&str> = inner.split(':').collect();
                    if parts.len() == 2 {
                        if let (Ok(m), Ok(s)) = (parts[0].trim().parse::<f64>(), parts[1].trim().parse::<f64>()) {
                            times.push(m * 60.0 + s);
                        }
                    }
                    i += end + 1;
                    continue;
                }
            }
            i += 1;
        }
        for t in times {
            out.push((t, text.clone()));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

pub fn is_under(p: &str, root: &str) -> bool {
    let root = root.trim_end_matches(['\\', '/']);
    p.starts_with(root) && p[root.len()..].starts_with(['\\', '/'])
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Decode cover art: centre-crop to a square, shrink to a sensible size (the CPU
/// renderer rescales every frame, so huge covers make scrolling sluggish) and round
/// the corners with an anti-aliased alpha mask (iced 0.13 images can't be clipped).
pub fn decode_image(bytes: &[u8]) -> Option<iced::widget::image::Handle> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    if side == 0 {
        return None;
    }
    let square = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let target = side.min(360);
    let square = if side > target {
        square.resize_exact(target, target, image::imageops::FilterType::Triangle)
    } else {
        square
    };
    let mut rgba = square.to_rgba8();
    let n = rgba.width();
    let r = n as f32 * 0.14;
    for y in 0..n {
        for x in 0..n {
            // distance from the nearest corner circle centre (only matters in the corner squares)
            let cx = if (x as f32 + 0.5) < r { r } else if (x as f32 + 0.5) > n as f32 - r { n as f32 - r } else { continue };
            let cy = if (y as f32 + 0.5) < r { r } else if (y as f32 + 0.5) > n as f32 - r { n as f32 - r } else { continue };
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let cover = (r - d + 0.5).clamp(0.0, 1.0);
            if cover < 1.0 {
                let px = rgba.get_pixel_mut(x, y);
                px.0[3] = (px.0[3] as f32 * cover) as u8;
            }
        }
    }
    Some(iced::widget::image::Handle::from_rgba(rgba.width(), rgba.height(), rgba.into_raw()))
}

// --------------------------------------------------------- dialog bridges ---
// Native dialogs on Windows. Other platforms rely on drag & drop (the sandbox
// build has no portal/GTK dialog stack available).

#[cfg(windows)]
pub async fn rfd_pick_folders() -> Vec<std::path::PathBuf> {
    rfd::AsyncFileDialog::new()
        .pick_folders()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|f| f.path().to_path_buf())
        .collect()
}

#[cfg(not(windows))]
pub async fn rfd_pick_folders() -> Vec<std::path::PathBuf> {
    vec![]
}

#[cfg(windows)]
async fn pick_convert_files() -> Vec<std::path::PathBuf> {
    rfd::AsyncFileDialog::new()
        .pick_files()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|file| file.path().to_owned())
        .collect()
}

#[cfg(windows)]
pub async fn rfd_pick_subtitle() -> Option<std::path::PathBuf> {
    rfd::AsyncFileDialog::new()
        .add_filter("Subtitles", &["srt", "vtt"])
        .pick_file()
        .await
        .map(|f| f.path().to_path_buf())
}

#[cfg(not(windows))]
pub async fn rfd_pick_subtitle() -> Option<std::path::PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lrc_extracts_timestamps() {
        // Matches the original app: every timestamp on a line gets the same
        // bracket-stripped text.
        let lrc = "[00:01.5]Hello[00:03]World\n[01:00.25]Next line";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], (1.5, "HelloWorld".to_string()));
        assert_eq!(lines[1], (3.0, "HelloWorld".to_string()));
        assert_eq!(lines[2], (60.25, "Next line".to_string()));
    }

    #[test]
    fn is_under_checks_root_boundary() {
        assert!(is_under("/m/a/b.mp3", "/m"));
        assert!(is_under("/m\\a\\b.mp3", "/m"));
        assert!(!is_under("/music/a.mp3", "/m"));
        assert!(!is_under("/m", "/m"));
    }

    #[test]
    fn eq_presets_match_original() {
        // Bass Boost preset from plugins.ts: [6,5,4,2,0,...], preamp -4
        let d = BUILTIN_DSP.iter().find(|d| d.id == "dsp-bass-boost").unwrap();
        assert_eq!(d.eq[0], 6.0);
        assert_eq!(d.eq[9], 0.0);
        assert_eq!(d.preamp, -4.0);
    }
}
