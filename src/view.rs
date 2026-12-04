// All UI. Mirrors the screens of the original React app: sidebar, albums/artists/
// songs/playlists views, queue drawer, dock, full player with lyrics, video cinema,
// plugins and settings. Style closures read colors from a global theme cache
// (iced style closures cannot capture app state).
//
// The look is neumorphic ("soft UI"): the whole kit (raised / inset surfaces,
// buttons, sliders, vector icons) lives in neo.rs; this file only assembles it.

use std::sync::{Arc, Mutex, OnceLock, RwLock};

use iced::widget::{button, canvas, container, image, row, slider, text, text_input, vertical_slider};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Msg, Patch, View, VizData};
use crate::models::*;
use crate::neo::{self, Ico};
use crate::video::VStats;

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
            container(neo::raised(
                container(tx(m.clone(), 13.0, col(5))).padding(Padding::new(10.0).left(20).right(20)).max_width(560),
                neo::R_CTRL,
                0.6,
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .align_y(Alignment::End)
            .padding(Padding::new(0.0).bottom(150)),
        );
    }
    s.into()
}

fn page_padding() -> Padding {
    Padding { top: 18.0, right: 30.0, bottom: 30.0, left: 24.0 }
}

fn ic<'a>(kind: Ico, size: f32, color: iced::Color) -> E<'a> {
    neo::icon(kind, size, color)
}

/// Flat icon button for list actions.
fn ibtn<'a>(kind: Ico, size: f32, color: iced::Color, msg: Msg) -> E<'a> {
    button(ic(kind, size, color)).on_press(msg).padding(7).style(|_, s| neo::flat_btn(s)).into()
}

/// A raised settings-style card with an accent heading.
fn section<'a>(title: &str, body: iced::widget::Column<'a, Msg>) -> E<'a> {
    neo::raised_sized(
        container(
            iced::widget::column![tx(title.to_string(), 16.0, neo::accent()).font(bold()), body.spacing(10)].spacing(16),
        )
        .padding(22),
        neo::R_PANEL,
        0.7,
        Length::Fill,
        Length::Shrink,
    )
}

// -------------------------------------------------------------- top bar ---

fn top_bar(app: &App) -> E<'_> {
    row![
        row![ic(Ico::Note, 24.0, neo::accent()), tx("RONOVA", 16.0, neo::accent()).font(bold())]
            .spacing(10)
            .align_y(Alignment::Center),
        iced::widget::horizontal_space(),
        text_input("Search music…", &app.query)
            .on_input(Msg::Search)
            .width(Length::Fixed(290.0))
            .size(13)
            .padding(Padding::new(10.0).left(18).right(18))
            .style(|_, s| neo::input_style(s)),
    ]
    .padding(Padding { top: 18.0, right: 28.0, bottom: 4.0, left: 30.0 })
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
    let mut c = iced::widget::column![].spacing(6).padding(14);
    for (v, label) in items {
        let active = view_kind_eq(&app.view, &v) || std::mem::discriminant(&app.view) == std::mem::discriminant(&v);
        c = c.push(
            button(
                tx(label, 14.0, if active { neo::accent() } else { col(6) }).font(if active { bold() } else { regular() }),
            )
            .on_press(Msg::Go(v.clone()))
            .padding(Padding::new(12.0).left(18))
            .width(Length::Fill)
            .style(move |_, s| neo::nav_btn(s, active)),
        );
    }
    container(neo::raised_sized(c, neo::R_PANEL, 1.0, Length::Fixed(198.0), Length::Fill))
        .padding(Padding { top: 10.0, right: 8.0, bottom: 16.0, left: 22.0 })
        .height(Length::Fill)
        .into()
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
            neo::raised(container(ic(Ico::Note, 46.0, neo::accent())).padding(28), 38.0, 1.0),
            tx("Your music and video, on your machine", 24.0, col(5)).font(bold()),
            tx(
                "Add a folder (or drag one into this window) and Ronova will read the tags, artwork and video details. Nothing leaves your computer.",
                13.0,
                col(6)
            )
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center),
            button(row![ic(Ico::Plus, 16.0, col(2)), tx("Add a folder", 14.0, col(2))].spacing(8).align_y(Alignment::Center))
                .on_press(Msg::PickFolders)
                .padding(Padding::new(12.0).left(24).right(26))
                .style(|_, s| neo::accent_btn(s, neo::R_CTRL)),
        ]
        .spacing(20)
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
        return container(tx("No albums match.", 13.0, col(6))).padding(24).into();
    }
    grid_of(cards, 5)
}

fn album_card(_app: &App, a: &AlbumGroup) -> Element<'static, Msg> {
    let art = a.art.clone();
    neo::raised(
        button(
            iced::widget::column![
                art_block(art, 168.0, false),
                tx(a.name.clone(), 14.0, col(5)).font(bold()),
                tx(a.artist.clone(), 12.0, col(6)),
            ]
            .spacing(5)
            .width(Length::Fixed(168.0)),
        )
        .padding(10)
        .on_press(Msg::Go(View::Album(a.key.clone())))
        .style(|_, s| neo::ghost(s, neo::R_CARD)),
        neo::R_CARD,
        0.8,
    )
}

fn album_detail<'a>(app: &'a App, key: &str) -> E<'a> {
    let albums = app_albums(app);
    let Some(a) = albums.iter().find(|x| x.key == key) else {
        return container(tx("Album not found.", 13.0, col(6))).padding(24).into();
    };
    let ids: Vec<String> = a.tracks.iter().map(|t| t.id.clone()).collect();
    let play_btn = button(row![ic(Ico::Play, 16.0, col(2)), tx("Play", 14.0, col(2))].spacing(8).align_y(Alignment::Center))
        .on_press_maybe((!ids.is_empty()).then(|| Msg::PlayList(ids.clone(), 0, None)))
        .padding(Padding::new(10.0).left(20).right(22))
        .style(|_, s| neo::accent_btn(s, neo::R_CTRL));
    let shuffle_msg = (!ids.is_empty()).then(|| {
        let mut shuffled = ids.clone();
        for i in (1..shuffled.len()).rev() {
            let j = rnd_usize(i + 1);
            shuffled.swap(i, j);
        }
        Msg::PlayList(shuffled, 0, None)
    });
    let shuffle_btn = neo::pill(
        row![ic(Ico::Shuffle, 16.0, col(5)), tx("Shuffle", 14.0, col(5))].spacing(8).align_y(Alignment::Center),
        shuffle_msg,
        Padding::new(10.0).left(18).right(20),
    );
    let mut c = iced::widget::column![
        back_button(View::Albums),
        row![
            neo::raised(art_block(a.art.clone(), 140.0, false), 20.0, 0.9),
            iced::widget::column![
                tx(a.name.clone(), 28.0, col(5)).font(bold()),
                tx(format!("{}  ·  {} songs", a.artist, a.tracks.len()), 13.0, col(6)),
                row![play_btn, shuffle_btn].spacing(14).align_y(Alignment::Center),
            ]
            .spacing(10),
        ]
        .spacing(26)
        .align_y(Alignment::Center)
        .padding(Padding::new(0.0).bottom(16).top(6)),
    ]
    .spacing(4)
    .padding(page_padding());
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
        cards.push(neo::raised(
            button(
                iced::widget::column![
                    art_block(a.art.clone(), 120.0, true),
                    tx(a.name.clone(), 14.0, col(5)).font(bold()),
                    tx(format!("{} songs", a.count), 12.0, col(6)),
                ]
                .spacing(5)
                .align_x(Alignment::Center)
                .width(Length::Fixed(120.0)),
            )
            .padding(12)
            .on_press(Msg::Go(View::Artist(a.name.clone())))
            .style(|_, s| neo::ghost(s, neo::R_CARD)),
            neo::R_CARD,
            0.8,
        ));
    }
    if cards.is_empty() {
        return container(tx("No artists match.", 13.0, col(6))).padding(24).into();
    }
    grid_of(cards, 6)
}

fn artist_detail<'a>(app: &'a App, name: &str) -> E<'a> {
    let artists = app_artists(app);
    let Some(a) = artists.iter().find(|x| x.name == name) else {
        return container(tx("Artist not found.", 13.0, col(6))).padding(24).into();
    };
    let mut c = iced::widget::column![
        back_button(View::Artists),
        row![
            neo::raised(art_block(a.art.clone(), 120.0, true), 17.0, 0.9),
            iced::widget::column![
                tx(a.name.clone(), 28.0, col(5)).font(bold()),
                tx(format!("{} albums · {} songs", a.albums.len(), a.count), 13.0, col(6)),
            ]
            .spacing(8),
        ]
        .spacing(26)
        .align_y(Alignment::Center)
        .padding(Padding::new(0.0).bottom(14).top(6)),
    ]
    .spacing(14)
    .padding(page_padding());
    for al in &a.albums {
        let ids: Vec<String> = al.tracks.iter().map(|t| t.id.clone()).collect();
        c = c.push(neo::raised_sized(
            container(
                row![
                    art_block(al.art.clone(), 56.0, false),
                    iced::widget::column![
                        tx(al.name.clone(), 14.0, col(5)).font(bold()),
                        tx(
                            format!("{} · {} songs", al.year.map(|y| y.to_string()).unwrap_or_default(), al.tracks.len()),
                            12.0,
                            col(6)
                        ),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    neo::pill(
                        row![ic(Ico::Play, 14.0, col(5)), tx("Play", 13.0, col(5))].spacing(6).align_y(Alignment::Center),
                        Some(Msg::PlayList(ids, 0, None)),
                        Padding::new(8.0).left(14).right(16),
                    ),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            )
            .padding(12),
            16.0,
            0.5,
            Length::Fill,
            Length::Shrink,
        ));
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
    let mut c = iced::widget::column![tx("Songs", 28.0, col(5)).font(bold())].spacing(4).padding(page_padding());
    for (i, t) in songs.into_iter().enumerate() {
        c = c.push(track_row(app, t.clone(), i, true, None));
    }
    scroll(c)
}

/// Lists stay flat (cheap to draw, easy to scan); only the playing row is pressed in.
fn track_row<'a>(app: &'a App, t: Track, i: usize, show_album: bool, pl_id: Option<String>) -> E<'a> {
    let ids = vec![t.id.clone()];
    let is_current = current_track(app).map(|c| c.id == t.id).unwrap_or(false);
    let num: E<'a> = if is_current && app.playing {
        ic(Ico::Play, 14.0, neo::accent())
    } else {
        tx(format!("{}", i + 1), 12.0, if is_current { neo::accent() } else { col(6) }).into()
    };
    let title_col = if is_current { neo::accent() } else { col(5) };
    let mut r = row![
        button(container(num).center_x(Length::Fixed(26.0)))
            .on_press(Msg::PlayList(ids, 0, None))
            .padding(4)
            .style(|_, s| btn_clear(s)),
        art_block(t.art_key.as_ref().and_then(|k| app.arts.get(k)).cloned(), 40.0, false),
        iced::widget::column![tx(t.title.clone(), 14.0, title_col), tx(t.artist.clone(), 12.0, col(6))]
            .spacing(1)
            .width(Length::FillPortion(4)),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if show_album {
        r = r.push(tx(t.album.clone(), 12.0, col(6)).width(Length::FillPortion(3)));
    }
    r = r.push(tx(format!("{} kbps", t.bitrate.unwrap_or(0)), 11.0, col(6)).width(Length::Fixed(66.0)));
    r = r.push(tx(fmt_time(t.duration), 12.0, col(6)).width(Length::Fixed(48.0)));
    let mut acts = row![].spacing(0);
    acts = acts.push(ibtn(Ico::Plus, 15.0, col(6), Msg::Enqueue(t.id.clone())));
    acts = acts.push(ibtn(Ico::PlaylistAdd, 15.0, col(6), Msg::PlaylistModal(Some(t.id.clone()))));
    acts = acts.push(ibtn(Ico::Folder, 15.0, col(6), Msg::Reveal(t.path.clone())));
    if let Some(pl) = pl_id {
        acts = acts.push(ibtn(Ico::Close, 14.0, col(12), Msg::PlaylistRemoveTrack(pl, t.id.clone())));
    }
    r = r.push(acts);
    container(r)
        .padding(Padding::new(6.0).left(10).right(8))
        .width(Length::Fill)
        .style(move |_| if is_current { neo::inset_style(14.0) } else { container::Style::default() })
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
        cards.push(neo::raised(
            button(
                iced::widget::column![
                    art_with_play(first_art, 140.0, play_msg),
                    tx(p.name.clone(), 14.0, col(5)).font(bold()),
                    tx(format!("{} songs", live.len()), 12.0, col(6)),
                ]
                .spacing(5)
                .width(Length::Fixed(140.0)),
            )
            .padding(10)
            .on_press(Msg::Go(View::Playlist(p.id.clone())))
            .style(|_, s| neo::ghost(s, neo::R_CARD)),
            neo::R_CARD,
            0.8,
        ));
    }
    let mut c = iced::widget::column![
        tx("Playlists", 28.0, col(5)).font(bold()),
        button(row![ic(Ico::Plus, 15.0, col(2)), tx("New playlist", 13.0, col(2))].spacing(8).align_y(Alignment::Center))
            .on_press(Msg::PlaylistModal(None))
            .padding(Padding::new(9.0).left(18).right(20))
            .style(|_, s| neo::accent_btn(s, neo::R_CTRL)),
    ]
    .spacing(14)
    .padding(Padding { top: 18.0, right: 30.0, bottom: 0.0, left: 24.0 });
    if app.playlists.is_empty() {
        c = c.push(tx("No playlists yet. Use the add-to-playlist button on any song to start one.", 13.0, col(6)));
    }
    c = c.push(grid_of(cards, 6));
    scroll(c)
}

fn playlist_detail<'a>(app: &'a App, id: &str) -> E<'a> {
    let Some(p) = app.playlists.iter().find(|p| p.id == id) else {
        return container(tx("Playlist not found.", 13.0, col(6))).padding(24).into();
    };
    let live: Vec<Track> = p.track_ids.iter().filter_map(|tid| app.track_by_id(tid).cloned()).collect();
    let ids: Vec<String> = live.iter().map(|t| t.id.clone()).collect();
    let mut c = iced::widget::column![
        back_button(View::Playlists),
        iced::widget::column![
            tx(p.name.clone(), 28.0, col(5)).font(bold()),
            tx(format!("{} songs", live.len()), 13.0, col(6)),
            row![
                button(row![ic(Ico::Play, 16.0, col(2)), tx("Play", 14.0, col(2))].spacing(8).align_y(Alignment::Center))
                    .on_press_maybe((!ids.is_empty()).then(|| Msg::PlayList(ids.clone(), 0, Some(p.id.clone()))))
                    .padding(Padding::new(10.0).left(20).right(22))
                    .style(|_, s| neo::accent_btn(s, neo::R_CTRL)),
                button(tx("Delete playlist", 13.0, col(12)))
                    .on_press(Msg::PlaylistDelete(p.id.clone()))
                    .padding(Padding::new(10.0).left(14).right(14))
                    .style(|_, s| btn_clear(s)),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .padding(Padding::new(0.0).bottom(16).top(6)),
    ]
    .spacing(4)
    .padding(page_padding());
    for (i, t) in live.iter().enumerate() {
        c = c.push(track_row(app, t.clone(), i, true, Some(p.id.clone())));
    }
    scroll(c)
}

// videos ---------------------------------------------------------------

fn videos_view(app: &App) -> E<'_> {
    let mut c = iced::widget::column![tx("Videos", 28.0, col(5)).font(bold())].spacing(16).padding(page_padding());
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
        c = c.push(neo::raised_sized(
            container(
                row![
                    iced::widget::column![
                        tx(v.title.clone(), 14.0, col(5)).font(bold()),
                        tx(format!("{} · {} MB{}{}", v.ext, v.size / (1024 * 1024), res, dur), 12.0, col(6)),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    button(row![ic(Ico::Play, 14.0, col(2)), tx("Open", 13.0, col(2))].spacing(6).align_y(Alignment::Center))
                        .on_press(Msg::OpenVideo(v.clone()))
                        .padding(Padding::new(9.0).left(16).right(18))
                        .style(|_, s| neo::accent_btn(s, neo::R_CTRL)),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(16),
            neo::R_CARD,
            0.6,
            Length::Fill,
            Length::Shrink,
        ));
    }
    scroll(c)
}

// plugins / settings ---------------------------------------------------

fn plugins_view(app: &App) -> E<'_> {
    let mut themes = iced::widget::column![].spacing(6);
    for t in BUILTIN_THEMES.iter() {
        themes = themes.push(setting_row(t.name, app.settings.theme_id == t.id, Msg::Patch(Patch::Theme(t.id.to_string()))));
    }
    let mut dsp = iced::widget::column![].spacing(6);
    for d in BUILTIN_DSP.iter() {
        dsp = dsp.push(setting_row(d.name, app.settings.dsp_id == d.id, Msg::Patch(Patch::Dsp(d.id.to_string()))));
    }
    let mut viz = iced::widget::column![].spacing(6);
    for v in BUILTIN_VIZ.iter() {
        viz = viz.push(setting_row(v.name, app.settings.viz_id == v.id, Msg::Patch(Patch::Viz(v.id.to_string()))));
    }
    let c = iced::widget::column![
        tx("Plugin Center", 28.0, col(5)).font(bold()),
        tx(
            "Themes, DSP presets and visualizers are built into the Rust version. JavaScript plugins from the Electron version do not carry over.",
            12.0,
            col(6)
        ),
        section("Themes", themes),
        section("DSP presets", dsp),
        section("Visualizers", viz),
    ]
    .spacing(18)
    .padding(page_padding());
    scroll(c)
}

fn settings_view(app: &App) -> E<'_> {
    // library folders
    let mut folders = iced::widget::column![].spacing(8);
    for f in &app.folders {
        folders = folders.push(
            row![
                tx(f.clone(), 12.0, col(6)).width(Length::Fill),
                button(tx("Rescan", 12.0, col(5))).on_press(Msg::RescanAll).padding(6).style(|_, s| btn_clear(s)),
                button(tx("Remove", 12.0, col(12))).on_press(Msg::RemoveFolder(f.clone())).padding(6).style(|_, s| btn_clear(s)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    folders = folders.push(
        row![
            button(row![ic(Ico::Plus, 15.0, col(2)), tx("Add folder…", 13.0, col(2))].spacing(8).align_y(Alignment::Center))
                .on_press(Msg::PickFolders)
                .padding(Padding::new(9.0).left(18).right(20))
                .style(|_, s| neo::accent_btn(s, neo::R_CTRL)),
            neo::pill(tx("Rescan all", 13.0, col(5)), Some(Msg::RescanAll), Padding::new(9.0).left(16).right(16)),
            neo::pill(tx("Clear library", 13.0, col(12)), Some(Msg::ClearLibrary), Padding::new(9.0).left(16).right(16)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    );

    // equalizer: vertical sliders like a real graphic EQ
    let mut bands = row![].spacing(6).width(Length::Fill);
    for i in 0..10 {
        bands = bands.push(
            iced::widget::column![
                tx(format!("{:+.0}", app.settings.eq[i]), 11.0, col(6)),
                vertical_slider(-12.0..=12.0, app.settings.eq[i], move |v| Msg::SetEqBand(i, v))
                    .height(Length::Fixed(150.0))
                    .style(|_, s| neo::slider_style(s)),
                tx(label_freq(EQ_FREQS[i]), 11.0, col(6)),
            ]
            .spacing(10)
            .align_x(Alignment::Center)
            .width(Length::Fill),
        );
    }
    let eq = iced::widget::column![
        bands,
        row![
            tx("Preamp", 12.0, col(6)).width(Length::Fixed(56.0)),
            slider(-12.0..=12.0, app.settings.preamp, Msg::SetPreamp).width(Length::Fill).style(|_, s| neo::slider_style(s)),
            tx(format!("{:+.0} dB", app.settings.preamp), 12.0, col(6)).width(Length::Fixed(56.0)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(18);

    let mut themes = iced::widget::column![].spacing(6);
    for t in BUILTIN_THEMES.iter() {
        themes = themes.push(setting_row(t.name, app.settings.theme_id == t.id, Msg::Patch(Patch::Theme(t.id.to_string()))));
    }

    let mut playback = iced::widget::column![row![
        tx("Shuffle", 14.0, col(5)).width(Length::Fill),
        neo::switch(app.settings.shuffle, Msg::Patch(Patch::Shuffle(!app.settings.shuffle))),
    ]
    .align_y(Alignment::Center)]
    .spacing(8);
    for (label, mode) in [("Off", Repeat::Off), ("All", Repeat::All), ("One", Repeat::One)] {
        playback = playback.push(setting_row(&format!("Repeat: {label}"), app.settings.repeat == mode, Msg::Patch(Patch::Repeat(mode))));
    }

    let about = iced::widget::column![
        tx(format!("Ronova {} · Rust + iced · local only, no network", app.version), 12.0, col(6)),
        neo::pill(tx("Open data folder", 12.0, col(5)), Some(Msg::OpenDataFolder), Padding::new(8.0).left(14).right(14)),
    ]
    .spacing(12);

    let c = iced::widget::column![
        tx("Settings", 28.0, col(5)).font(bold()),
        section("Library folders", folders),
        section("Equalizer (10-band)", eq),
        section("Theme", themes),
        section("Playback", playback),
        section("About", about),
    ]
    .spacing(18)
    .padding(page_padding());
    scroll(c)
}

fn setting_row<'a>(name: &str, active: bool, msg: Msg) -> E<'a> {
    row![
        tx(name.to_string(), 14.0, if active { neo::accent() } else { col(5) }).width(Length::Fill),
        neo::radio(active, (!active).then_some(msg)),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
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
    .width(Length::Fixed(170.0))
    .height(Length::Fixed(56.0));
    let repeat_on = app.settings.repeat != Repeat::Off;
    let repeat_icon = if app.settings.repeat == Repeat::One { Ico::RepeatOne } else { Ico::Repeat };
    let next_repeat = match app.settings.repeat {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    };
    let tint = |on: bool| if on { neo::accent() } else { col(6) };
    let shuffle = app.settings.shuffle;
    let vol = app.settings.volume;

    let controls = row![
        neo::round_toggle(ic(Ico::Shuffle, 18.0, tint(shuffle)), shuffle, Msg::Patch(Patch::Shuffle(!shuffle)), 38.0),
        neo::round_btn(ic(Ico::Prev, 18.0, col(5)), Some(Msg::Prev), 40.0, 0.55),
        play_pause_button(app, 54.0),
        neo::round_btn(ic(Ico::Next, 18.0, col(5)), Some(Msg::Next(false)), 40.0, 0.55),
        neo::round_toggle(ic(repeat_icon, 18.0, tint(repeat_on)), repeat_on, Msg::Patch(Patch::Repeat(next_repeat)), 38.0),
    ]
    .spacing(14)
    .align_y(Alignment::Center);

    let seek = row![
        tx(fmt_time(app.time), 11.0, col(6)),
        slider(0.0..=app.dur.max(0.1), app.time.min(app.dur.max(0.1)), |v| Msg::SeekTo(v))
            .width(Length::Fill)
            .style(|_, s| neo::slider_style(s)),
        tx(fmt_time(app.dur), 11.0, col(6)),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fixed(400.0));

    let bar = row![
        neo::raised(art_block(art, 56.0, false), 9.0, 0.5),
        iced::widget::column![tx(t.title.clone(), 14.0, col(5)).font(bold()), tx(t.artist.clone(), 12.0, col(6))]
            .spacing(2)
            .width(Length::Fixed(180.0)),
        iced::widget::column![controls, seek].spacing(8).align_x(Alignment::Center).width(Length::FillPortion(3)),
        neo::inset(container(viz).padding(6), 16.0, Length::Shrink, Length::Shrink),
        row![
            ibtn(if vol > 0.0 { Ico::Volume } else { Ico::Mute }, 18.0, col(6), Msg::SetVolume(if vol > 0.0 { 0.0 } else { 0.8 })),
            slider(0.0..=1.0, vol, Msg::SetVolume).width(Length::Fixed(96.0)).style(|_, s| neo::slider_style(s)),
            neo::round_toggle(ic(Ico::Queue, 18.0, tint(app.queue_open)), app.queue_open, Msg::ToggleQueue, 38.0),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fixed(210.0)),
    ]
    .spacing(18)
    .align_y(Alignment::Center);

    container(neo::raised_sized(
        container(bar).padding(Padding::new(12.0).left(18).right(18)),
        neo::R_PANEL,
        1.0,
        Length::Fill,
        Length::Shrink,
    ))
    .padding(Padding { top: 8.0, right: 22.0, bottom: 18.0, left: 22.0 })
    .width(Length::Fill)
    .into()
}

fn play_pause_button<'a>(app: &'a App, size: f32) -> E<'a> {
    let kind = if app.playing { Ico::Pause } else { Ico::Play };
    neo::round_accent(ic(kind, size * 0.42, col(2)), Some(Msg::Toggle), size)
}

fn back_button(to: View) -> Element<'static, Msg> {
    button(row![ic(Ico::Back, 14.0, col(6)), tx("Back", 13.0, col(6))].spacing(6).align_y(Alignment::Center))
        .on_press(Msg::Go(to))
        .padding(Padding::new(7.0).left(8).right(14))
        .style(|_, s| btn_clear(s))
        .into()
}

// -------------------------------------------------------- queue panel ---

fn queue_panel<'a>(app: &'a App) -> E<'a> {
    let mut c = iced::widget::column![row![
        tx("Queue", 18.0, col(5)).font(bold()),
        iced::widget::horizontal_space(),
        ibtn(Ico::Close, 14.0, col(6), Msg::ToggleQueue),
    ]
    .align_y(Alignment::Center)
    .padding(Padding::new(6.0).left(12))]
    .spacing(4);
    for (i, id) in app.queue.iter().enumerate() {
        if let Some(t) = app.track_by_id(id) {
            let on = i as i32 == app.qi;
            c = c.push(
                container(
                    row![
                        container(if on { ic(Ico::Play, 11.0, neo::accent()) } else { tx(" ", 11.0, col(8)).into() })
                            .width(Length::Fixed(16.0)),
                        iced::widget::column![
                            tx(t.title.clone(), 13.0, if on { neo::accent() } else { col(5) }),
                            tx(t.artist.clone(), 11.0, col(6)),
                        ]
                        .width(Length::Fill),
                        ibtn(Ico::Close, 12.0, col(6), Msg::QueueRemove(i)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::new(5.0).left(10).right(4))
                .width(Length::Fill)
                .style(move |_| if on { neo::inset_style(12.0) } else { container::Style::default() }),
            );
        }
    }
    container(neo::raised_sized(
        container(scroll(c)).padding(10).height(Length::Fill),
        neo::R_PANEL,
        1.0,
        Length::Fixed(320.0),
        Length::Fill,
    ))
    .padding(Padding { top: 10.0, right: 0.0, bottom: 18.0, left: 22.0 })
    .height(Length::Fill)
    .into()
}

// ------------------------------------------------------- full player ---

fn full_player<'a>(app: &'a App) -> E<'a> {
    let Some(t) = current_track(app) else { return iced::widget::vertical_space().into() };
    let art = t.art_key.as_ref().and_then(|k| app.arts.get(k)).cloned();
    let active = active_lyric(app);
    let lo = active.saturating_sub(6);
    let hi = (active + 7).min(app.lyrics.len());
    let mut lyrics = iced::widget::column![].spacing(8).align_x(Alignment::Center);
    if app.lyrics.is_empty() {
        lyrics = lyrics.push(tx("No lyrics for this track. Put a .lrc file with the same name next to it and rescan.", 12.0, col(6)));
    } else {
        for i in lo..hi {
            let line = &app.lyrics[i].1;
            lyrics = lyrics.push(
                tx(
                    if line.is_empty() { "…".to_string() } else { line.clone() },
                    if i == active { 17.0 } else { 13.0 },
                    if i == active { neo::accent() } else { col(6) },
                )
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
    let controls = row![
        neo::round_btn(ic(Ico::Prev, 22.0, col(5)), Some(Msg::Prev), 54.0, 0.7),
        play_pause_button(app, 74.0),
        neo::round_btn(ic(Ico::Next, 22.0, col(5)), Some(Msg::Next(false)), 54.0, 0.7),
    ]
    .spacing(24)
    .align_y(Alignment::Center);
    container(iced::widget::stack![
        bg_viz,
        container(
            iced::widget::column![
                row![
                    iced::widget::horizontal_space(),
                    neo::round_btn(ic(Ico::Down, 18.0, col(5)), Some(Msg::ToggleFull), 42.0, 0.55),
                ]
                .padding(Padding::new(20.0)),
                iced::widget::column![
                    neo::raised(art_block(art, 240.0, false), 34.0, 1.0),
                    tx(t.title.clone(), 26.0, col(5)).font(bold()),
                    tx(format!("{} · {}", t.artist, t.album), 13.0, col(6)),
                    row![
                        tx(fmt_time(app.time), 11.0, col(6)),
                        slider(0.0..=app.dur.max(0.1), app.time.min(app.dur.max(0.1)), |v| Msg::SeekTo(v))
                            .width(Length::Fill)
                            .style(|_, s| neo::slider_style(s)),
                        tx(fmt_time(app.dur), 11.0, col(6)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .width(Length::Fixed(460.0)),
                    controls,
                    lyrics,
                ]
                .spacing(14)
                .align_x(Alignment::Center),
            ]
            .spacing(4),
        )
        .width(Length::Fill)
        .height(Length::Fill),
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(|_| neo::veil())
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
    let mut c = iced::widget::column![tx("Add to playlist", 18.0, col(5)).font(bold())].spacing(8);
    for p in &app.playlists {
        let tid = app.playlist_picker.clone();
        c = c.push(
            button(tx(p.name.clone(), 14.0, col(5)))
                .on_press_maybe(tid.map(|tid| Msg::PlaylistAdd(p.id.clone(), tid)))
                .padding(Padding::new(9.0).left(14))
                .width(Length::Fill)
                .style(|_, s| btn_clear(s)),
        );
    }
    c = c.push(
        row![
            text_input("New playlist name…", &app.new_playlist_name)
                .on_input(Msg::NewPlaylistName)
                .on_submit(Msg::PlaylistCreate)
                .width(Length::Fill)
                .size(13)
                .padding(Padding::new(9.0).left(16).right(16))
                .style(|_, s| neo::input_style(s)),
            button(tx("Create", 13.0, col(2)))
                .on_press(Msg::PlaylistCreate)
                .padding(Padding::new(9.0).left(16).right(16))
                .style(|_, s| neo::accent_btn(s, neo::R_CTRL)),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    );
    c = c.push(button(tx("Close", 12.0, col(6))).on_press(Msg::PlaylistModal(None)).padding(6).style(|_, s| btn_clear(s)));
    container(neo::raised(container(c.padding(24).max_width(380)), neo::R_PANEL, 1.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| neo::veil())
        .into()
}

// --------------------------------------------------------- video view ---
// Video chrome stays dark and translucent (readable on any frame, any theme).

fn hud_fg() -> iced::Color {
    iced::Color::from_rgb(0.93, 0.94, 0.98)
}

fn hud_panel() -> container::Style {
    container::Style {
        background: Some(iced::Background::Color(iced::Color { r: 0.05, g: 0.05, b: 0.08, a: 0.62 })),
        border: iced::Border { radius: 20.0.into(), ..Default::default() },
        ..Default::default()
    }
}

fn hud_btn_style(s: button::Status) -> button::Style {
    let a = match s {
        button::Status::Hovered => 0.14,
        button::Status::Pressed => 0.24,
        _ => 0.0,
    };
    button::Style {
        background: (a > 0.0).then(|| iced::Background::Color(iced::Color { a, ..iced::Color::WHITE })),
        text_color: hud_fg(),
        border: iced::Border { radius: 12.0.into(), ..Default::default() },
        ..Default::default()
    }
}

fn hud_icon<'a>(kind: Ico, msg: Msg) -> E<'a> {
    button(ic(kind, 18.0, hud_fg())).on_press(msg).padding(8).style(|_, s| hud_btn_style(s)).into()
}

fn hud_text<'a>(label: &str, selected: bool, msg: Msg) -> E<'a> {
    button(tx(label.to_string(), 12.0, if selected { neo::accent() } else { hud_fg() }))
        .on_press(msg)
        .padding(Padding::new(7.0).left(11).right(11))
        .style(|_, s| hud_btn_style(s))
        .into()
}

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
                container(tx(msg, 14.0, hud_fg())).center_x(Length::Fill).center_y(Length::Fill).style(|_| black_style()),
            );
        }
    }
    // top bar
    let title = app.video.as_ref().map(|v| v.title.clone()).unwrap_or_default();
    layers = layers.push(
        container(
            container(
                row![
                    hud_icon(Ico::Close, Msg::VideoClose),
                    tx(title, 14.0, hud_fg()),
                    iced::widget::horizontal_space(),
                    hud_icon(Ico::Full, Msg::VideoFullscreen),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(Padding::new(4.0).left(8).right(8))
            .width(Length::Fill)
            .style(|_| hud_panel()),
        )
        .width(Length::Fill)
        .padding(14)
        .align_y(Alignment::Start),
    );
    // bottom hud
    let audio_sel = st.tracks.iter().any(|t| t.kind == "audio" && t.selected);
    let sub_sel = st.tracks.iter().any(|t| t.kind == "sub" && t.selected);
    let controls = row![
        neo::round_accent(
            ic(if st.paused { Ico::Play } else { Ico::Pause }, 19.0, col(2)),
            Some(Msg::VideoToggle),
            46.0
        ),
        hud_text("−10s", false, Msg::VideoSeekBy(-10.0)),
        hud_text("+10s", false, Msg::VideoSeekBy(10.0)),
        tx(format!("{:.1}x", st.speed), 12.0, hud_fg()),
        iced::widget::horizontal_space(),
        hud_text("CC", sub_sel, Msg::VideoPanel(2)),
        hud_text("Spd", false, Msg::VideoPanel(3)),
        hud_text("Audio", audio_sel, Msg::VideoPanel(4)),
        hud_text("Mark", false, Msg::VideoMarker),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    layers = layers.push(
        container(
            container(
                iced::widget::column![
                    row![
                        tx(fmt_time(st.time), 11.0, hud_fg()),
                        slider(0.0..=st.duration.max(0.1), st.time.min(st.duration.max(0.1)), |v| Msg::VideoSeek(v))
                            .width(Length::Fill)
                            .style(|_, s| neo::slider_style(s)),
                        tx(fmt_time(st.duration), 11.0, hud_fg()),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                    controls,
                    video_panel(app, st.clone()),
                ]
                .spacing(8),
            )
            .padding(Padding::new(12.0).left(18).right(18))
            .width(Length::Fill)
            .style(|_| hud_panel()),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(14)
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
    neo::raised(container(c.padding(12).spacing(4)).max_width(280), neo::R_CARD, 0.5)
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
        // huge frame: see the iced_tiny_skia clip workaround note in neo.rs (Icon::draw)
        let mut f = canvas::Frame::new(_renderer, iced::Size::new(16384.0, 16384.0));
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

fn art_block(handle: Option<iced::widget::image::Handle>, size: f32, _round: bool) -> Element<'static, Msg> {
    match handle {
        // the cover is pre-cropped and corner-rounded when decoded (see app::decode_image)
        Some(h) => container(image(h).width(Length::Fixed(size)).height(Length::Fixed(size)).content_fit(iced::ContentFit::Cover))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .into(),
        None => neo::inset(
            container(ic(Ico::Note, size * 0.42, col(6))).center_x(Length::Fixed(size)).center_y(Length::Fixed(size)),
            size * 0.14,
            Length::Fixed(size),
            Length::Fixed(size),
        ),
    }
}

fn art_with_play(handle: Option<iced::widget::image::Handle>, size: f32, msg: Option<Msg>) -> Element<'static, Msg> {
    let mut c = iced::widget::column![art_block(handle, size, false)].spacing(8).width(Length::Fixed(size));
    if let Some(m) = msg {
        c = c.push(
            button(ic(Ico::Play, 14.0, col(2)))
                .on_press(m)
                .padding(Padding::new(8.0).left(16).right(16))
                .style(|_, s| neo::accent_btn(s, 12.0)),
        );
    }
    c.into()
}

fn scroll<'a>(c: iced::widget::Column<'a, Msg>) -> E<'a> {
    iced::widget::scrollable(c)
        .direction(iced::widget::scrollable::Direction::Vertical(
            iced::widget::scrollable::Scrollbar::new().width(6).scroller_width(6).margin(4),
        ))
        .style(neo::scroll_style)
        .height(Length::Fill)
        .width(Length::Fill)
        .into()
}

fn grid_of(cards: Vec<E<'_>>, per_row: usize) -> E<'_> {
    let per = per_row.max(1);
    let mut items = cards.into_iter();
    // generous spacing/padding so the soft shadows of neighbours never touch
    let mut col = iced::widget::column![].spacing(26).padding(Padding { top: 22.0, right: 30.0, bottom: 30.0, left: 24.0 });
    loop {
        let mut r = iced::widget::row![].spacing(26);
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
// App-wide bits only; the soft-UI kit (raised/inset/buttons/sliders) is in neo.rs.

fn black_style() -> container::Style {
    container::Style { background: Some(iced::Background::Color(iced::Color::BLACK)), ..Default::default() }
}

/// Flat button used for list actions and text links.
fn btn_clear(s: button::Status) -> button::Style {
    neo::flat_btn(s)
}

/// App-level window appearance (background + text).
pub fn app_style() -> iced::application::Appearance {
    iced::application::Appearance { background_color: col(0), text_color: col(5) }
}
