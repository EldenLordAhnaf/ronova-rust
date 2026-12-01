// Data model — mirrors src/types.ts of the original Electron app.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Track {
    pub id: String, // absolute path (same as original)
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub no: Option<i64>,
    #[serde(default)]
    pub disc: Option<i64>,
    pub duration: f64,
    pub format: String,
    #[serde(default)]
    pub codec: Option<String>,
    #[serde(default)]
    pub bitrate: Option<i64>,
    #[serde(default)]
    pub sample_rate: Option<i64>,
    #[serde(default)]
    pub lossless: bool,
    #[serde(default)]
    pub art_key: Option<String>,
    #[serde(default)]
    pub lrc: Option<String>,
    #[serde(default)]
    pub date_added: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Chapter {
    pub t: f64,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct VideoItem {
    pub id: String,
    pub path: String,
    pub title: String,
    pub ext: String,
    pub size: i64,
    pub mtime: i64,
    pub duration: f64,
    pub width: i64,
    pub height: i64,
    #[serde(default)]
    pub subs: Vec<String>,
    pub date_added: i64,
    #[serde(default)]
    pub position: Option<f64>,
    #[serde(default)]
    pub chapters: Option<Vec<Chapter>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub track_ids: Vec<String>,
    pub date_created: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub volume: f32,
    pub eq: [f32; 10],
    pub preamp: f32,
    pub theme_id: String,
    pub dsp_id: String,
    pub viz_id: String,
    pub shuffle: bool,
    pub repeat: Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    Off,
    All,
    One,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 0.8,
            eq: [0.0; 10],
            preamp: 0.0,
            theme_id: "theme-catppuccin-mocha".into(),
            dsp_id: "dsp-flat".into(),
            viz_id: "viz-mesh".into(),
            shuffle: false,
            repeat: Repeat::Off,
        }
    }
}

impl Default for Repeat {
    fn default() -> Self {
        Repeat::Off
    }
}

// ---------- plugin-equivalent builtin presets (from src/plugins.ts) ----------

pub const EQ_FREQS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

#[derive(Clone, Debug)]
pub struct ThemeDef {
    pub id: &'static str,
    pub name: &'static str,
    pub colors: [&'static str; 13],
}

pub const BUILTIN_THEMES: [ThemeDef; 5] = [
    ThemeDef {
        id: "theme-catppuccin-mocha",
        name: "Catppuccin Mocha",
        colors: ["#1e1e2e", "#181825", "#11111b", "#313244", "#45475a", "#cdd6f4", "#a6adc8", "#b4befe", "#cba6f7", "#74c7ec", "#fab387", "#a6e3a1", "#e06c75"],
    },
    ThemeDef {
        id: "theme-dracula",
        name: "Dracula",
        colors: ["#282a36", "#21222c", "#191a21", "#343746", "#44475a", "#f8f8f2", "#bdc2d6", "#bd93f9", "#ff79c6", "#8be9fd", "#ffb86c", "#50fa7b", "#ff5555"],
    },
    ThemeDef {
        id: "theme-tokyo-night",
        name: "Tokyo Night",
        colors: ["#1a1b26", "#16161e", "#101014", "#292e42", "#3b4261", "#c0caf5", "#9aa5ce", "#7aa2f7", "#bb9af7", "#7dcfff", "#ff9e64", "#9ece6a", "#f7768e"],
    },
    ThemeDef {
        id: "theme-nord",
        name: "Nord",
        colors: ["#2e3440", "#292e39", "#242933", "#3b4252", "#434c5e", "#eceff4", "#d8dee9", "#88c0d0", "#b48ead", "#81a1c1", "#d08770", "#a3be8c", "#bf616a"],
    },
    ThemeDef {
        id: "theme-oled-glass",
        name: "OLED Glass",
        colors: ["#000000", "#07070a", "#000000", "#16161d", "#23232e", "#e6e6f0", "#9a9ab0", "#b4befe", "#cba6f7", "#74c7ec", "#fab387", "#a6e3a1", "#e06c75"],
    },
];

#[derive(Clone, Debug)]
pub struct DspDef {
    pub id: &'static str,
    pub name: &'static str,
    pub eq: [f32; 10],
    pub preamp: f32,
}

pub const BUILTIN_DSP: [DspDef; 5] = [
    DspDef { id: "dsp-flat", name: "Flat", eq: [0.0; 10], preamp: 0.0 },
    DspDef { id: "dsp-bass-boost", name: "Bass Boost", eq: [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], preamp: -4.0 },
    DspDef { id: "dsp-vocal", name: "Vocal Focus", eq: [-2.0, -1.0, 0.0, 2.0, 4.0, 4.0, 3.0, 1.0, 0.0, -1.0], preamp: -2.0 },
    DspDef { id: "dsp-treble-boost", name: "Treble Boost", eq: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0], preamp: -4.0 },
    DspDef { id: "dsp-loudness", name: "Loudness", eq: [5.0, 3.0, 0.0, -1.0, -1.0, 0.0, -1.0, 0.0, 3.0, 4.0], preamp: -4.0 },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VizDef {
    pub id: &'static str,
    pub name: &'static str,
}

pub const BUILTIN_VIZ: [VizDef; 3] = [
    VizDef { id: "viz-mesh", name: "Fluid Mesh" },
    VizDef { id: "viz-bars", name: "Frequency Bars" },
    VizDef { id: "viz-scope", name: "Circular Scope" },
];

// ---------- helpers ----------

pub fn hex_to_color(h: &str) -> Option<iced::Color> {
    let h = h.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()? as f32 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).ok()? as f32 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).ok()? as f32 / 255.0;
    Some(iced::Color::from_rgba8((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, 1.0))
}

pub fn theme_by_id(id: &str) -> &'static ThemeDef {
    BUILTIN_THEMES.iter().find(|t| t.id == id).unwrap_or(&BUILTIN_THEMES[0])
}

pub fn fmt_time(s: f64) -> String {
    let s = if s.is_finite() && s > 0.0 { s } else { 0.0 };
    let h = (s / 3600.0).floor() as u64;
    let m = ((s % 3600.0) / 60.0).floor() as u64;
    let sec = (s % 60.0).floor() as u64;
    if h > 0 {
        format!("{}:{:02}:{:02}", h, m, sec)
    } else {
        format!("{}:{:02}", m, sec)
    }
}
