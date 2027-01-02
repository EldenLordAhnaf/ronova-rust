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
    #[serde(default)]
    pub video_eq: [f32; 10],
    #[serde(default)]
    pub video_preamp: f32,
    #[serde(default)]
    pub compact_music: bool,
    pub theme_id: String,
    #[serde(default = "default_close_to_tray")]
    pub close_to_tray: bool,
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
            video_eq: [0.0; 10],
            video_preamp: 0.0,
            compact_music: false,
            theme_id: DEFAULT_THEME.into(),
            close_to_tray: default_close_to_tray(),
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

fn default_close_to_tray() -> bool {
    cfg!(windows)
}

pub const DEFAULT_THEME: &str = "theme-catppuccin-mocha";

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub base: iced::Color,
    pub mantle: iced::Color,
    pub crust: iced::Color,
    pub surface: iced::Color,
    pub surface_high: iced::Color,
    pub text: iced::Color,
    pub text_muted: iced::Color,
    pub secondary: iced::Color,
    pub primary: iced::Color,
    pub info: iced::Color,
    pub warning: iced::Color,
    pub success: iced::Color,
    pub danger: iced::Color,
    pub on_primary: iced::Color,
}

const fn rgb(rgb: u32) -> iced::Color {
    iced::Color {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a: 1.0,
    }
}

#[derive(Clone, Debug)]
pub struct ThemeDef {
    pub id: &'static str,
    pub name: &'static str,
    pub palette: Palette,
}

pub const BUILTIN_THEMES: [ThemeDef; 7] = [
    ThemeDef {
        id: "theme-neo-dark",
        name: "Neo Dark",
        palette: Palette {
            base: rgb(0x2b2e3b),
            mantle: rgb(0x242733),
            crust: rgb(0x1c1e2a),
            surface: rgb(0x343848),
            surface_high: rgb(0x41465a),
            text: rgb(0xe4e7f5),
            text_muted: rgb(0x9aa0b8),
            secondary: rgb(0x8f94fb),
            primary: rgb(0xa9a4ff),
            info: rgb(0x6cc4f0),
            warning: rgb(0xf2a65a),
            success: rgb(0x7ed6a0),
            danger: rgb(0xef6f7e),
            on_primary: rgb(0x1c1e2a),
        },
    },
    ThemeDef {
        id: "theme-neo-light",
        name: "Neo Light",
        palette: Palette {
            base: rgb(0xe0e5ec),
            mantle: rgb(0xd5dbe5),
            crust: rgb(0xf4f6fa),
            surface: rgb(0xd1d8e2),
            surface_high: rgb(0xc3cbd8),
            text: rgb(0x3d4455),
            text_muted: rgb(0x4f596e),
            secondary: rgb(0x5b6bd6),
            primary: rgb(0x5041bb),
            info: rgb(0x3b8fd6),
            warning: rgb(0xe08a3c),
            success: rgb(0x2e9e6b),
            danger: rgb(0xa83143),
            on_primary: rgb(0xffffff),
        },
    },
    ThemeDef {
        id: "theme-catppuccin-mocha",
        name: "Catppuccin Mocha",
        palette: Palette {
            base: rgb(0x1e1e2e),
            mantle: rgb(0x181825),
            crust: rgb(0x11111b),
            surface: rgb(0x313244),
            surface_high: rgb(0x45475a),
            text: rgb(0xcdd6f4),
            text_muted: rgb(0xa6adc8),
            secondary: rgb(0xb4befe),
            primary: rgb(0xcba6f7),
            info: rgb(0x74c7ec),
            warning: rgb(0xfab387),
            success: rgb(0xa6e3a1),
            danger: rgb(0xf38ba8),
            on_primary: rgb(0x11111b),
        },
    },
    ThemeDef {
        id: "theme-dracula",
        name: "Dracula",
        palette: Palette {
            base: rgb(0x282a36),
            mantle: rgb(0x21222c),
            crust: rgb(0x191a21),
            surface: rgb(0x343746),
            surface_high: rgb(0x44475a),
            text: rgb(0xf8f8f2),
            text_muted: rgb(0xbdc2d6),
            secondary: rgb(0xbd93f9),
            primary: rgb(0xff79c6),
            info: rgb(0x8be9fd),
            warning: rgb(0xffb86c),
            success: rgb(0x50fa7b),
            danger: rgb(0xff5555),
            on_primary: rgb(0x191a21),
        },
    },
    ThemeDef {
        id: "theme-tokyo-night",
        name: "Tokyo Night",
        palette: Palette {
            base: rgb(0x1a1b26),
            mantle: rgb(0x16161e),
            crust: rgb(0x101014),
            surface: rgb(0x292e42),
            surface_high: rgb(0x3b4261),
            text: rgb(0xc0caf5),
            text_muted: rgb(0x9aa5ce),
            secondary: rgb(0x7aa2f7),
            primary: rgb(0xbb9af7),
            info: rgb(0x7dcfff),
            warning: rgb(0xff9e64),
            success: rgb(0x9ece6a),
            danger: rgb(0xf7768e),
            on_primary: rgb(0x101014),
        },
    },
    ThemeDef {
        id: "theme-nord",
        name: "Nord",
        palette: Palette {
            base: rgb(0x2e3440),
            mantle: rgb(0x292e39),
            crust: rgb(0x242933),
            surface: rgb(0x3b4252),
            surface_high: rgb(0x434c5e),
            text: rgb(0xeceff4),
            text_muted: rgb(0xd8dee9),
            secondary: rgb(0x88c0d0),
            primary: rgb(0xb48ead),
            info: rgb(0x81a1c1),
            warning: rgb(0xd08770),
            success: rgb(0xa3be8c),
            danger: rgb(0xbf616a),
            on_primary: rgb(0x242933),
        },
    },
    ThemeDef {
        id: "theme-oled-glass",
        name: "OLED Glass",
        palette: Palette {
            base: rgb(0x000000),
            mantle: rgb(0x07070a),
            crust: rgb(0x000000),
            surface: rgb(0x16161d),
            surface_high: rgb(0x23232e),
            text: rgb(0xe6e6f0),
            text_muted: rgb(0x9a9ab0),
            secondary: rgb(0xb4befe),
            primary: rgb(0xcba6f7),
            info: rgb(0x74c7ec),
            warning: rgb(0xfab387),
            success: rgb(0xa6e3a1),
            danger: rgb(0xe06c75),
            on_primary: rgb(0x000000),
        },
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

pub fn theme_by_id(id: &str) -> &'static ThemeDef {
    BUILTIN_THEMES.iter().find(|t| t.id == id).unwrap_or(&BUILTIN_THEMES[2])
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_settings_use_mocha_and_existing_settings_keep_their_theme() {
        assert_eq!(Settings::default().theme_id, "theme-catppuccin-mocha");
        let mut saved = serde_json::to_value(Settings::default()).unwrap();
        saved.as_object_mut().unwrap().remove("close_to_tray");
        saved["theme_id"] = "theme-neo-light".into();
        let restored: Settings = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.theme_id, "theme-neo-light");
        assert_eq!(restored.close_to_tray, cfg!(windows));
    }
}
