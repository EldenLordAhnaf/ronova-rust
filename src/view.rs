// All UI. Mirrors the screens of the original React app: sidebar, albums/artists/
// songs/playlists views, queue drawer, dock, full player with lyrics, video cinema,
// plugins and settings. Style closures read colors from a global theme cache
// (iced style closures cannot capture app state).

use std::sync::{Arc, Mutex, OnceLock, RwLock};

use iced::widget::{button, canvas, container, image, row, slider, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Msg, Patch, View, VizData};
use crate::video::VStats;
use crate::models::*;

pub type E<'a> = Element<'a, Msg>;

const VIZ_BINS: usize = 64;

// ------------------------------------------------------ global theme colors ---

static THEME_COLORS: OnceLock<RwLock<Vec<iced::Color>>> = OnceLock::new();

pub fn set_theme_colors(colors: Vec<iced::Color>) {
    let cell = THEME_COLORS.get_or_init(|| RwLock::new(colors.to_vec()));
    if let Ok(mut g) = cell.write() {
        *g = colors;
    }
}

/// Color by index in the 13-color palette (0 base, 1 mantle, 2 crust, 3 surface0,
/// 4 surface1, 5 text, 6 subtext, 7 lavender, 8 mauve, 9 sapphire, 10 peach, 11 green, 12 crimson).
pub fn col(i: usize) -> iced::Color {
    THEME_COLORS
        .get()
        .and_then(|c| c.read().ok().map(|g| g.get(i).copied().unwrap_or(iced::Color::from_rgb(0.2, 0.2, 0.25))))
        .unwrap_or(iced::Color::from_rgb(0.2, 0.2, 0.25))
}

// ---------------------------------------------------------------- root ---

pub fn view(app: &App) -> E<'_> {
    if app.video.is_some() {
        return video_view(app);
    }
    let main = iced::widget::column![top_bar(app), row![sidebar(app), content(app)].height(Length::Fill)]
        .width(Length::Fill)
        .height(Length::Fill);
    let main = if current_track(app).is_some() { main.push(dock(app)) } else { main };

    let mut s = iced::widget::stack![main];
    if app.full {
        s = s.push(full_player(app));
    }
    if app.queue_open {
        s = s.push(queue_panel(app));
    }
    if app.playlist_picker.is_some() {
        s = s.push(playlist_modal(app));
    }
    if let Some((m, _)) = &app.toast {
        s = s.push(
            container(tx(m.clone(), 13.0, col(5)))
                .padding(10)
                .max_width(560)
                .style(|_| panel_style()),
        );
    }
    s.into()
}

// -------------------------------------------------------------- top bar ---

fn top_bar(app: &App) -> E<'_> {
    row![
        tx("RONOVA", 15.0, col(8)).font(bold()),
        iced::widget::horizontal_space(),
        text_input("Search music...", &app.query)
            .on_input(Msg::Search)
            .width(Length::Fixed(260.0))
            .size(13)
            .padding(6),
    ]
    .padding(Padding::new(14.0).top(12).bottom(8))
    .spacing(12)
    .width(Length::Fill)
    .align_y(Alignment::Center)
    .into()
}

// -------------------------------------------------------------- sidebar ---

fn sidebar(app: &App) -> E<'_> {
    let items: [(View, &str); 7] = [
        (View::Albums, "Albums"),
        (View::Artists, "Artists"),
        (View::Songs, "Songs"),
        (View::Playlists, "Playlists"),
        (View::Videos, "Videos"),
        (View::Plugins, "Plugins"),
        (View::Settings, "Settings"),
    ];
    let mut c = iced::widget::column![].spacing(2).padding(8);
    for (v, label) in items {
        let active = view_kind_eq(&app.view, &v) || std::mem::discriminant(&app.view) == std::mem::discriminant(&v);
        c = c.push(
            button(tx(label, 13.0, if active { col(8) } else { col(6) }))
                .on_press(Msg::Go(v.clone()))
                .padding(Padding::new(10.0).top(7).bottom(7))
                .width(Length::Fill)
                .style(move |_, s| side_btn_style(s, active)),
        );
    }
    container(c).width(Length::Fixed(190.0)).height(Length::Fill).style(|_| side_bg()).into()
}

fn view_kind_eq(a: &View, b: &View) -> bool {
    matches!((a, b), (View::Album(_), View::Albums) | (View::Artist(_), View::Artists) | (View::Playlist(_), View::Playlists))
}

// -------------------------------------------------------------- content ---

fn content(app: &App) -> E<'_> {
    match &app.view {
        View::Albums => albums_view(app),
        View::Album(key) => album_detail(app, key),
        View::Artists => artists_view(app),
        View::Artist(name) => artist_detail(app, name),
        View::Songs => songs_view(app),
        View::Playlists => playlists_view(app),
        View::Playlist(id) => playlist_detail(app, id),
        View::Videos => videos_view(app),
        View::Plugins => plugins_view(app),
        View::Settings => settings_view(app),
    }
}

fn matches_query(app: &App, s: &str) -> bool {
    let q = app.query.trim().to_lowercase();
    q.is_empty() || s.to_lowercase().contains(&q)
}

fn welcome(_app: &App) -> E<'_> {
    container(
        iced::widget::column![
            tx("Your music and video, on your machine", 22.0, col(5)).font(bold()),
            tx("Add a folder (or drag one into this window) and Ronova will read the tags, artwork and video details. Nothing leaves your computer.", 13.0, col(6)),
            button(tx("Add a folder", 14.0, col(2))).on_press(Msg::PickFolders).padding(10).style(|_, _| btn_primary()),
        ]
        .spacing(12)
        .align_x(Alignment::Center)
        .max_width(480),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

// albums / artists data ------------------------------------------------

pub struct AlbumGroup {
    pub key: String,
    pub name: String,
    pub artist: String,
    pub year: Option<i64>,
    pub art: Option<iced::widget::image::Handle>,
    pub tracks: Vec<Track>,
}

pub struct ArtistGroup {
    pub name: String,
    pub art: Option<iced::widget::image::Handle>,
    pub count: usize,
    pub albums: Vec<AlbumGroup>,
}

pub fn app_albums(app: &App) -> Vec<AlbumGroup> {
    let mut m: std::collections::HashMap<String, AlbumGroup> = std::collections::HashMap::new();
    for t in &app.tracks {
        let key = format!("{}::{}", t.album_artist.to_lowercase(), t.album.to_lowercase());
        let art = t.art_key.as_ref().and_then(|k| app.arts.get(k)).cloned();
        let g = m.entry(key.clone()).or_insert_with(|| AlbumGroup {
            key: key.clone(),
            name: t.album.clone(),
            artist: t.album_artist.clone(),
            year: t.year,
            art: art.clone(),
            tracks: vec![],
        });
        g.tracks.push(t.clone());
        if g.art.is_none() {
            g.art = art;
        }
    }
    let mut out: Vec<AlbumGroup> = m.into_values().collect();
    for g in &mut out {
        g.tracks.sort_by(|x, y| {
            x.disc.unwrap_or(1)
                .cmp(&y.disc.unwrap_or(1))
                .then(x.no.unwrap_or(999).cmp(&y.no.unwrap_or(999)))
                .then(x.title.cmp(&y.title))
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn app_artists(app: &App) -> Vec<ArtistGroup> {
    let mut m: std::collections::HashMap<String, ArtistGroup> = std::collections::HashMap::new();
    for a in app_albums(app) {
        let g = m.entry(a.artist.clone()).or_insert_with(|| ArtistGroup {
            name: a.artist.clone(),
            art: a.art.clone(),
            count: 0,
            albums: vec![],
        });
        g.count += a.tracks.len();
        g.albums.push(a);
    }
    let mut out: Vec<ArtistGroup> = m.into_values().collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

// albums view ---------------------------------------------------------

fn albums_view(app: &App) -> E<'_> {
    if app.tracks.is_empty() {
        return welcome(app);
    }
    let albums = app_albums(app);
    let mut cards = vec![];
    for a in &albums {
        if !matches_query(app, &a.name) && !matches_query(app, &a.artist) {
            continue;
        }
        cards.push(album_card(app, a));
    }
    if cards.is_empty() {
        return container(tx("No albums match.", 13.0, col(6))).padding(20).into();
    }
    grid_of(cards, 5)
}

fn album_card(_app: &App, a: &AlbumGroup) -> Element<'static, Msg> {
    let art = a.art.clone();
    button(
        iced::widget::column![
            art_block(art, 168.0, false),
            tx(a.name.clone(), 14.0, col(5)).font(bold()),
            tx(a.artist.clone(), 12.0, col(6)),
        ]
        .spacing(4)
        .width(Length::Fixed(168.0)),
    )
    .padding(8)
    .on_press(Msg::Go(View::Album(a.key.clone())))
    .style(|_, _| card_button())
    .into()
}

fn album_detail<'a>(app: &'a App, key: &str) -> E<'a> {
    let albums = app_albums(app);
    let Some(a) = albums.iter().find(|x| x.key == key) else {
        return container(tx("Album not found.", 13.0, col(6))).padding(20).into();
    };
    let ids: Vec<String> = a.tracks.iter().map(|t| t.id.clone()).collect();
    let mut c = iced::widget::column![
        back_button(View::Albums),
        iced::widget::row![
            art_block(a.art.clone(), 120.0, false),
            iced::widget::column![
                tx(a.name.clone(), 26.0, col(5)).font(bold()),
                tx(format!("{}  ·  {} songs", a.artist, a.tracks.len()), 13.0, col(6)),
                iced::widget::row![
                    button(tx("Play", 13.0, col(2))).on_press_maybe((!ids.is_empty()).then(|| Msg::PlayList(ids.clone(), 0, None))).padding(8).style(|_, _| btn_primary()),
                    button(tx("Shuffle", 13.0, col(5))).on_press_maybe((!ids.is_empty()).then(|| {
                        let mut shuffled = ids.clone();
                        for i in (1..shuffled.len()).rev() {
                            let j = rnd_usize(i + 1);
                            shuffled.swap(i, j);
                        }
                        Msg::PlayList(shuffled, 0, None)
                    })).padding(8).style(|_, s| btn_clear(s)),
                ]
                .spacing(8),
            ]
            .spacing(6),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    ]
    .spacing(6)
    .padding(20);
    for (i, t) in a.tracks.iter().enumerate() {
        c = c.push(track_row(app, t.clone(), i, false, None));
    }
    scroll(c)
}

// artists ---------------------------------------------------------------

fn artists_view(app: &App) -> E<'_> {
    if app.tracks.is_empty() {
        return welcome(app);
    }
    let mut cards = vec![];
    for a in &app_artists(app) {
        if !matches_query(app, &a.name) {
            continue;
        }
        cards.push(
            button(
                iced::widget::column![
                    art_block(a.art.clone(), 120.0, true),
                    tx(a.name.clone(), 14.0, col(5)).font(bold()),
                    tx(format!("{} songs", a.count), 12.0, col(6)),
                ]
                .spacing(4)
                .align_x(Alignment::Center)
                .width(Length::Fixed(140.0)),
            )
            .padding(8)
            .on_press(Msg::Go(View::Artist(a.name.clone())))
            .style(|_, _| card_button())
            .into(),
        );
    }
    if cards.is_empty() {
        return container(tx("No artists match.", 13.0, col(6))).padding(20).into();
    }
    grid_of(cards, 6)
}

fn artist_detail<'a>(app: &'a App, name: &str) -> E<'a> {
    let artists = app_artists(app);
    let Some(a) = artists.iter().find(|x| x.name == name) else {
        return container(tx("Artist not found.", 13.0, col(6))).padding(20).into();
    };
    let mut c = iced::widget::column![
        back_button(View::Artists),
        iced::widget::row![
            art_block(a.art.clone(), 120.0, true),
            iced::widget::column![
                tx(a.name.clone(), 26.0, col(5)).font(bold()),
                tx(format!("{} albums · {} songs", a.albums.len(), a.count), 13.0, col(6)),
            ]
            .spacing(6),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    ]
    .spacing(8)
    .padding(20);
    for al in &a.albums {
        let ids: Vec<String> = al.tracks.iter().map(|t| t.id.clone()).collect();
        c = c.push(
            iced::widget::row![
                art_block(al.art.clone(), 56.0, false),
                iced::widget::column![
                    tx(al.name.clone(), 14.0, col(5)).font(bold()),
                    tx(format!("{} · {} songs", al.year.map(|y| y.to_string()).unwrap_or_default(), al.tracks.len()), 12.0, col(6)),
                ]
                .spacing(2)
                .width(Length::Fill),
                button(tx("Play", 12.0, col(5))).on_press(Msg::PlayList(ids, 0, None)).padding(6).style(|_, s| btn_clear(s)),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .padding(6),
        );
    }
    scroll(c)
}

// songs ----------------------------------------------------------------

fn songs_view(app: &App) -> E<'_> {
    if app.tracks.is_empty() {
        return welcome(app);
    }
    let mut songs: Vec<&Track> = app
        .tracks
        .iter()
        .filter(|t| matches_query(app, &t.title) || matches_query(app, &t.artist) || matches_query(app, &t.album))
        .collect();
    songs.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    let mut c = iced::widget::column![tx("Songs", 24.0, col(5)).font(bold())].spacing(4).padding(20);
    for (i, t) in songs.into_iter().enumerate() {
        c = c.push(track_row(app, t.clone(), i, true, None));
    }
    scroll(c)
}

fn track_row<'a>(app: &'a App, t: Track, i: usize, show_album: bool, pl_id: Option<String>) -> E<'a> {
    let ids = vec![t.id.clone()];
    let is_current = current_track(app).map(|c| c.id == t.id).unwrap_or(false);
    let num = if is_current && app.playing {
        tx("▶", 12.0, col(8))
    } else {
        tx(format!("{}", i + 1), 12.0, col(6))
    };
    let mut r = iced::widget::row![
        button(num).on_press(Msg::PlayList(ids, 0, None)).padding(4).style(|_, s| btn_clear(s)),
        art_block(t.art_key.as_ref().and_then(|k| app.arts.get(k)).cloned(), 36.0, false),
        iced::widget::column![tx(t.title.clone(), 14.0, col(5)), tx(t.artist.clone(), 12.0, col(6))]
            .spacing(1)
            .width(Length::FillPortion(4)),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if show_album {
        r = r.push(tx(t.album.clone(), 12.0, col(6)).width(Length::FillPortion(3)));
    }
    r = r.push(tx(format!("{} kbps", t.bitrate.unwrap_or(0)), 11.0, col(6)).width(Length::Fixed(64.0)));
    r = r.push(tx(fmt_time(t.duration), 12.0, col(6)).width(Length::Fixed(48.0)));
    let mut acts = iced::widget::row![].spacing(2);
    acts = acts.push(
        button(tx("+", 14.0, col(6))).on_press(Msg::Enqueue(t.id.clone())).padding(3).style(|_, s| btn_clear(s)),
    );
    acts = acts.push(
        button(tx("♪", 14.0, col(6))).on_press(Msg::PlaylistModal(Some(t.id.clone()))).padding(3).style(|_, s| btn_clear(s)),
    );
    acts = acts.push(
        button(tx("⤓", 14.0, col(6))).on_press(Msg::Reveal(t.path.clone())).padding(3).style(|_, s| btn_clear(s)),
    );
    if let Some(pl) = pl_id {
        acts = acts.push(
            button(tx("×", 14.0, col(12))).on_press(Msg::PlaylistRemoveTrack(pl, t.id.clone())).padding(3).style(|_, s| btn_clear(s)),
        );
    }
    r = r.push(acts);
    container(r)
        .padding(Padding::new(10.0).left(6).right(6))
        .width(Length::Fill)
        .style(move |_| row_style(is_current))
        .into()
}

// playlists ------------------------------------------------------------

fn playlists_view(app: &App) -> E<'_> {
    let mut cards = vec![];
    for p in &app.playlists {
        let live = app.live_ids(p.track_ids.iter());
        let first_art = live
            .first()
            .and_then(|id| app.track_by_id(id))
            .and_then(|t| t.art_key.as_ref().and_then(|k| app.arts.get(k)).cloned());
        let play_msg = if live.is_empty() { None } else { Some(Msg::PlayList(live.clone(), 0, Some(p.id.clone()))) };
        cards.push(
            button(
                iced::widget::column![
                    art_with_play(first_art, 140.0, play_msg),
                    tx(p.name.clone(), 14.0, col(5)).font(bold()),
                    tx(format!("{} songs", live.len()), 12.0, col(6)),
                ]
                .spacing(4)
                .width(Length::Fixed(140.0)),
            )
            .padding(8)
            .on_press(Msg::Go(View::Playlist(p.id.clone())))
            .style(|_, _| card_button())
            .into(),
        );
    }
    let mut c = iced::widget::column![
        tx("Playlists", 24.0, col(5)).font(bold()),
        button(tx("New playlist", 13.0, col(2))).on_press(Msg::PlaylistModal(None)).padding(8).style(|_, _| btn_primary()),
    ]
    .spacing(8)
    .padding(20);
    if app.playlists.is_empty() {
        c = c.push(tx("No playlists yet. Use the ♪ button on any song to start one.", 13.0, col(6)));
    }
    c = c.push(grid_of(cards, 6));
    scroll(c)
}

fn playlist_detail<'a>(app: &'a App, id: &str) -> E<'a> {
    let Some(p) = app.playlists.iter().find(|p| p.id == id) else {
        return container(tx("Playlist not found.", 13.0, col(6))).padding(20).into();
    };
    let live: Vec<Track> = p.track_ids.iter().filter_map(|tid| app.track_by_id(tid).cloned()).collect();
    let ids: Vec<String> = live.iter().map(|t| t.id.clone()).collect();
    let mut c = iced::widget::column![
        back_button(View::Playlists),
        iced::widget::row![
            iced::widget::column![
                tx(p.name.clone(), 26.0, col(5)).font(bold()),
                tx(format!("{} songs", live.len()), 13.0, col(6)),
                iced::widget::row![
                    button(tx("Play", 13.0, col(2)))
                        .on_press_maybe((!ids.is_empty()).then(|| Msg::PlayList(ids.clone(), 0, Some(p.id.clone()))))
                        .padding(8)
                        .style(|_, _| btn_primary()),
                    button(tx("Delete playlist", 13.0, col(12))).on_press(Msg::PlaylistDelete(p.id.clone())).padding(8).style(|_, s| btn_clear(s)),
                ]
                .spacing(8),
            ]
            .spacing(6),
        ]
        .padding(Padding::new(0.0).bottom(12)),
    ]
    .spacing(6)
    .padding(20);
    for (i, t) in live.iter().enumerate() {
        c = c.push(track_row(app, t.clone(), i, true, Some(p.id.clone())));
    }
    scroll(c)
}

// videos ---------------------------------------------------------------

fn videos_view(app: &App) -> E<'_> {
    let mut c = iced::widget::column![tx("Videos", 24.0, col(5)).font(bold())].spacing(8).padding(20);
    if app.videos.is_empty() {
        c = c.push(tx("No videos. Add a folder with video files in Settings.", 13.0, col(6)));
    }
    for v in &app.videos {
        if !matches_query(app, &v.title) {
            continue;
        }
        let res = if v.height > 0 {
            if v.height >= 2000 { " · 4K".to_string() } else { format!(" · {}p", v.height) }
        } else {
            String::new()
        };
        let dur = if v.duration > 0.0 { format!(" · {}", fmt_time(v.duration)) } else { String::new() };
        c = c.push(
            container(
                iced::widget::row![
                    iced::widget::column![
                        tx(v.title.clone(), 14.0, col(5)).font(bold()),
                        tx(format!("{} · {} MB{}{}", v.ext, v.size / (1024 * 1024), res, dur), 12.0, col(6)),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(tx("Open", 13.0, col(2))).on_press(Msg::OpenVideo(v.clone())).padding(8).style(|_, _| btn_primary()),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(10)
            .style(|_| card_style())
            .width(Length::Fill),
        );
    }
    scroll(c)
}

// plugins / settings ---------------------------------------------------

fn plugins_view(app: &App) -> E<'_> {
    let mut c = iced::widget::column![
        tx("Plugin Center", 24.0, col(5)).font(bold()),
        tx("Themes, DSP presets and visualizers are built into the Rust version. JavaScript plugins from the Electron version do not carry over.", 12.0, col(6)),
    ]
    .spacing(10)
    .padding(20);
    c = c.push(tx("Themes", 16.0, col(5)).font(bold()));
    for t in BUILTIN_THEMES.iter() {
        c = c.push(setting_row(t.name, app.settings.theme_id == t.id, Msg::Patch(Patch::Theme(t.id.to_string()))));
    }
    c = c.push(tx("DSP presets", 16.0, col(5)).font(bold()));
    for d in BUILTIN_DSP.iter() {
        c = c.push(setting_row(d.name, app.settings.dsp_id == d.id, Msg::Patch(Patch::Dsp(d.id.to_string()))));
    }
    c = c.push(tx("Visualizers", 16.0, col(5)).font(bold()));
    for v in BUILTIN_VIZ.iter() {
        c = c.push(setting_row(v.name, app.settings.viz_id == v.id, Msg::Patch(Patch::Viz(v.id.to_string()))));
    }
    scroll(c)
}

fn settings_view(app: &App) -> E<'_> {
    let mut c = iced::widget::column![tx("Settings", 24.0, col(5)).font(bold())].spacing(10).padding(20);

    c = c.push(tx("Library folders", 16.0, col(5)).font(bold()));
    for f in &app.folders {
        c = c.push(
            iced::widget::row![
                tx(f.clone(), 12.0, col(6)).width(Length::Fill),
                button(tx("Rescan", 12.0, col(5))).on_press(Msg::RescanAll).padding(4).style(|_, s| btn_clear(s)),
                button(tx("Remove", 12.0, col(12))).on_press(Msg::RemoveFolder(f.clone())).padding(4).style(|_, s| btn_clear(s)),
            ]
            .spacing(8)
            .padding(4),
        );
    }
    c = c.push(
        iced::widget::row![
            button(tx("Add folder…", 13.0, col(2))).on_press(Msg::PickFolders).padding(8).style(|_, _| btn_primary()),
            button(tx("Rescan all", 13.0, col(5))).on_press(Msg::RescanAll).padding(8).style(|_, s| btn_clear(s)),
            button(tx("Clear library", 13.0, col(12))).on_press(Msg::ClearLibrary).padding(8).style(|_, s| btn_clear(s)),
        ]
        .spacing(8),
    );

    c = c.push(tx("Equalizer (10-band)", 16.0, col(5)).font(bold()));
    for i in 0..10 {
        c = c.push(
            iced::widget::row![
                tx(label_freq(EQ_FREQS[i]), 12.0, col(6)).width(Length::Fixed(52.0)),
                slider(-12.0..=12.0, app.settings.eq[i], move |v| Msg::SetEqBand(i, v)).width(Length::Fill),
                tx(format!("{:+.0} dB", app.settings.eq[i]), 12.0, col(6)).width(Length::Fixed(56.0)),
            ]
            .spacing(8),
        );
    }
    c = c.push(
        iced::widget::row![
            tx("Preamp", 12.0, col(6)).width(Length::Fixed(52.0)),
            slider(-12.0..=12.0, app.settings.preamp, Msg::SetPreamp).width(Length::Fill),
            tx(format!("{:+.0} dB", app.settings.preamp), 12.0, col(6)).width(Length::Fixed(56.0)),
        ]
        .spacing(8),
    );

    c = c.push(tx("Theme", 16.0, col(5)).font(bold()));
    for t in BUILTIN_THEMES.iter() {
        c = c.push(setting_row(t.name, app.settings.theme_id == t.id, Msg::Patch(Patch::Theme(t.id.to_string()))));
    }
    c = c.push(tx("Playback", 16.0, col(5)).font(bold()));
    c = c.push(
        iced::widget::row![
            tx("Shuffle", 13.0, col(5)).width(Length::Fill),
            button(tx(if app.settings.shuffle { "On" } else { "Off" }, 13.0, col(5)))
                .on_press(Msg::Patch(Patch::Shuffle(!app.settings.shuffle)))
                .padding(6)
                .style(|_, s| btn_clear(s)),
        ]
        .padding(4),
    );
    for (label, mode) in [("Off", Repeat::Off), ("All", Repeat::All), ("One", Repeat::One)] {
        c = c.push(
            iced::widget::row![
                tx(format!("Repeat: {label}"), 13.0, col(5)).width(Length::Fill),
                button(tx(if app.settings.repeat == mode { "●" } else { "○" }, 13.0, col(8)))
                    .on_press(Msg::Patch(Patch::Repeat(mode)))
                    .padding(6)
                    .style(|_, s| btn_clear(s)),
            ]
            .padding(4),
        );
    }
    c = c.push(tx("About", 16.0, col(5)).font(bold()));
    c = c.push(tx(
        format!("Ronova {} · Rust + iced · local only, no network", app.version),
        12.0,
        col(6),
    ));
    c = c.push(button(tx("Open data folder", 12.0, col(5))).on_press(Msg::OpenDataFolder).padding(6).style(|_, s| btn_clear(s)));
    scroll(c)
}

fn setting_row<'a>(name: &str, active: bool, msg: Msg) -> E<'a> {
    iced::widget::row![
        tx(name.to_string(), 13.0, col(5)).width(Length::Fill),
        button(tx(if active { "●" } else { "○" }, 13.0, col(8)))
            .on_press_maybe((!active).then_some(msg))
            .padding(6)
            .style(|_, s| btn_clear(s)),
    ]
    .padding(4)
    .into()
}

fn label_freq(f: f32) -> String {
    if f >= 1000.0 {
        format!("{:.0}k", f / 1000.0)
    } else {
        format!("{:.0}", f)
    }
}

// ---------------------------------------------------------------- dock ---

fn current_track(app: &App) -> Option<&Track> {
    if app.qi < 0 {
        None
    } else {
        app.queue.get(app.qi as usize).and_then(|id| app.track_by_id(id))
    }
}

fn dock(app: &App) -> E<'_> {
    let Some(t) = current_track(app) else { return iced::widget::horizontal_space().into() };
    let art = t.art_key.as_ref().and_then(|k| app.arts.get(k)).cloned();
    let viz = iced::widget::canvas(VizCanvas {
        data: Arc::clone(&app.viz),
        kind: app.settings.viz_id.to_string(),
        colors: vec![col(8), col(9), col(10)],
    })
    .width(Length::Fixed(180.0))
    .height(Length::Fixed(64.0));
    let repeat_glyph = match app.settings.repeat {
        Repeat::Off => "→",
        Repeat::All => "⟲",
        Repeat::One => "①",
    };
    let next_repeat = match app.settings.repeat {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    };
    container(
        iced::widget::row![
            art_block(art, 44.0, false),
            iced::widget::column![tx(t.title.clone(), 14.0, col(5)), tx(t.artist.clone(), 12.0, col(6))]
                .spacing(1)
                .width(Length::Fixed(160.0)),
            iced::widget::column![
                iced::widget::row![
                    glyph_btn("⇄", if app.settings.shuffle { col(8) } else { col(6) }, Msg::Patch(Patch::Shuffle(!app.settings.shuffle))),
                    glyph_btn("◀◀", col(5), Msg::Prev),
                    play_pause_button(app, 34.0),
                    glyph_btn("▶▶", col(5), Msg::Next(false)),
                    glyph_btn(repeat_glyph, if app.settings.repeat == Repeat::Off { col(6) } else { col(8) }, Msg::Patch(Patch::Repeat(next_repeat))),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                iced::widget::row![
                    tx(fmt_time(app.time), 11.0, col(6)),
                    slider(0.0..=app.dur.max(0.1), app.time.min(app.dur.max(0.1)), |v| Msg::SeekTo(v)).width(Length::Fill),
                    tx(fmt_time(app.dur), 11.0, col(6)),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fixed(340.0)),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
            viz,
            iced::widget::row![
                glyph_btn(if app.settings.volume > 0.0 { "♥" } else { "×" }, col(6), Msg::SetVolume(if app.settings.volume > 0.0 { 0.0 } else { 0.8 })),
                slider(0.0..=1.0, app.settings.volume, Msg::SetVolume).width(Length::Fixed(100.0)),
                glyph_btn("☰", if app.queue_open { col(8) } else { col(6) }, Msg::ToggleQueue),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fixed(190.0)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(10)
    .style(|_| dock_style())
    .width(Length::Fill)
    .into()
}

fn glyph_btn<'a>(glyph: &str, color: iced::Color, msg: Msg) -> E<'a> {
    button(tx(glyph.to_string(), 14.0, color)).on_press(msg).padding(6).style(|_, s| btn_clear(s)).into()
}

fn play_pause_button<'a>(app: &'a App, size: f32) -> E<'a> {
    let glyph = if app.playing { "❚❚" } else { "▶" };
    button(tx(glyph.to_string(), (size * 0.34) as f64, col(2)))
        .on_press(Msg::Toggle)
        .padding(size * 0.28)
        .style(|_, _| btn_primary())
        .into()
}

fn back_button(to: View) -> Element<'static, Msg> {
    button(tx("← Back", 13.0, col(6))).on_press(Msg::Go(to)).padding(6).style(|_, s| btn_clear(s)).into()
}

// -------------------------------------------------------- queue panel ---

fn queue_panel<'a>(app: &'a App) -> E<'a> {
    let mut c = iced::widget::column![
        iced::widget::row![
            tx("Queue", 16.0, col(5)).font(bold()),
            iced::widget::horizontal_space(),
            button(tx("×", 14.0, col(6))).on_press(Msg::ToggleQueue).padding(4).style(|_, s| btn_clear(s)),
        ]
        .padding(12),
    ]
    .spacing(4);
    for (i, id) in app.queue.iter().enumerate() {
        if let Some(t) = app.track_by_id(id) {
            let on = i as i32 == app.qi;
            c = c.push(
                container(
                    iced::widget::row![
                        tx(if on { "▶".to_string() } else { " ".to_string() }, 11.0, col(8)).width(Length::Fixed(16.0)),
                        iced::widget::column![
                            tx(t.title.clone(), 13.0, if on { col(8) } else { col(5) }),
                            tx(t.artist.clone(), 11.0, col(6)),
                        ]
                        .width(Length::Fill),
                        button(tx("×", 12.0, col(6))).on_press(Msg::QueueRemove(i)).padding(2).style(|_, s| btn_clear(s)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::new(10.0).top(4).bottom(4))
                .width(Length::Fill)
                .style(move |_| row_style(on)),
            );
        }
    }
    container(scroll(c)).width(Length::Fixed(300.0)).height(Length::Fill).style(|_| side_bg()).into()
}

// ------------------------------------------------------- full player ---

fn full_player<'a>(app: &'a App) -> E<'a> {
    let Some(t) = current_track(app) else { return iced::widget::vertical_space().into() };
    let art = t.art_key.as_ref().and_then(|k| app.arts.get(k)).cloned();
    let active = active_lyric(app);
    let lo = active.saturating_sub(6);
    let hi = (active + 7).min(app.lyrics.len());
    let mut lyrics = iced::widget::column![].spacing(6).align_x(Alignment::Center);
    if app.lyrics.is_empty() {
        lyrics = lyrics.push(tx("No lyrics for this track. Put a .lrc file with the same name next to it and rescan.", 12.0, col(6)));
    } else {
        for i in lo..hi {
            let line = &app.lyrics[i].1;
            lyrics = lyrics.push(
                tx(if line.is_empty() { "…".to_string() } else { line.clone() }, if i == active { 16.0 } else { 13.0 }, if i == active { col(8) } else { col(6) })
                    .font(if i == active { bold() } else { regular() }),
            );
        }
    }
    let bg_viz = iced::widget::canvas(VizCanvas {
        data: Arc::clone(&app.viz),
        kind: app.settings.viz_id.to_string(),
        colors: vec![col(8), col(9), col(10)],
    })
    .width(Length::Fill)
    .height(Length::Fill);
    container(
        iced::widget::stack![
            bg_viz,
            container(
                iced::widget::column![
                    iced::widget::row![
                        iced::widget::horizontal_space(),
                        button(tx("▾", 16.0, col(6))).on_press(Msg::ToggleFull).padding(6).style(|_, s| btn_clear(s)),
                    ]
                    .padding(16),
                    iced::widget::column![
                        art_block(art, 220.0, false),
                        tx(t.title.clone(), 24.0, col(5)).font(bold()),
                        tx(format!("{} · {}", t.artist, t.album), 13.0, col(6)),
                        iced::widget::row![
                            tx(fmt_time(app.time), 11.0, col(6)),
                            slider(0.0..=app.dur.max(0.1), app.time.min(app.dur.max(0.1)), |v| Msg::SeekTo(v)).width(Length::Fill),
                            tx(fmt_time(app.dur), 11.0, col(6)),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .width(Length::Fixed(420.0)),
                        iced::widget::row![
                            glyph_btn("◀◀", col(5), Msg::Prev),
                            play_pause_button(app, 44.0),
                            glyph_btn("▶▶", col(5), Msg::Next(false)),
                        ]
                        .spacing(14)
                        .align_y(Alignment::Center),
                        lyrics,
                    ]
                    .spacing(10)
                    .align_x(Alignment::Center),
                ]
                .spacing(8),
            )
            .width(Length::Fill)
            .height(Length::Fill),
        ],
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(|_| overlay_style())
    .into()
}

fn active_lyric(app: &App) -> usize {
    let mut active = 0;
    for (i, (t, _)) in app.lyrics.iter().enumerate() {
        if app.time >= *t {
            active = i;
        }
    }
    active
}

// ------------------------------------------------------- playlist modal ---

fn playlist_modal<'a>(app: &'a App) -> E<'a> {
    let mut c = iced::widget::column![tx("Add to playlist", 16.0, col(5)).font(bold())].spacing(6);
    for p in &app.playlists {
        let tid = app.playlist_picker.clone();
        c = c.push(
            button(tx(p.name.clone(), 13.0, col(5)))
                .on_press_maybe(tid.map(|tid| Msg::PlaylistAdd(p.id.clone(), tid)))
                .padding(6)
                .width(Length::Fill)
                .style(|_, s| btn_clear(s)),
        );
    }
    c = c.push(
        iced::widget::row![
            text_input("New playlist name...", &app.new_playlist_name)
                .on_input(Msg::NewPlaylistName)
                .on_submit(Msg::PlaylistCreate)
                .width(Length::Fill)
                .size(13)
                .padding(6),
            button(tx("Create", 13.0, col(2))).on_press(Msg::PlaylistCreate).padding(6).style(|_, _| btn_primary()),
        ]
        .spacing(6),
    );
    c = c.push(button(tx("Close", 12.0, col(6))).on_press(Msg::PlaylistModal(None)).padding(4).style(|_, s| btn_clear(s)));
    container(container(c.padding(14).max_width(320)).padding(14).style(|_| panel_style()))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| overlay_style())
        .into()
}

// --------------------------------------------------------- video view ---

fn video_view<'a>(app: &'a App) -> E<'a> {
    let st = app.video_stats.lock().unwrap().clone();
    let mut layers = iced::widget::stack![];
    // the frame
    let frame = app.video_frame.0.lock().unwrap().clone();
    match frame {
        Some(handle) => layers = layers.push(
            container(
                image(handle)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(iced::ContentFit::Contain),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| black_style()),
        ),
        None => {
            let msg = if let Some(err) = &st.err { err.clone() } else { "Loading…".to_string() };
            layers = layers.push(
                container(tx(msg, 14.0, col(6))).center_x(Length::Fill).center_y(Length::Fill).style(|_| black_style()),
            );
        }
    }
    // top bar
    let title = app.video.as_ref().map(|v| v.title.clone()).unwrap_or_default();
    layers = layers.push(
        container(
            iced::widget::row![
                button(tx("×", 16.0, col(5))).on_press(Msg::VideoClose).padding(6).style(|_, s| btn_clear(s)),
                tx(title, 14.0, col(5)),
                iced::widget::horizontal_space(),
                button(tx("⛶", 14.0, col(5))).on_press(Msg::VideoFullscreen).padding(6).style(|_, s| btn_clear(s)),
            ]
            .spacing(8),
        )
        .width(Length::Fill)
        .padding(8)
        .align_y(Alignment::Start),
    );
    // bottom hud
    let audio_sel = st.tracks.iter().any(|t| t.kind == "audio" && t.selected);
    let controls = iced::widget::row![
        glyph_btn(if st.paused { "▶" } else { "❚❚" }, col(5), Msg::VideoToggle),
        glyph_btn("−10s", col(6), Msg::VideoSeekBy(-10.0)),
        glyph_btn("+10s", col(6), Msg::VideoSeekBy(10.0)),
        tx(format!("{:.1}x", st.speed), 12.0, col(6)),
        iced::widget::horizontal_space(),
        glyph_btn("CC", if st.tracks.iter().any(|t| t.kind == "sub" && t.selected) { col(8) } else { col(6) }, Msg::VideoPanel(2)),
        glyph_btn("Spd", col(6), Msg::VideoPanel(3)),
        glyph_btn("Audio", if audio_sel { col(8) } else { col(6) }, Msg::VideoPanel(4)),
        glyph_btn("Mark", col(6), Msg::VideoMarker),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    layers = layers.push(
        container(
            iced::widget::column![
                iced::widget::row![
                    tx(fmt_time(st.time), 11.0, col(6)),
                    slider(0.0..=st.duration.max(0.1), st.time.min(st.duration.max(0.1)), |v| Msg::VideoSeek(v)).width(Length::Fill),
                    tx(fmt_time(st.duration), 11.0, col(6)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                controls,
                video_panel(app, st.clone()),
            ]
            .spacing(8),
        )
        .width(Length::Fill)
        .padding(10)
        .align_y(Alignment::End),
    );
    container(layers).width(Length::Fill).height(Length::Fill).style(|_| black_style()).into()
}

fn video_panel<'a>(app: &'a App, st: VStats) -> E<'a> {
    match app.video_ui.panel {
        2 => {
            let mut c = iced::widget::column![tx("Subtitles", 13.0, col(5)).font(bold())].spacing(4);
            for t in st.tracks.iter().filter(|t| t.kind == "sub") {
                c = c.push(
                    button(tx(t.label.clone(), 12.0, if t.selected { col(8) } else { col(5) }))
                        .on_press(Msg::VideoSub(t.id))
                        .padding(4)
                        .style(|_, s| btn_clear(s)),
                );
            }
            c = c.push(button(tx("Load .srt or .vtt…", 12.0, col(5))).on_press(Msg::PickSubtitle).padding(4).style(|_, s| btn_clear(s)));
            panel_box(c)
        }
        3 => {
            let mut c = iced::widget::column![tx("Speed", 13.0, col(5)).font(bold())].spacing(4);
            for r in [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0] {
                c = c.push(
                    button(tx(format!("{r}x"), 12.0, if (st.speed - r).abs() < 0.01 { col(8) } else { col(5) }))
                        .on_press(Msg::VideoSpeed(r))
                        .padding(4)
                        .style(|_, s| btn_clear(s)),
                );
            }
            panel_box(c)
        }
        4 => {
            let mut c = iced::widget::column![tx("Audio tracks", 13.0, col(5)).font(bold())].spacing(4);
            for t in st.tracks.iter().filter(|t| t.kind == "audio") {
                c = c.push(
                    button(tx(t.label.clone(), 12.0, if t.selected { col(8) } else { col(5) }))
                        .on_press(Msg::VideoAudio(t.id))
                        .padding(4)
                        .style(|_, s| btn_clear(s)),
                );
            }
            panel_box(c)
        }
        5 => {
            let mut c = iced::widget::column![button(tx("+ Add marker", 12.0, col(5))).on_press(Msg::VideoMarker).padding(4).style(|_, s| btn_clear(s))].spacing(4);
            if let Some(v) = app.video.as_ref() {
                if let Some(chs) = &v.chapters {
                    for ch in chs {
                        c = c.push(
                            button(tx(format!("{}  {}", fmt_time(ch.t), ch.label), 12.0, col(5)))
                                .on_press(Msg::VideoSeek(ch.t))
                                .padding(4)
                                .style(|_, s| btn_clear(s)),
                        );
                    }
                }
            }
            panel_box(c)
        }
        _ => iced::widget::vertical_space().into(),
    }
}

fn panel_box<'a>(c: iced::widget::Column<'a, Msg>) -> E<'a> {
    container(c.padding(10).spacing(4)).padding(4).max_width(280).style(|_| panel_style()).into()
}

// -------------------------------------------------------------- canvas ---

pub struct VizCanvas {
    pub data: Arc<Mutex<VizData>>,
    pub kind: String,
    pub colors: Vec<iced::Color>,
}

impl<Message: std::fmt::Debug + Send + 'static> canvas::Program<Message> for VizCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        _renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let data = self.data.lock().unwrap().clone();
        let mut f = canvas::Frame::new(_renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let cols: Vec<iced::Color> = if self.colors.is_empty() {
            vec![col(8)]
        } else {
            self.colors.clone()
        };
        if self.kind == "viz-bars" {
            let gap = w / VIZ_BINS as f32;
            let bw = gap * 0.62;
            for i in 0..VIZ_BINS {
                let v = data.freq.get(i).copied().unwrap_or(0.0);
                let bh = (v * h * 0.92).max(3.0);
                f.fill_rectangle(
                    iced::Point::new(i as f32 * gap + (gap - bw) / 2.0, h - bh),
                    iced::Size::new(bw, bh),
                    cols[i % cols.len()],
                );
            }
        } else if self.kind == "viz-scope" {
            let (cx, cy) = (w / 2.0, h / 2.0);
            let m = w.min(h);
            let base = m * 0.28;
            for i in 0..180 {
                let a = i as f32 / 180.0 * std::f32::consts::PI * 2.0;
                let step = (data.wave.len() / 180).max(1);
                let v = data.wave.get((i * step).min(data.wave.len().saturating_sub(1))).copied().unwrap_or(0.0);
                let r = base + v * m * 0.12;
                let p = iced::Point::new(cx + a.cos() * r, cy + a.sin() * r);
                f.fill(&canvas::Path::circle(p, 1.6), cols[0]);
            }
            f.fill(&canvas::Path::circle(iced::Point::new(cx, cy), base * 0.8), with_alpha(cols[0], 0.15));
        } else {
            // Fluid Mesh: overlapping pulsing blobs driven by low/mid/high energy
            let e: Vec<f32> = (0..3)
                .map(|k| {
                    let lo = (k * 21 + 1).min(VIZ_BINS - 1);
                    let hi = ((k + 1) * 28).clamp(lo + 1, VIZ_BINS);
                    (lo..hi).map(|i| data.freq.get(i).copied().unwrap_or(0.0)).fold(0.0f32, f32::max)
                })
                .collect();
            for i in 0..6 {
                let en = e[i % 3];
                let x = w * (0.5 + 0.34 * (0.28 * (i as f32 + 1.0) + i as f32 * 1.7).sin());
                let y = h * (0.5 + 0.34 * (0.23 * (i as f32 + 2.0) + i as f32 * 2.3).cos());
                let r = w.min(h) * (0.32 + 0.5 * en);
                f.fill(
                    &canvas::Path::circle(iced::Point::new(x, y), r),
                    with_alpha(cols[i % cols.len()], 0.10 + 0.22 * en),
                );
            }
        }
        vec![f.into_geometry()]
    }
}

fn with_alpha(c: iced::Color, a: f32) -> iced::Color {
    iced::Color { a, ..c }
}

// ------------------------------------------------------------- widgets ---

fn tx<'a>(s: impl Into<String>, size: f64, c: iced::Color) -> iced::widget::Text<'a> {
    text(s.into()).size(size as f32).style(move |_| iced::widget::text::Style { color: Some(c) })
}

fn art_block(
    handle: Option<iced::widget::image::Handle>,
    size: f32,
    round: bool,
) -> Element<'static, Msg> {
    match handle {
        Some(h) => {
            container(
                image(h)
                    .width(Length::Fixed(size))
                    .height(Length::Fixed(size))
                    .content_fit(iced::ContentFit::Cover),
            )
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .style(move |_| if round { art_round_style() } else { art_style() })
            .into()
        }
        None => {
            container(tx("♫", (size * 0.4) as f64, col(6)))
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .center_x(Length::Fixed(size))
                .center_y(Length::Fixed(size))
                .style(move |_| if round { art_round_style() } else { art_style() })
                .into()
        }
    }
}

fn art_with_play(
    handle: Option<iced::widget::image::Handle>,
    size: f32,
    msg: Option<Msg>,
) -> Element<'static, Msg> {
    let mut col = iced::widget::column![art_block(handle, size, false)].width(Length::Fixed(size));
    if let Some(m) = msg {
        col = col.push(button(tx("▶", 18.0, iced::Color::WHITE)).on_press(m).padding(10).style(|_, _| btn_primary()));
    }
    col.into()
}

fn scroll<'a>(c: iced::widget::Column<'a, Msg>) -> E<'a> {
    iced::widget::scrollable(c).height(Length::Fill).width(Length::Fill).into()
}

fn grid_of(cards: Vec<E<'_>>, per_row: usize) -> E<'_> {
    let per = per_row.max(1);
    let mut items = cards.into_iter();
    let mut col = iced::widget::column![].spacing(8).padding(16);
    loop {
        let mut r = iced::widget::row![].spacing(8);
        let mut taken = 0;
        for _ in 0..per {
            match items.next() {
                Some(card) => {
                    r = r.push(card);
                    taken += 1;
                }
                None => break,
            }
        }
        if taken == 0 {
            break;
        }
        col = col.push(r);
    }
    scroll(col)
}

pub fn rnd_usize(n: usize) -> usize {
    (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(7)
        .wrapping_mul(2654435761)
        .wrapping_add(n))
        % n.max(1)
}

// ---------------------------------------------------------------- fonts ---

pub fn bold() -> iced::Font {
    iced::Font { weight: iced::font::Weight::Bold, ..iced::Font::default() }
}

pub fn regular() -> iced::Font {
    iced::Font::default()
}

// --------------------------------------------------------------- styles ---

use iced::widget::container as cw;

fn side_bg() -> cw::Style {
    cw::Style { background: Some(iced::Background::Color(col(1))), ..Default::default() }
}

fn dock_style() -> cw::Style {
    cw::Style { background: Some(iced::Background::Color(col(1))), ..Default::default() }
}

fn card_style() -> cw::Style {
    cw::Style { background: Some(iced::Background::Color(col(3))), ..Default::default() }
}

fn card_button() -> button::Style {
    button::Style {
        background: Some(iced::Background::Color(col(3))),
        text_color: col(5),
        border: iced::Border { radius: 8.0.into(), ..Default::default() },
        ..Default::default()
    }
}

fn row_style(current: bool) -> cw::Style {
    cw::Style {
        background: Some(iced::Background::Color(col(if current { 4 } else { 3 }))),
        border: iced::Border {
            radius: 6.0.into(),
            width: if current { 1.0 } else { 0.0 },
            color: col(8),
        },
        ..Default::default()
    }
}

fn panel_style() -> cw::Style {
    cw::Style {
        background: Some(iced::Background::Color(col(3))),
        border: iced::Border { radius: 10.0.into(), width: 1.0, color: col(4) },
        ..Default::default()
    }
}

fn overlay_style() -> cw::Style {
    cw::Style {
        background: Some(iced::Background::Color(with_alpha(col(2), 0.94))),
        ..Default::default()
    }
}

fn black_style() -> cw::Style {
    cw::Style { background: Some(iced::Background::Color(iced::Color::BLACK)), ..Default::default() }
}

fn art_style() -> cw::Style {
    cw::Style {
        background: Some(iced::Background::Color(col(4))),
        border: iced::Border { radius: 6.0.into(), ..Default::default() },
        ..Default::default()
    }
}

fn art_round_style() -> cw::Style {
    cw::Style {
        background: Some(iced::Background::Color(col(4))),
        border: iced::Border { radius: iced::border::Radius::from(999.0), ..Default::default() },
        ..Default::default()
    }
}

fn side_btn_style(s: button::Status, active: bool) -> button::Style {
    let mut st = button::Style { ..Default::default() };
    if active {
        st.background = Some(iced::Background::Color(col(3)));
        st.border = iced::Border { radius: 6.0.into(), ..Default::default() };
    }
    match s {
        button::Status::Hovered => {
            st.background = Some(iced::Background::Color(col(3)));
            st.border = iced::Border { radius: 6.0.into(), ..Default::default() };
        }
        _ => {}
    }
    st.text_color = col(5);
    st
}

fn btn_clear(s: button::Status) -> button::Style {
    let mut st = button::Style { text_color: col(5), ..Default::default() };
    if s == button::Status::Hovered {
        st.background = Some(iced::Background::Color(col(3)));
        st.border = iced::Border { radius: 6.0.into(), ..Default::default() };
    }
    st
}

fn btn_primary() -> button::Style {
    button::Style {
        background: Some(iced::Background::Color(col(8))),
        text_color: col(2),
        border: iced::Border { radius: 8.0.into(), ..Default::default() },
        ..Default::default()
    }
}

/// App-level window appearance (background + text).
pub fn app_style() -> iced::application::Appearance {
    iced::application::Appearance {
        background_color: col(2),
        text_color: col(5),
    }
}

