// Library persistence (rusqlite) + folder scanning (walkdir, lofty, image).
// Everything stays on this machine: no network anywhere, media files are never copied.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::models::{Playlist, Track, VideoItem};

const AUDIO: [&str; 8] = ["mp3", "flac", "m4a", "aac", "ogg", "oga", "opus", "wav"];
const VIDEO: [&str; 5] = ["mp4", "m4v", "mkv", "webm", "mov"];
const SUBS: [&str; 2] = ["srt", "vtt"];

pub fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_audio(e: &str) -> bool { AUDIO.contains(&e) }
pub fn is_video(e: &str) -> bool { VIDEO.contains(&e) }
pub fn data_dir() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    let d = base.join("ronova");
    let _ = std::fs::create_dir_all(&d);
    d
}

// ---------------------------------------------------------------- DB ---

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open() -> rusqlite::Result<Db> {
        Self::open_with_path(&data_dir().join("library.db"))
    }

    pub fn open_with_path(path: &Path) -> rusqlite::Result<Db> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS tracks (id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS videos (id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS playlists (id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS art (id TEXT PRIMARY KEY, data BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS kv (id TEXT PRIMARY KEY, json TEXT NOT NULL);",
        )?;
        Ok(Db { conn })
    }

    fn load_all<T: serde::de::DeserializeOwned>(&self, table: &str) -> Vec<T> {
        let mut stmt = match self.conn.prepare(&format!("SELECT json FROM {table}")) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map([], |r| r.get::<_, String>(0))
            .ok()
            .map(|rows| {
                rows.filter_map(|r| r.ok())
                    .filter_map(|s| serde_json::from_str(&s).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn put_many<T: Serialize>(&self, table: &str, vals: &[T]) -> rusqlite::Result<()> {
        let mut stmt = self.conn.prepare(&format!(
            "INSERT INTO {table} (id, json) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET json = ?2"
        ))?;
        for v in vals {
            let json = serde_json::to_string(v).unwrap_or_default();
            let id = json_id(v);
            stmt.execute(rusqlite::params![id, json])?;
        }
        Ok(())
    }

    fn del_many(&self, table: &str, ids: &[String]) -> rusqlite::Result<()> {
        let mut stmt = self.conn.prepare(&format!("DELETE FROM {table} WHERE id = ?1"))?;
        for id in ids {
            stmt.execute(rusqlite::params![id])?;
        }
        Ok(())
    }

    pub fn all_tracks(&self) -> Vec<Track> { self.load_all("tracks") }
    pub fn all_videos(&self) -> Vec<VideoItem> { self.load_all("videos") }
    pub fn all_playlists(&self) -> Vec<Playlist> { self.load_all("playlists") }

    pub fn put_tracks(&self, t: &[Track]) -> rusqlite::Result<()> { self.put_many("tracks", t) }
    pub fn put_videos(&self, v: &[VideoItem]) -> rusqlite::Result<()> { self.put_many("videos", v) }
    pub fn put_playlists(&self, p: &[Playlist]) -> rusqlite::Result<()> { self.put_many("playlists", p) }
    pub fn del_tracks(&self, ids: &[String]) -> rusqlite::Result<()> { self.del_many("tracks", ids) }
    pub fn del_videos(&self, ids: &[String]) -> rusqlite::Result<()> { self.del_many("videos", ids) }
    pub fn del_playlists(&self, ids: &[String]) -> rusqlite::Result<()> { self.del_many("playlists", ids) }

    pub fn art(&self, key: &str) -> Option<Vec<u8>> {
        self.conn.query_row("SELECT data FROM art WHERE id = ?1", [key], |row| row.get(0)).ok()
    }

    pub fn put_art(&self, arts: &HashMap<String, Vec<u8>>) -> rusqlite::Result<()> {
        let mut stmt = self
            .conn
            .prepare("INSERT INTO art (id, data) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET data = ?2")?;
        for (k, v) in arts {
            stmt.execute(rusqlite::params![k, v])?;
        }
        Ok(())
    }

    pub fn kv_get<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        let json: String = self
            .conn
            .query_row("SELECT json FROM kv WHERE id = ?1", rusqlite::params![key], |r| r.get(0))
            .ok()?;
        serde_json::from_str(&json).ok()
    }

    pub fn kv_set<T: Serialize>(&self, key: &str, val: &T) -> rusqlite::Result<()> {
        let json = serde_json::to_string(val).unwrap_or_default();
        self.conn.execute(
            "INSERT INTO kv (id, json) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET json = ?2",
            rusqlite::params![key, json],
        )?;
        Ok(())
    }

    pub fn wipe(&self) -> rusqlite::Result<()> {
        for t in ["tracks", "videos", "playlists", "art"] {
            self.conn.execute(&format!("DELETE FROM {t}"), [])?;
        }
        Ok(())
    }
}

// Extract the primary-key "id" field from a serialized entity without a trait.
fn json_id<T: Serialize>(v: &T) -> String {
    let val = serde_json::to_value(v).unwrap_or(serde_json::Value::Null);
    match val.get("id") {
        Some(serde_json::Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

// ------------------------------------------------------------- scanning ---

pub struct ScanResult {
    pub tracks: Vec<Track>,          // date_added is 0; caller fills from old library
    pub videos: Vec<VideoItem>,
    pub arts: HashMap<String, Vec<u8>>, // album key -> jpeg bytes
    pub roots: Vec<String>,
}

fn walk(root: &Path, files: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "$RECYCLE.BIN" || name == "System Volume Information" {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            walk(&p, files);
        } else if p.is_file() {
            files.push(p);
        }
    }
}

fn album_key(album_artist: &str, album: &str) -> String {
    format!("{}::{}", album_artist.to_lowercase(), album.to_lowercase())
}

fn base_no_ext(p: &Path) -> String {
    p.with_extension("").to_string_lossy().to_string()
}

/// Scan the given roots for audio/video files. Progress is reported as (done, total)
/// through `progress`. Runs on a worker thread; the caller applies results on the UI thread.
pub fn scan(paths: &[String], progress: Sender<(usize, usize)>) -> Result<ScanResult, String> {
    let mut files: Vec<PathBuf> = vec![];
    let mut roots: Vec<String> = vec![];
    for raw in paths {
        let p = PathBuf::from(raw);
        match std::fs::metadata(&p) {
            Ok(md) if md.is_dir() => {
                roots.push(p.to_string_lossy().to_string());
                walk(&p, &mut files);
            }
            Ok(_) => files.push(p),
            Err(_) => continue,
        }
    }

    let audio: Vec<PathBuf> = files.iter().filter(|f| is_audio(&ext_of(f))).cloned().collect();
    let video: Vec<PathBuf> = files.iter().filter(|f| is_video(&ext_of(f))).cloned().collect();
    let total = audio.len();
    let _ = progress.send((0, total));

    // sidecar .lrc lookup by lowercase path
    let mut lrc: HashMap<String, String> = HashMap::new();
    for f in &files {
        if f.extension().map(|e| e.to_string_lossy().to_lowercase() == "lrc").unwrap_or(false) {
            lrc.insert(base_no_ext(f).to_lowercase(), f.to_string_lossy().to_string());
        }
    }

    let arts: std::sync::Mutex<HashMap<String, Vec<u8>>> = std::sync::Mutex::new(HashMap::new());
    let tracks: std::sync::Mutex<Vec<Track>> = std::sync::Mutex::new(Vec::with_capacity(audio.len()));
    let done = AtomicUsize::new(0);
    let idx = AtomicUsize::new(0);

    std::thread::scope(|s| {
        for _ in 0..8.min(total.max(1)) {
            s.spawn(|| loop {
                let i = idx.fetch_add(1, Ordering::SeqCst);
                if i >= audio.len() { break; }
                let f = &audio[i];
                if let Some(t) = read_track(f, &lrc, &arts) {
                    tracks.lock().unwrap().push(t);
                }
                let n = done.fetch_add(1, Ordering::SeqCst) + 1;
                if n % 8 == 0 || n == total {
                    let _ = progress.send((n, total));
                }
            });
        }
    });

    let mut videos = Vec::with_capacity(video.len());
    for f in &video {
        let md = match std::fs::metadata(f) { Ok(m) => m, Err(_) => continue };
        let ext = ext_of(f);
        let base = base_no_ext(f);
        let subs: Vec<String> = SUBS
            .iter()
            .map(|s| format!("{base}.{s}"))
            .filter(|p| Path::new(p).is_file())
            .collect();
        videos.push(VideoItem {
            id: f.to_string_lossy().to_string(),
            path: f.to_string_lossy().to_string(),
            title: Path::new(&base)
                .file_name()
                .map(|n| n.to_string_lossy().replace(['.', '_'], " ").trim().to_string())
                .unwrap_or_default(),
            ext: ext.to_uppercase(),
            size: md.len() as i64,
            mtime: md.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0),
            duration: 0.0, // filled by the player on first open
            width: 0,
            height: 0,
            subs,
            date_added: 0,
            position: None,
            chapters: None,
        });
    }

    Ok(ScanResult {
        tracks: tracks.into_inner().unwrap_or_default(),
        videos,
        arts: arts.into_inner().unwrap_or_default(),
        roots,
    })
}

fn read_track(f: &Path, lrc: &HashMap<String, String>, arts: &std::sync::Mutex<HashMap<String, Vec<u8>>>) -> Option<Track> {
    use lofty::prelude::*;
    let path_str = f.to_string_lossy().to_string();
    let tagged = lofty::read_from_path(f).ok()?;
    let props = tagged.properties();
    let fmt = tagged.file_type();
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

    let artist = tag
        .and_then(|t| t.artist().map(|s| s.to_string()))
        .unwrap_or_else(|| "Unknown Artist".into());
    let album_artist = tag
        .and_then(|t| t.get_string(&ItemKey::AlbumArtist).map(|s| s.to_string()))
        .unwrap_or_else(|| artist.clone());
    let album = tag
        .and_then(|t| t.album().map(|s| s.to_string()))
        .unwrap_or_else(|| "Unknown Album".into());
    let key = album_key(&album_artist, &album);

    // album art: only the first track of an album does the work
    if !arts.lock().unwrap().contains_key(&key) {
        if let Some(pic) = tag.and_then(|t| t.pictures().first()) {
            if let Ok(jpeg) = art_to_jpeg(pic.data()) {
                arts.lock().unwrap().insert(key.clone(), jpeg);
            }
        }
    }

    let base = base_no_ext(f);
    let title = tag
        .and_then(|t| t.title().map(|s| s.to_string()))
        .unwrap_or_else(|| Path::new(&base).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());

    Some(Track {
        id: path_str.clone(),
        path: path_str,
        title,
        artist,
        album_artist,
        album,
        year: tag.and_then(|t| t.year()).map(|y| y as i64),
        genre: tag.and_then(|t| t.genre().map(|s| s.to_string())),
        no: tag.and_then(|t| t.track()).map(|n| n as i64),
        disc: tag.and_then(|t| t.disk()).map(|n| n as i64),
        duration: props.duration().as_secs_f64(),
        format: format!("{fmt:?}").to_uppercase(),
        codec: None,
        bitrate: props.overall_bitrate().map(|b| b as i64),
        sample_rate: props.sample_rate().map(|s| s as i64),
        lossless: matches!(ext_of(f).as_str(), "flac" | "wav"),
        art_key: arts.lock().unwrap().contains_key(&key).then_some(key),
        lrc: lrc.get(&base.to_lowercase()).cloned(),
        date_added: 0,
    })
}

fn art_to_jpeg(data: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(data).map_err(|e| e.to_string())?;
    let img = if img.width() > 400 {
        img.resize(400, 400, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), image::ImageOutputFormat::Jpeg(85))
        .map_err(|e| e.to_string())?;
    Ok(out)
}

// ------------------------------------------------------------- misc ---

pub struct AlbumGroup {
    pub key: String,
    pub name: String,
    pub artist: String,
    pub year: Option<i64>,
    pub art_key: Option<String>,
    pub tracks: Vec<usize>,
}

pub struct ArtistGroup {
    pub name: String,
    pub art_key: Option<String>,
    pub count: usize,
    pub albums: Vec<usize>,
}

pub struct LibraryIndex {
    pub albums: Vec<AlbumGroup>,
    pub artists: Vec<ArtistGroup>,
    pub songs: Vec<usize>,
    pub track_ids: HashMap<String, usize>,
}

impl LibraryIndex {
    pub fn new(tracks: &[Track]) -> Self {
        let mut albums = HashMap::new();
        for (index, track) in tracks.iter().enumerate() {
            let key = album_key(&track.album_artist, &track.album);
            let album = albums.entry(key.clone()).or_insert_with(|| AlbumGroup {
                key,
                name: track.album.clone(),
                artist: track.album_artist.clone(),
                year: track.year,
                art_key: None,
                tracks: Vec::new(),
            });
            album.tracks.push(index);
            if album.art_key.is_none() {
                album.art_key.clone_from(&track.art_key);
            }
        }
        let mut albums: Vec<_> = albums.into_values().collect();
        for album in &mut albums {
            album.tracks.sort_by(|&left, &right| {
                let a = &tracks[left];
                let b = &tracks[right];
                a.disc.unwrap_or(1).cmp(&b.disc.unwrap_or(1))
                    .then_with(|| a.no.unwrap_or(999).cmp(&b.no.unwrap_or(999)))
                    .then_with(|| a.title.cmp(&b.title))
            });
        }
        albums.sort_by_cached_key(|album| (album.name.to_lowercase(), album.key.clone()));

        let mut artists = HashMap::new();
        for (index, album) in albums.iter().enumerate() {
            let artist = artists.entry(album.artist.clone()).or_insert_with(|| ArtistGroup {
                name: album.artist.clone(),
                art_key: None,
                count: 0,
                albums: Vec::new(),
            });
            artist.count += album.tracks.len();
            artist.albums.push(index);
            if artist.art_key.is_none() {
                artist.art_key.clone_from(&album.art_key);
            }
        }
        let mut artists: Vec<_> = artists.into_values().collect();
        artists.sort_by_cached_key(|artist| artist.name.to_lowercase());

        let mut songs: Vec<_> = (0..tracks.len()).collect();
        songs.sort_by_cached_key(|&index| tracks[index].title.to_lowercase());
        let track_ids = tracks.iter().enumerate().map(|(i, track)| (track.id.clone(), i)).collect();
        Self { albums, artists, songs, track_ids }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OpenRequest {
    pub path: String,
    pub kind: String, // "audio" | "video"
    pub title: String,
    pub ext: String,
}

/// Describe a file handed to us via argv / second-instance / drag&drop.
pub fn describe_path(p: &Path) -> Option<OpenRequest> {
    let ext = ext_of(p);
    if !is_audio(&ext) && !is_video(&ext) { return None; }
    if !p.is_file() {
        return None;
    }
    let p = std::path::absolute(p).ok()?;
    Some(OpenRequest {
        path: p.to_string_lossy().to_string(),
        kind: if is_video(&ext) { "video" } else { "audio" }.into(),
        title: p.file_stem().map(|s| s.to_string_lossy().replace(['.', '_'], " ")).unwrap_or_default(),
        ext,
    })
}

pub fn reveal_in_folder(path: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let dir = Path::new(path).parent().map(|d| d.to_path_buf()).unwrap_or_default();
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Settings;

    fn temp_db(name: &str) -> Db {
        let path = std::env::temp_dir().join(format!("ronova-test-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Db::open_with_path(&path).expect("open temp db")
    }

    #[test]
    fn db_roundtrip_tracks_playlists_kv_art() {
        let db = temp_db("roundtrip");
        let t = Track { id: "/m/a.flac".into(), path: "/m/a.flac".into(), title: "Song".into(), artist: "A".into(), album_artist: "A".into(), album: "Al".into(), duration: 12.5, format: "FLAC".into(), date_added: 1, ..Default::default() };
        db.put_tracks(&[t.clone()]).unwrap();
        let loaded = db.all_tracks();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].title, "Song");
        assert_eq!(loaded[0].duration, 12.5);

        db.put_playlists(&[Playlist { id: "pl-1".into(), name: "Mix".into(), track_ids: vec!["/m/a.flac".into()], date_created: 5 }]).unwrap();
        assert_eq!(db.all_playlists()[0].track_ids.len(), 1);

        let mut arts = HashMap::new();
        arts.insert("a::al".to_string(), vec![1u8, 2, 3]);
        db.put_art(&arts).unwrap();
        assert_eq!(db.art("a::al"), Some(vec![1, 2, 3]));

        db.kv_set("settings", &Settings::default()).unwrap();
        let s: Settings = db.kv_get("settings").unwrap();
        assert_eq!(s.volume, 0.8);

        db.del_tracks(&["/m/a.flac".into()]).unwrap();
        assert!(db.all_tracks().is_empty());
        db.wipe().unwrap();
        assert!(db.all_playlists().is_empty());
    }

    #[test]
    fn describe_path_classifies_media() {
        let dir = std::env::temp_dir().join(format!("ronova-media-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let v = dir.join("x.mkv");
        let a = dir.join("y.MP3");
        let t = dir.join("z.txt");
        for f in [&v, &a, &t] {
            std::fs::write(f, b"x").unwrap();
        }
        assert_eq!(describe_path(&v).unwrap().kind, "video");
        assert_eq!(describe_path(&a).unwrap().kind, "audio");
        assert!(describe_path(&t).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
