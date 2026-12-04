// No console window behind the GUI in release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// Ronova — a private, local-only media center (Rust + iced rewrite).
// Music with a 10-band EQ and live visualizers, a cinema-style video player via
// libmpv, playlists, themes. No network requests, no telemetry.

mod app;
mod library;
mod models;
mod neo;
mod player;
mod video;
mod view;

use std::sync::mpsc;

const PORT: u16 = 45117; // single-instance handshake on loopback

fn main() -> iced::Result {
    // Files handed to us by Windows ("Open with", double-click, drag onto the exe).
    let args: Vec<String> = std::env::args().skip(1).collect();
    let requests: Vec<library::OpenRequest> = args
        .iter()
        .filter_map(|a| library::describe_path(std::path::Path::new(a)))
        .collect();

    if !requests.is_empty() {
        // Another instance already running? Forward the files and exit.
        if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", PORT)) {
            use std::io::Write;
            let json = serde_json::to_string(&requests).unwrap_or_default();
            let _ = stream.write_all(json.as_bytes());
            return Ok(());
        }
    }

    let (tx, rx) = mpsc::channel();
    for r in requests {
        let _ = tx.send(r);
    }
    // Listen for second instances forwarding their files.
    std::thread::spawn(move || {
        use std::io::Read;
        if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", PORT)) {
            for stream in listener.incoming().flatten() {
                let mut buf = Vec::new();
                let stream = stream;
                if stream.take(1 << 20).read_to_end(&mut buf).is_ok() {
                    if let Ok(items) = serde_json::from_slice::<Vec<library::OpenRequest>>(&buf) {
                        for i in items {
                            let _ = tx.send(i);
                        }
                    }
                }
            }
        }
    });

    iced::application("Ronova", app::update, view::view)
        .theme(app::App::iced_theme)
        .subscription(app::subscription)
        .style(|_s, _t| view::app_style())
        .default_font(iced::Font::with_name("DejaVu Sans"))
        .font(include_bytes!("../assets/DejaVuSans.ttf").as_slice())
        .window(iced::window::Settings {
            size: iced::Size::new(1360.0, 860.0),
            min_size: Some(iced::Size::new(980.0, 640.0)),
            resizable: true,
            icon: Some(load_icon()),
            exit_on_close_request: true,
            ..Default::default()
        })
        .centered()
        .run_with(move || app::App::init(rx))
}

fn load_icon() -> iced::window::Icon {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("bundled icon.png");
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    iced::window::icon::from_rgba(rgba.into_raw(), w, h).expect("icon rgba")
}
