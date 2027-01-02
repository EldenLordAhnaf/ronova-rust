// No console window behind the GUI in release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// Ronova — a private, local-only media center (Rust + iced rewrite).
// Music with a 10-band EQ and live visualizers, a cinema-style video player via
// libmpv, playlists, themes. No network requests, no telemetry.

mod app;
mod convert;
mod desktop;
mod library;
mod models;
mod neo;
mod player;
mod video;
mod view;

fn main() -> iced::Result {
    let paths = std::env::args_os().skip(1)
        .filter_map(|path| std::path::absolute(path).ok())
        .collect();
    let (events, receiver) = iced::futures::channel::mpsc::unbounded();
    match desktop::start(paths, events.clone()) {
        Ok(true) => {}
        Ok(false) => return Ok(()),
        Err(error) => {
            desktop::startup_error(&error);
            return Ok(());
        }
    }

    iced::application("Ronova", app::update, view::view)
        .theme(app::App::iced_theme)
        .subscription(app::subscription)
        .style(|app, _theme| view::app_style(app.palette()))
        .default_font(iced::Font::with_name("DejaVu Sans"))
        .font(include_bytes!("../assets/DejaVuSans.ttf").as_slice())
        .window(iced::window::Settings {
            size: iced::Size::new(1360.0, 860.0),
            min_size: Some(iced::Size::new(980.0, 640.0)),
            resizable: true,
            icon: Some(load_icon()),
            exit_on_close_request: false,
            ..Default::default()
        })
        .centered()
        .run_with(move || {
            #[cfg(windows)]
            let tray = desktop::tray(events);
            #[cfg(not(windows))]
            drop(events);
            let (app, task) = app::App::init(receiver);
            #[cfg(windows)]
            let app = app.with_tray(tray);
            (app, task)
        })
}

fn load_icon() -> iced::window::Icon {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("bundled icon.png");
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    iced::window::icon::from_rgba(rgba.into_raw(), w, h).expect("icon rgba")
}
