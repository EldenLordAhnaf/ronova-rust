// All UI. Mirrors the screens of the original React app: sidebar, albums/artists/
// songs/playlists views, queue drawer, dock, full player with lyrics, video cinema,
// plugins and settings.

use std::sync::{Arc, Mutex};

use iced::widget::{button, canvas, container, image, row, slider, text, text_input, vertical_slider};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Msg, Patch, Tab, View, VizData};
use crate::convert::{Preset, Status};
use crate::library::AlbumGroup;
use crate::models::*;
use crate::neo::{self, Ico};
use crate::video::VStats;

pub type E<'a> = Element<'a, Msg>;

const VIZ_BINS: usize = 64;

// ---------------------------------------------------------------- root ---

pub fn view(app: &App) -> E<'_> {
    if app.hidden {
        return iced::widget::horizontal_space().into();
    }
    let p = app.palette();
    if app.video_fullscreen && app.video.is_some() {
        return video_view(app);
    }
    let body = if app.tab == Tab::Convert || app.view == View::Settings {
        content(app)
    } else {
        row![sidebar(app), container(content(app)).width(Length::Fill)]
            .height(Length::Fill)
            .into()
    };
    let mut main = iced::widget::column![top_bar(app), container(body).height(Length::Fill)]
        .width(Length::Fill)
        .height(Length::Fill);
    if (app.video.is_none() || app.tab == Tab::Music) && current_track(app).is_some() {
        main = main.push(dock(app));
    }
    let mut s = iced::widget::stack![main.push(bottom_tabs(app))];
    if app.queue_open {
        s = s.push(queue_panel(app));
    }
    if app.playlist_picker.is_some() {
        s = s.push(playlist_modal(app));
    }
    if let Some((m, _)) = &app.toast {
        s = s.push(
            container(neo::raised(p,
                container(tx(m.clone(), 13.0, p.text)).padding(Padding::new(10.0).left(20).right(20)).max_width(560),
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
fn ibtn<'a>(p: &'static Palette, kind: Ico, size: f32, color: iced::Color, msg: Msg) -> E<'a> {
    button(ic(kind, size, color)).on_press(msg).padding(7).style(move |_, s| neo::flat_btn(p, s)).into()
}

fn section<'a>(p: &'static Palette, title: &str, body: iced::widget::Column<'a, Msg>) -> E<'a> {
    container(
        iced::widget::column![tx(title.to_string(), 16.0, p.text).font(bold()), body.spacing(10)]
            .spacing(16),
    )
    .padding(20)
    .width(Length::Fill)
    .style(move |_| neo::panel(p.surface, neo::R_PANEL))
    .into()
}

// -------------------------------------------------------------- top bar ---

fn top_bar(app: &App) -> E<'_> {
    let p = app.palette();
    let mut bar = row![
        row![ic(Ico::Note, 22.0, p.primary), tx("Ronova", 21.0, p.text).font(bold())]
            .spacing(10)
            .align_y(Alignment::Center),
        iced::widget::horizontal_space(),
    ].spacing(12).align_y(Alignment::Center);
    if matches!(app.view, View::Albums | View::Artists | View::Songs | View::MusicFavourites
        | View::Videos | View::VideoFolders | View::VideoFolder(_) | View::VideoFavourites)
    {
        bar = bar.push(
            text_input("Search library…", &app.query)
                .on_input(Msg::Search)
                .width(Length::Fixed(240.0))
                .size(13)
                .padding([9, 12])
                .style(move |_, status| neo::input_style(p, status)),
        );
    }
    bar.push(
        button(tx("Settings", 13.0, p.text_muted))
            .on_press(Msg::Go(View::Settings))
            .padding([9, 12])
            .style(move |_, status| neo::nav_btn(p, status, app.view == View::Settings)),
    )
    .padding(Padding { top: 14.0, right: 24.0, bottom: 12.0, left: 22.0 })
    .width(Length::Fill)
    .into()
}

fn bottom_tabs(app: &App) -> E<'_> {
    let p = app.palette();
    let mut tabs = row![].spacing(8).width(Length::Fill);
    for (tab, label, icon) in [
        (Tab::Music, "Music", Ico::Note),
        (Tab::Videos, "Videos", Ico::Play),
        (Tab::Convert, "Convert", Ico::Repeat),
    ] {
        let active = app.tab == tab;
        let color = if active { p.primary } else { p.text_muted };
        let label = row![ic(icon, 17.0, color), tx(label, 14.0, color).font(bold())]
            .spacing(8)
            .align_y(Alignment::Center);
        tabs = tabs.push(
            button(container(label).center_x(Length::Fill))
                .width(Length::FillPortion(1))
                .on_press(Msg::SwitchTab(tab))
                .padding([11, 14])
                .style(move |_, status| neo::nav_btn(p, status, active)),
        );
    }
    container(tabs)
        .padding([8, 20])
        .style(move |_| neo::panel(p.mantle, 0.0))
        .width(Length::Fill)
        .into()
}

fn sidebar(app: &App) -> E<'_> {
    const MUSIC: &[(View, &str, Ico)] = &[
        (View::MusicPlaying, "Now Playing", Ico::Play),
        (View::Songs, "Library", Ico::Note),
        (View::Artists, "Artists", Ico::PlaylistAdd),
        (View::Albums, "Albums", Ico::Queue),
        (View::MusicEq, "Equalizer", Ico::Volume),
        (View::Playlists, "Playlist", Ico::Plus),
        (View::MusicFavourites, "Favourites", Ico::Heart),
    ];
    const VIDEOS: &[(View, &str, Ico)] = &[
        (View::VideoPlaying, "Now Playing", Ico::Play),
        (View::Videos, "Library", Ico::Queue),
        (View::VideoFolders, "Folder", Ico::Folder),
        (View::VideoEq, "Equalizer", Ico::Volume),
        (View::VideoFavourites, "Favourites", Ico::Heart),
    ];
    let p = app.palette();
    let items = if app.tab == Tab::Music { MUSIC } else { VIDEOS };
    let mut links = iced::widget::column![].spacing(4);
    for (view, label, icon) in items {
        let active = &app.view == view || matches!((&app.view, view),
            (View::Album(_), View::Albums) | (View::Artist(_), View::Artists)
            | (View::Playlist(_), View::Playlists) | (View::VideoFolder(_), View::VideoFolders));
        let tint = if active { p.primary } else { p.text_muted };
        links = links.push(
            button(row![ic(*icon, 16.0, tint), tx(*label, 14.0, tint)].spacing(10).align_y(Alignment::Center))
                .on_press(Msg::Go(view.clone()))
                .padding([10, 11])
                .width(Length::Fill)
                .style(move |_, status| neo::nav_btn(p, status, active)),
        );
    }
    container(
        container(links)
            .width(Length::Fixed(172.0))
            .height(Length::Fill)
            .padding(8)
            .style(move |_| neo::panel(p.mantle, 14.0)),
    )
    .padding(Padding { top: 4.0, right: 6.0, bottom: 12.0, left: 14.0 })
    .height(Length::Fill)
    .into()
}

fn content(app: &App) -> E<'_> {
    match &app.view {
        View::MusicPlaying => full_player(app),
        View::MusicEq => equalizer_view(app, false),
        View::MusicFavourites => songs_view(app, true),
        View::Albums => albums_view(app),
        View::Album(key) => album_detail(app, key),
        View::Artists => artists_view(app),
        View::Artist(name) => artist_detail(app, name),
        View::Songs => songs_view(app, false),
        View::Playlists => playlists_view(app),
        View::Playlist(id) => playlist_detail(app, id),
        View::Videos => videos_view(app, None, false),
        View::VideoPlaying if app.video.is_some() => video_view(app),
        View::VideoPlaying => empty_page(app, "Nothing playing", "Choose a video from your library.", "Video library", Msg::Go(View::Videos)),
        View::VideoFolders => video_folders(app),
        View::VideoFolder(path) => videos_view(app, Some(path), false),
        View::VideoEq => equalizer_view(app, true),
        View::VideoFavourites => videos_view(app, None, true),
        View::Convert => convert_view(app),
        View::Settings => settings_view(app),
    }
}

fn empty_page<'a>(app: &App, title: &str, detail: &str, label: &str, action: Msg) -> E<'a> {
    let p = app.palette();
    let body = iced::widget::column![
        tx(title.to_owned(), 25.0, p.text).font(bold()),
        tx(detail.to_owned(), 14.0, p.text_muted),
        button(tx(label.to_owned(), 14.0, p.on_primary))
            .on_press(action)
            .padding([9, 15])
            .style(move |_, status| neo::accent_btn(p, status, 12.0)),
    ].spacing(12);
    container(container(body).padding(24).style(move |_| neo::panel(p.surface, 16.0)))
        .padding(page_padding())
        .width(Length::Fill)
        .into()
}

fn matches_query(app: &App, s: &str) -> bool {
    let q = app.query.trim().to_lowercase();
    q.is_empty() || s.to_lowercase().contains(&q)
}

fn welcome(app: &App) -> E<'_> {
    #[cfg(windows)]
    let (label, action) = ("Add a folder", Msg::PickFolders);
    #[cfg(not(windows))]
    let (label, action) = ("Library settings", Msg::Go(View::Settings));
    empty_page(app, "Build your music library", "Add a folder or drop music files here.", label, action)
}

// albums view ---------------------------------------------------------

fn albums_view(app: &App) -> E<'_> {
    let p = app.palette();
    if app.tracks.is_empty() {
        return welcome(app);
    }
    let albums: Vec<_> = app.library_index.albums.iter()
        .filter(|album| matches_query(app, &album.name) || matches_query(app, &album.artist))
        .collect();
    if albums.is_empty() {
        return container(tx("No albums match.", 13.0, p.text_muted)).padding(24).into();
    }
    let (range, controls) = library_page(app, "Albums", albums.len());
    let cards = albums[range].iter().map(|album| album_card(app, album));
    iced::widget::column![controls, grid_of(p, cards)].into()
}

fn album_card(app: &App, a: &AlbumGroup) -> Element<'static, Msg> {
    let p = app.palette();
    let art = app.cover(a.art_key.as_deref());
    button(
        iced::widget::column![
            art_block(p, art, 146.0, false),
            tx(a.name.clone(), 15.0, p.text).font(bold()),
            tx(a.artist.clone(), 12.0, p.text_muted),
        ]
        .spacing(7)
        .width(Length::Fixed(146.0)),
    )
    .padding(10)
    .on_press(Msg::Go(View::Album(a.key.clone())))
    .style(move |_, status| neo::nav_btn(p, status, false))
    .into()
}

fn album_detail<'a>(app: &'a App, key: &str) -> E<'a> {
    let p = app.palette();
    let Some(a) = app.library_index.albums.iter().find(|x| x.key == key) else {
        return container(tx("Album not found.", 13.0, p.text_muted)).padding(24).into();
    };
    let ids: Vec<String> = a.tracks.iter().map(|&index| app.tracks[index].id.clone()).collect();
    let play_btn = button(row![ic(Ico::Play, 16.0, p.on_primary), tx("Play", 14.0, p.on_primary)].spacing(8).align_y(Alignment::Center))
        .on_press_maybe((!ids.is_empty()).then(|| Msg::PlayList(ids.clone(), 0, None)))
        .padding(Padding::new(10.0).left(20).right(22))
        .style(move |_, s| neo::accent_btn(p, s, neo::R_CTRL));
    let shuffle_msg = (!ids.is_empty()).then(|| {
        let mut shuffled = ids.clone();
        for i in (1..shuffled.len()).rev() {
            let j = rnd_usize(i + 1);
            shuffled.swap(i, j);
        }
        Msg::PlayList(shuffled, 0, None)
    });
    let shuffle_btn = neo::pill(p,
        row![ic(Ico::Shuffle, 16.0, p.text), tx("Shuffle", 14.0, p.text)].spacing(8).align_y(Alignment::Center),
        shuffle_msg,
        Padding::new(10.0).left(18).right(20),
    );
    let mut c = iced::widget::column![
        back_button(p, View::Albums),
        row![
            neo::raised(p, art_block(p, app.cover(a.art_key.as_deref()), 140.0, false), 20.0, 0.9),
            iced::widget::column![
                tx(a.name.clone(), 28.0, p.text).font(bold()),
                tx(format!("{}  ·  {} songs", a.artist, a.tracks.len()), 13.0, p.text_muted),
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
    for (i, &index) in a.tracks.iter().enumerate() {
        c = c.push(track_row(app, &app.tracks[index], i, false, None));
    }
    scroll(p, c)
}

// artists ---------------------------------------------------------------

fn artists_view(app: &App) -> E<'_> {
    let p = app.palette();
    if app.tracks.is_empty() {
        return welcome(app);
    }
    let artists: Vec<_> = app.library_index.artists.iter()
        .filter(|artist| matches_query(app, &artist.name))
        .collect();
    if artists.is_empty() {
        return container(tx("No artists match.", 13.0, p.text_muted)).padding(24).into();
    }
    let (range, controls) = library_page(app, "Artists", artists.len());
    let cards = artists[range].iter().map(|artist| {
        button(
            iced::widget::column![
                art_block(p, app.cover(artist.art_key.as_deref()), 146.0, true),
                tx(artist.name.clone(), 15.0, p.text).font(bold()),
                tx(format!("{} songs", artist.count), 12.0, p.text_muted),
            ]
            .spacing(7)
            .width(Length::Fixed(146.0)),
        )
        .padding(10)
        .on_press(Msg::Go(View::Artist(artist.name.clone())))
        .style(move |_, status| neo::nav_btn(p, status, false))
        .into()
    });
    iced::widget::column![controls, grid_of(p, cards)].into()
}

fn artist_detail<'a>(app: &'a App, name: &str) -> E<'a> {
    let p = app.palette();
    let Some(a) = app.library_index.artists.iter().find(|x| x.name == name) else {
        return container(tx("Artist not found.", 13.0, p.text_muted)).padding(24).into();
    };
    let mut c = iced::widget::column![
        back_button(p, View::Artists),
        row![
            neo::raised(p, art_block(p, app.cover(a.art_key.as_deref()), 120.0, true), 17.0, 0.9),
            iced::widget::column![
                tx(a.name.clone(), 28.0, p.text).font(bold()),
                tx(format!("{} albums · {} songs", a.albums.len(), a.count), 13.0, p.text_muted),
            ]
            .spacing(8),
        ]
        .spacing(26)
        .align_y(Alignment::Center)
        .padding(Padding::new(0.0).bottom(14).top(6)),
    ]
    .spacing(14)
    .padding(page_padding());
    let (range, controls) = library_page(app, "Albums", a.albums.len());
    c = c.push(controls);
    for &index in &a.albums[range] {
        let al = &app.library_index.albums[index];
        let ids: Vec<String> = al.tracks.iter().map(|&index| app.tracks[index].id.clone()).collect();
        c = c.push(neo::raised_sized(p,
            container(
                row![
                    art_block(p, app.cover(al.art_key.as_deref()), 56.0, false),
                    iced::widget::column![
                        tx(al.name.clone(), 14.0, p.text).font(bold()),
                        tx(
                            format!("{} · {} songs", al.year.map(|y| y.to_string()).unwrap_or_default(), al.tracks.len()),
                            12.0,
                            p.text_muted
                        ),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    neo::pill(p,
                        row![ic(Ico::Play, 14.0, p.text), tx("Play", 13.0, p.text)].spacing(6).align_y(Alignment::Center),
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
    page_scroll(p, c)
}

// songs ----------------------------------------------------------------

fn songs_view(app: &App, favourites: bool) -> E<'_> {
    let p = app.palette();
    if app.tracks.is_empty() && !favourites {
        return welcome(app);
    }
    let query = app.query.trim().to_lowercase();
    let songs: Vec<_> = app.library_index.songs.iter().map(|&index| &app.tracks[index])
        .filter(|track| app.matches_music(track, favourites, &query))
        .collect();
    let title = if favourites { "Favourites" } else { "Music library" };
    let (range, controls) = library_page(app, title, songs.len());
    let offset = range.start;
    let compact = app.settings.compact_music;
    let mode = row![
        tx(format!("{} {}", songs.len(), if songs.len() == 1 { "track" } else { "tracks" }), 13.0, p.text_muted),
        iced::widget::horizontal_space(),
        button(tx("List", 13.0, p.text)).on_press(Msg::CompactMusic(false)).padding([6, 10])
            .style(move |_, status| neo::nav_btn(p, status, !compact)),
        button(tx("Compact", 13.0, p.text)).on_press(Msg::CompactMusic(true)).padding([6, 10])
            .style(move |_, status| neo::nav_btn(p, status, compact)),
    ].spacing(6).align_y(Alignment::Center);
    let mut rows = iced::widget::column![
        mode,
        row![
            tx("Title", 12.0, p.text_muted).width(Length::FillPortion(4)),
            tx("Album", 12.0, p.text_muted).width(Length::FillPortion(3)),
        ].padding([6, 12]),
    ].spacing(6).padding(page_padding());
    for (i, track) in songs[range].iter().enumerate() {
        rows = rows.push(track_row(app, track, offset + i, true, None));
    }
    if songs.is_empty() {
        let text = if favourites && app.query.is_empty() {
            "Use the heart beside a track to add it to Favourites."
        } else {
            "No tracks match your search."
        };
        rows = rows.push(tx(text, 13.0, p.text_muted));
    }
    iced::widget::column![controls, page_scroll(p, rows)].into()
}

/// Lists stay flat (cheap to draw, easy to scan); only the playing row is pressed in.
fn track_row<'a>(app: &'a App, t: &Track, i: usize, show_album: bool, pl_id: Option<String>) -> E<'a> {
    let p = app.palette();
    let compact = app.settings.compact_music && matches!(app.view, View::Songs | View::MusicFavourites);
    let play = if matches!(app.view, View::Songs | View::MusicFavourites) {
        Msg::PlayLibraryTrack(t.id.clone())
    } else {
        Msg::PlayList(vec![t.id.clone()], 0, None)
    };
    let is_current = current_track(app).map(|c| c.id == t.id).unwrap_or(false);
    let num: E<'a> = if is_current && app.playing {
        ic(Ico::Play, 14.0, neo::accent(p))
    } else {
        tx(format!("{}", i + 1), 12.0, if is_current { neo::accent(p) } else { p.text_muted }).into()
    };
    let title_col = if is_current { neo::accent(p) } else { p.text };
    let meta: E<'_> = if compact {
        tx(format!("{} · {}", t.title, t.artist), 13.0, title_col).into()
    } else {
        iced::widget::column![tx(t.title.clone(), 14.0, title_col), tx(t.artist.clone(), 12.0, p.text_muted)]
            .spacing(1).into()
    };
    let cover = if compact {
        iced::widget::Space::new(0, 0).into()
    } else {
        art_block(p, app.cover(t.art_key.as_deref()), 33.0, false)
    };
    let mut r = row![
        button(container(num).center_x(Length::Fixed(26.0)))
            .on_press(play.clone())
            .padding(4)
            .style(move |_, s| btn_clear(p, s)),
        cover,
        button(meta)
            .on_press(play)
            .padding([3, 6])
            .width(Length::FillPortion(4))
            .style(move |_, status| neo::flat_btn(p, status)),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if show_album {
        r = r.push(tx(t.album.clone(), 12.0, p.text_muted).width(Length::FillPortion(3)));
    }
    r = r.push(tx(format!("{} kbps", t.bitrate.unwrap_or(0)), 11.0, p.text_muted).width(Length::Fixed(66.0)));
    r = r.push(tx(fmt_time(t.duration), 12.0, p.text_muted).width(Length::Fixed(48.0)));
    let mut acts = row![favourite_button(app, Tab::Music, &t.id)].spacing(0);
    acts = acts.push(ibtn(p, Ico::Plus, 15.0, p.text_muted, Msg::Enqueue(t.id.clone())));
    acts = acts.push(ibtn(p, Ico::PlaylistAdd, 15.0, p.text_muted, Msg::PlaylistModal(Some(t.id.clone()))));
    acts = acts.push(ibtn(p, Ico::Folder, 15.0, p.text_muted, Msg::Reveal(t.path.clone())));
    if let Some(pl) = pl_id {
        acts = acts.push(ibtn(p, Ico::Close, 14.0, p.danger, Msg::PlaylistRemoveTrack(pl, t.id.clone())));
    }
    r = r.push(acts);
    container(r)
        .padding(Padding::new(if compact { 2.0 } else { 6.0 }).left(10).right(8))
        .width(Length::Fill)
        .style(move |_| if is_current { neo::panel(p.surface, 10.0) } else { container::Style::default() })
        .into()
}

// playlists ------------------------------------------------------------

fn playlists_view(app: &App) -> E<'_> {
    let p = app.palette();
    let mut cards = vec![];
    let (range, controls) = library_page(app, "Playlists", app.playlists.len());
    for playlist in &app.playlists[range] {
        let live = app.live_ids(playlist.track_ids.iter());
        let first_art = live
            .first()
            .and_then(|id| app.track_by_id(id))
            .and_then(|t| app.cover(t.art_key.as_deref()));
        let play_msg = if live.is_empty() { None } else { Some(Msg::PlayList(live.clone(), 0, Some(playlist.id.clone()))) };
        cards.push(neo::raised(p,
            button(
                iced::widget::column![
                    art_with_play(p, first_art, 140.0, play_msg),
                    tx(playlist.name.clone(), 14.0, p.text).font(bold()),
                    tx(format!("{} songs", live.len()), 12.0, p.text_muted),
                ]
                .spacing(5)
                .width(Length::Fixed(140.0)),
            )
            .padding(10)
            .on_press(Msg::Go(View::Playlist(playlist.id.clone())))
            .style(move |_, s| neo::ghost(p, s, neo::R_CARD)),
            neo::R_CARD,
            0.8,
        ));
    }
    let mut c = iced::widget::column![
        controls,
        button(row![ic(Ico::Plus, 15.0, p.on_primary), tx("New playlist", 13.0, p.on_primary)].spacing(8).align_y(Alignment::Center))
            .on_press(Msg::PlaylistModal(None))
            .padding(Padding::new(9.0).left(18).right(20))
            .style(move |_, s| neo::accent_btn(p, s, neo::R_CTRL)),
    ]
    .spacing(14)
    .padding(Padding { top: 18.0, right: 30.0, bottom: 0.0, left: 24.0 });
    if app.playlists.is_empty() {
        c = c.push(tx("No playlists yet. Use the add-to-playlist button on any song to start one.", 13.0, p.text_muted));
    }
    c.push(grid_of(p, cards)).into()
}

fn playlist_detail<'a>(app: &'a App, id: &str) -> E<'a> {
    let p = app.palette();
    let Some(playlist) = app.playlists.iter().find(|playlist| playlist.id == id) else {
        return container(tx("Playlist not found.", 13.0, p.text_muted)).padding(24).into();
    };
    let live: Vec<_> = playlist.track_ids.iter().filter_map(|tid| app.track_by_id(tid)).collect();
    let ids: Vec<String> = live.iter().map(|t| t.id.clone()).collect();
    let mut c = iced::widget::column![
        back_button(p, View::Playlists),
        iced::widget::column![
            tx(playlist.name.clone(), 28.0, p.text).font(bold()),
            tx(format!("{} songs", live.len()), 13.0, p.text_muted),
            row![
                button(row![ic(Ico::Play, 16.0, p.on_primary), tx("Play", 14.0, p.on_primary)].spacing(8).align_y(Alignment::Center))
                    .on_press_maybe((!ids.is_empty()).then(|| Msg::PlayList(ids.clone(), 0, Some(playlist.id.clone()))))
                    .padding(Padding::new(10.0).left(20).right(22))
                    .style(move |_, s| neo::accent_btn(p, s, neo::R_CTRL)),
                button(tx("Delete playlist", 13.0, p.danger))
                    .on_press(Msg::PlaylistDelete(playlist.id.clone()))
                    .padding(Padding::new(10.0).left(14).right(14))
                    .style(move |_, s| btn_clear(p, s)),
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
        c = c.push(track_row(app, t, i, true, Some(playlist.id.clone())));
    }
    scroll(p, c)
}

// videos ---------------------------------------------------------------

fn favourite_button(app: &App, tab: Tab, id: &str) -> Element<'static, Msg> {
    let p = app.palette();
    let selected = match tab {
        Tab::Music => app.music_favourites.contains(id),
        Tab::Videos => app.video_favourites.contains(id),
        Tab::Convert => false,
    };
    let color = if selected { p.primary } else { p.text_muted };
    let heart = if selected { Ico::HeartFilled } else { Ico::Heart };
    let label = if selected { "Remove from Favourites" } else { "Add to Favourites" };
    iced::widget::tooltip(
        ibtn(p, heart, 16.0, color, Msg::Favourite(tab, id.to_owned())),
        tx(label, 12.0, p.text),
        iced::widget::tooltip::Position::Top,
    )
    .style(move |_| neo::panel(p.surface, 7.0))
    .into()
}

fn videos_view<'a>(app: &'a App, folder: Option<&str>, favourites: bool) -> E<'a> {
    let p = app.palette();
    let videos: Vec<_> = app.videos.iter()
        .filter(|video| !favourites || app.video_favourites.contains(&video.id))
        .filter(|video| folder.is_none_or(|path| std::path::Path::new(&video.path).parent() == Some(path.as_ref())))
        .filter(|video| matches_query(app, &video.title))
        .collect();
    let title = if favourites { "Favourites" } else if folder.is_some() { "Folder" } else { "Video library" };
    let (range, header) = library_page(app, title, videos.len());
    let mut rows = iced::widget::column![].spacing(7).padding(page_padding());
    if let Some(folder) = folder {
        rows = rows.push(back_button(p, View::VideoFolders)).push(tx(folder.to_owned(), 13.0, p.text_muted));
    }
    for video in &videos[range] {
        let resolution = if video.height > 0 { format!(" · {}p", video.height) } else { String::new() };
        let duration = if video.duration > 0.0 { format!(" · {}", fmt_time(video.duration)) } else { String::new() };
        rows = rows.push(
            container(row![
                ic(Ico::Play, 18.0, p.primary),
                iced::widget::column![
                    tx(video.title.clone(), 15.0, p.text).font(bold()),
                    tx(format!("{}{}{}", video.ext.to_uppercase(), resolution, duration), 12.0, p.text_muted),
                ].spacing(3).width(Length::Fill),
                favourite_button(app, Tab::Videos, &video.id),
                ibtn(p, Ico::Folder, 16.0, p.text_muted, Msg::Reveal(video.path.clone())),
                button(tx("Play", 13.0, p.on_primary))
                    .padding([7, 12])
                    .on_press(Msg::OpenVideo((*video).clone()))
                    .style(move |_, status| neo::accent_btn(p, status, 10.0)),
            ].spacing(12).align_y(Alignment::Center))
            .padding([10, 12]).width(Length::Fill)
            .style(move |_| neo::panel(p.surface, 11.0)),
        );
    }
    if videos.is_empty() {
        let text = if favourites && app.query.is_empty() {
            "Use the heart beside a video to add it to Favourites."
        } else if app.videos.is_empty() {
            "Add a folder in Settings or drop a video into Ronova."
        } else {
            "No videos match your search."
        };
        rows = rows.push(tx(text, 14.0, p.text_muted));
    }
    iced::widget::column![header, page_scroll(p, rows)].into()
}

fn video_folders(app: &App) -> E<'_> {
    let p = app.palette();
    let mut folders = std::collections::BTreeMap::<&std::path::Path, usize>::new();
    for video in &app.videos {
        if let Some(folder) = std::path::Path::new(&video.path).parent() {
            if matches_query(app, &folder.to_string_lossy()) {
                *folders.entry(folder).or_default() += 1;
            }
        }
    }
    let (range, header) = library_page(app, "Folders", folders.len());
    let count = range.end - range.start;
    let mut rows = iced::widget::column![].spacing(6).padding(page_padding());
    for (path, videos) in folders.into_iter().skip(range.start).take(count) {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let path = path.to_string_lossy().into_owned();
        rows = rows.push(
            button(row![
                ic(Ico::Folder, 20.0, p.primary),
                iced::widget::column![tx(name, 15.0, p.text), tx(path.clone(), 12.0, p.text_muted)]
                    .spacing(3).width(Length::Fill),
                tx(format!("{videos} {}", if videos == 1 { "video" } else { "videos" }), 13.0, p.text_muted),
            ].spacing(13).align_y(Alignment::Center))
            .on_press(Msg::Go(View::VideoFolder(path)))
            .width(Length::Fill).padding([10, 12])
            .style(move |_, status| neo::nav_btn(p, status, false)),
        );
    }
    if count == 0 {
        rows = rows.push(tx("No folders with matching videos.", 14.0, p.text_muted));
    }
    iced::widget::column![header, page_scroll(p, rows)].into()
}

fn equalizer_view(app: &App, video: bool) -> E<'_> {
    let p = app.palette();
    let (eq, preamp) = if video {
        (app.settings.video_eq, app.settings.video_preamp)
    } else {
        (app.settings.eq, app.settings.preamp)
    };
    let title = if video { "Video equalizer" } else { "Music equalizer" };
    let mut bands = row![].spacing(6).width(Length::Fill);
    for (index, (frequency, gain)) in EQ_FREQS.iter().zip(eq).enumerate() {
        bands = bands.push(
            iced::widget::column![
                tx(format!("{gain:+.0}"), 11.0, p.text_muted),
                vertical_slider(-12.0..=12.0, gain, move |value| {
                    if video { Msg::VideoEqBand(index, value) } else { Msg::SetEqBand(index, value) }
                }).height(Length::Fixed(145.0)).style(move |_, status| neo::slider_style(p, status)),
                tx(label_freq(*frequency), 11.0, p.text_muted),
            ].spacing(9).align_x(Alignment::Center).width(Length::Fill),
        );
    }
    let levels = iced::widget::column![
        bands,
        row![
            tx("Preamp", 13.0, p.text_muted),
            slider(-12.0..=12.0, preamp, move |value| {
                if video { Msg::VideoPreamp(value) } else { Msg::SetPreamp(value) }
            }).width(Length::Fill).style(move |_, status| neo::slider_style(p, status)),
            tx(format!("{preamp:+.0} dB"), 12.0, p.text_muted),
        ].spacing(10).align_y(Alignment::Center),
    ].spacing(14);
    let mut presets = iced::widget::column![].spacing(3);
    for preset in &BUILTIN_DSP {
        let active = preset.eq == eq && preset.preamp == preamp;
        let action = if video {
            Msg::VideoEqPreset(preset.eq, preset.preamp)
        } else {
            Msg::Patch(Patch::Dsp(preset.id.into()))
        };
        presets = presets.push(setting_row(p, preset.name, active, action));
    }
    scroll(p, iced::widget::column![
        tx(title, 28.0, p.text).font(bold()),
        section(p, "10-band equalizer", levels),
        section(p, "Presets", presets),
    ].spacing(14).padding(page_padding()))
}

fn convert_view(app: &App) -> E<'_> {
    let p = app.palette();
    let converter = &app.converter;
    let busy = converter.batch.is_some();
    let mut files = iced::widget::column![].spacing(8);
    if !busy {
        let path = row![
            text_input("Local media file path", &converter.input)
                .on_input(Msg::ConvertInput)
                .on_submit(Msg::ConvertAddInput)
                .padding(9)
                .style(move |_, status| neo::input_style(p, status)),
            button("Add path").on_press(Msg::ConvertAddInput).padding([8, 12])
                .style(move |_, status| neo::flat_btn(p, status)),
        ].spacing(8);
        #[cfg(windows)]
        let path = path.push(button("Choose files…").on_press(Msg::ConvertPickFiles).padding([8, 12])
            .style(move |_, status| neo::flat_btn(p, status)));
        files = files.push(path);
    }
    if converter.jobs.is_empty() {
        files = files.push(tx("Drop audio or video files here to add them to the batch.", 14.0, p.text_muted));
    }

    for job in &converter.jobs {
        let filename = job.input.file_name().unwrap_or(job.input.as_os_str()).to_string_lossy();
        let mut row = iced::widget::column![tx(filename.into_owned(), 14.0, p.text).font(bold())].spacing(5);
        row = match &job.status {
            Status::Queued => row.push(tx("Queued", 12.0, p.text_muted)),
            Status::Cancelled => row.push(tx("Cancelled", 12.0, p.text_muted)),
            Status::Working(None) => row.push(tx("Converting…", 12.0, p.primary)),
            Status::Working(Some(progress)) => row.push(
                iced::widget::progress_bar(0.0..=1.0, *progress).height(5)),
            Status::Failed(error) => row.push(tx(error.clone(), 12.0, p.danger)),
            Status::Complete(output) => row.push(
                button(tx(format!("Show {}", output.file_name().unwrap_or(output.as_os_str()).to_string_lossy()),
                          12.0, p.success))
                    .on_press(Msg::Reveal(output.to_string_lossy().into_owned()))
                    .padding([3, 6]).style(move |_, status| neo::flat_btn(p, status))),
        };
        files = files.push(container(row).width(Length::Fill).padding([8, 10])
            .style(move |_| neo::panel(p.mantle, 9.0)));
    }

    let mut output = iced::widget::column![].spacing(8);
    if busy {
        output = output.push(tx(converter.preset.to_string(), 14.0, p.text));
    } else {
        let folder = row![
            text_input("Save next to each source", &converter.output)
                .on_input(Msg::ConvertOutput).padding(9)
                .style(move |_, status| neo::input_style(p, status)),
        ].spacing(8);
        #[cfg(windows)]
        let folder = folder.push(button("Choose folder…").on_press(Msg::ConvertPickFolder).padding([8, 12])
            .style(move |_, status| neo::flat_btn(p, status)));
        output = output.push(iced::widget::pick_list(Preset::ALL, Some(converter.preset), Msg::ConvertPreset).padding(8))
            .push(folder);
    }

    let action = if busy {
        button(if converter.cancelling { "Cancelling…" } else { "Cancel batch" })
            .on_press_maybe((!converter.cancelling).then_some(Msg::ConvertCancel))
    } else {
        button("Convert files").on_press_maybe((!converter.jobs.is_empty()).then_some(Msg::ConvertStart))
    }.padding([9, 14]).style(move |_, status| neo::accent_btn(p, status, 10.0));
    let clear = button("Clear list")
        .on_press_maybe((!busy && !converter.jobs.is_empty()).then_some(Msg::ConvertClear))
        .padding([9, 14]).style(move |_, status| neo::flat_btn(p, status));

    scroll(p, iced::widget::column![
        tx("Convert media", 28.0, p.text).font(bold()),
        section(p, "Files", files),
        section(p, "Output", output),
        row![action, clear].spacing(10),
    ].spacing(16).padding(page_padding()))
}

fn settings_view(app: &App) -> E<'_> {
    let p = app.palette();
    // library folders
    let mut folders = iced::widget::column![].spacing(8);
    for f in &app.folders {
        folders = folders.push(
            row![
                tx(f.clone(), 12.0, p.text_muted).width(Length::Fill),
                button(tx("Rescan", 12.0, p.text)).on_press(Msg::RescanAll).padding(6).style(move |_, s| btn_clear(p, s)),
                button(tx("Remove", 12.0, p.danger)).on_press(Msg::RemoveFolder(f.clone())).padding(6).style(move |_, s| btn_clear(p, s)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    folders = folders.push(
        row![
            button(row![ic(Ico::Plus, 15.0, p.on_primary), tx("Add folder…", 13.0, p.on_primary)].spacing(8).align_y(Alignment::Center))
                .on_press(Msg::PickFolders)
                .padding(Padding::new(9.0).left(18).right(20))
                .style(move |_, s| neo::accent_btn(p, s, neo::R_CTRL)),
            neo::pill(p, tx("Rescan all", 13.0, p.text), Some(Msg::RescanAll), Padding::new(9.0).left(16).right(16)),
            neo::pill(p, tx("Clear library", 13.0, p.danger), Some(Msg::ClearLibrary), Padding::new(9.0).left(16).right(16)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    );

    let mut visualizers = iced::widget::column![].spacing(4);
    for viz in &BUILTIN_VIZ {
        visualizers = visualizers.push(setting_row(
            p, viz.name, app.settings.viz_id == viz.id, Msg::Patch(Patch::Viz(viz.id.into())),
        ));
    }

    let mut themes = iced::widget::column![].spacing(6);
    for t in BUILTIN_THEMES.iter() {
        themes = themes.push(setting_row(p, t.name, app.settings.theme_id == t.id, Msg::Patch(Patch::Theme(t.id.to_string()))));
    }

    let mut playback = iced::widget::column![row![
        tx("Shuffle", 14.0, p.text).width(Length::Fill),
        neo::switch(p, app.settings.shuffle, Msg::Patch(Patch::Shuffle(!app.settings.shuffle))),
    ]
    .align_y(Alignment::Center)]
    .spacing(8);
    for (label, mode) in [("Off", Repeat::Off), ("All", Repeat::All), ("One", Repeat::One)] {
        playback = playback.push(setting_row(p, &format!("Repeat: {label}"), app.settings.repeat == mode, Msg::Patch(Patch::Repeat(mode))));
    }

    let about = iced::widget::column![
        tx(format!("Ronova {} · Rust + iced · local only, no network", app.version), 12.0, p.text_muted),
        neo::pill(p, tx("Open data folder", 12.0, p.text), Some(Msg::OpenDataFolder), Padding::new(8.0).left(14).right(14)),
    ]
    .spacing(12);

    #[cfg(windows)]
    let playback = if app.tray_available() {
        let close_to_tray = app.settings.close_to_tray;
        playback.push(
            row![
                tx("Close to system tray", 14.0, p.text).width(Length::Fill),
                neo::switch(p, close_to_tray, Msg::Patch(Patch::CloseToTray(!close_to_tray))),
            ]
            .align_y(Alignment::Center),
        )
    } else {
        playback
    };

    let c = iced::widget::column![
        tx("Settings", 28.0, p.text).font(bold()),
        section(p, "Library folders", folders),
        section(p, "Theme", themes),
        section(p, "Now Playing visualizer", visualizers),
        section(p, "Playback", playback),
        section(p, "About", about),
    ]
    .spacing(18)
    .padding(page_padding());
    scroll(p, c)
}

fn setting_row<'a>(p: &'static Palette, name: &str, active: bool, msg: Msg) -> E<'a> {
    button(
        row![
            tx(name.to_string(), 14.0, if active { p.primary } else { p.text }).width(Length::Fill),
            tx(if active { "●" } else { "○" }, 16.0, if active { p.primary } else { p.text_muted }),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([9, 12])
    .width(Length::Fill)
    .on_press(msg)
    .style(move |_, status| neo::nav_btn(p, status, active))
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
    let p = app.palette();
    let Some(t) = current_track(app) else { return iced::widget::horizontal_space().into() };
    let art = app.cover(t.art_key.as_deref());
    let repeat_on = app.settings.repeat != Repeat::Off;
    let repeat_icon = if app.settings.repeat == Repeat::One { Ico::RepeatOne } else { Ico::Repeat };
    let next_repeat = match app.settings.repeat {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    };
    let tint = |on: bool| if on { neo::accent(p) } else { p.text_muted };
    let shuffle = app.settings.shuffle;
    let vol = app.settings.volume;

    let controls = row![
        neo::round_toggle(p, ic(Ico::Shuffle, 18.0, tint(shuffle)), shuffle, Msg::Patch(Patch::Shuffle(!shuffle)), 38.0),
        neo::round_toggle(p, ic(Ico::Prev, 18.0, p.text), false, Msg::Prev, 40.0),
        play_pause_button(app, 54.0),
        neo::round_toggle(p, ic(Ico::Next, 18.0, p.text), false, Msg::Next(false), 40.0),
        neo::round_toggle(p, ic(repeat_icon, 18.0, tint(repeat_on)), repeat_on, Msg::Patch(Patch::Repeat(next_repeat)), 38.0),
    ]
    .spacing(14)
    .align_y(Alignment::Center);

    let seek = row![
        tx(fmt_time(app.time), 11.0, p.text_muted),
        slider(0.0..=app.dur.max(0.1), app.time.min(app.dur.max(0.1)), |v| Msg::SeekTo(v))
            .width(Length::Fill)
            .style(move |_, s| neo::slider_style(p, s)),
        tx(fmt_time(app.dur), 11.0, p.text_muted),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let bar = row![
        art_block(p, art, 56.0, false),
        button(
            iced::widget::column![tx(t.title.clone(), 14.0, p.text).font(bold()), tx(t.artist.clone(), 12.0, p.text_muted)]
                .spacing(2)
                .width(Length::Fixed(160.0)),
        )
        .padding(6)
        .on_press(Msg::ToggleFull)
        .style(move |_, status| neo::flat_btn(p, status)),
        iced::widget::column![controls, seek].spacing(8).align_x(Alignment::Center).width(Length::FillPortion(3)),
        row![
            ibtn(p, if vol > 0.0 { Ico::Volume } else { Ico::Mute }, 18.0, p.text_muted, Msg::SetVolume(if vol > 0.0 { 0.0 } else { 0.8 })),
            slider(0.0..=1.0, vol, Msg::SetVolume).width(Length::Fixed(96.0)).style(move |_, s| neo::slider_style(p, s)),
            neo::round_toggle(p, ic(Ico::Queue, 18.0, tint(app.queue_open)), app.queue_open, Msg::ToggleQueue, 38.0),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fixed(210.0)),
    ]
    .spacing(18)
    .align_y(Alignment::Center);

    container(
        container(bar)
            .padding([12, 18])
            .style(move |_| neo::panel(p.surface, neo::R_PANEL)),
    )
    .padding(Padding { top: 8.0, right: 22.0, bottom: 16.0, left: 22.0 })
    .width(Length::Fill)
    .into()
}

fn play_pause_button<'a>(app: &'a App, size: f32) -> E<'a> {
    let p = app.palette();
    let kind = if app.playing { Ico::Pause } else { Ico::Play };
    neo::round_accent(p, ic(kind, size * 0.42, p.on_primary), Some(Msg::Toggle), size)
}

fn back_button(p: &'static Palette, to: View) -> Element<'static, Msg> {
    button(row![ic(Ico::Back, 14.0, p.text_muted), tx("Back", 13.0, p.text_muted)].spacing(6).align_y(Alignment::Center))
        .on_press(Msg::Go(to))
        .padding(Padding::new(7.0).left(8).right(14))
        .style(move |_, s| btn_clear(p, s))
        .into()
}

// -------------------------------------------------------- queue panel ---

fn queue_panel<'a>(app: &'a App) -> E<'a> {
    let p = app.palette();
    let mut c = iced::widget::column![row![
        tx("Queue", 18.0, p.text).font(bold()),
        iced::widget::horizontal_space(),
        ibtn(p, Ico::Close, 14.0, p.text_muted, Msg::ToggleQueue),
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
                        container(if on { ic(Ico::Play, 11.0, neo::accent(p)) } else { tx(" ", 11.0, p.primary).into() })
                            .width(Length::Fixed(16.0)),
                        iced::widget::column![
                            tx(t.title.clone(), 13.0, if on { neo::accent(p) } else { p.text }),
                            tx(t.artist.clone(), 11.0, p.text_muted),
                        ]
                        .width(Length::Fill),
                        ibtn(p, Ico::Close, 12.0, p.text_muted, Msg::QueueRemove(i)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::new(5.0).left(10).right(4))
                .width(Length::Fill)
                .style(move |_| if on { neo::panel(p.surface, 10.0) } else { container::Style::default() }),
            );
        }
    }
    container(neo::raised_sized(p,
        container(scroll(p, c)).padding(10).height(Length::Fill),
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
    let p = app.palette();
    let Some(t) = current_track(app) else {
        return empty_page(app, "Nothing playing", "Choose a track from your music library.", "Music library", Msg::Go(View::Songs));
    };
    let art = app.cover(t.art_key.as_deref());
    let active = active_lyric(app);
    let lo = active.saturating_sub(6);
    let hi = (active + 7).min(app.lyrics.len());
    let mut lyrics = iced::widget::column![].spacing(8).align_x(Alignment::Center);
    if app.lyrics.is_empty() {
        lyrics = lyrics.push(tx("No lyrics for this track. Put a .lrc file with the same name next to it and rescan.", 12.0, p.text_muted));
    } else {
        for i in lo..hi {
            let line = &app.lyrics[i].1;
            lyrics = lyrics.push(
                tx(
                    if line.is_empty() { "…".to_string() } else { line.clone() },
                    if i == active { 17.0 } else { 13.0 },
                    if i == active { neo::accent(p) } else { p.text_muted },
                )
                .font(if i == active { bold() } else { regular() }),
            );
        }
    }
    let bg_viz = iced::widget::canvas(VizCanvas {
        data: Arc::clone(&app.viz),
        kind: app.settings.viz_id.to_string(),
        colors: [p.primary, p.secondary, p.info, p.warning],
    })
    .width(Length::Fill)
    .height(Length::Fill);
    let track = iced::widget::column![
        art_block(p, art, 220.0, false),
        tx(t.title.clone(), 30.0, p.text).font(bold()),
        tx(format!("{} · {}", t.artist, t.album), 15.0, p.text_muted),
        favourite_button(app, Tab::Music, &t.id),
    ].spacing(12).align_x(Alignment::Center).width(Length::FillPortion(3));
    let lyrics = container(
        iced::widget::column![
            tx("Lyrics", 17.0, p.text).font(bold()),
            iced::widget::scrollable(lyrics).height(Length::Fill),
        ].spacing(14),
    )
    .padding(20)
    .width(Length::FillPortion(2))
    .height(Length::Fill)
    .style(move |_| neo::panel(p.surface, 14.0));
    let screen = iced::widget::column![
        tx("Now Playing", 28.0, p.text).font(bold()),
        row![track, lyrics].spacing(20).height(Length::Fill).align_y(Alignment::Center),
    ].spacing(18).padding(page_padding());
    iced::widget::stack![bg_viz, screen].width(Length::Fill).height(Length::Fill).into()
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
    let p = app.palette();
    let mut c = iced::widget::column![tx("Add to playlist", 18.0, p.text).font(bold())].spacing(8);
    for playlist in &app.playlists {
        let tid = app.playlist_picker.clone();
        c = c.push(
            button(tx(playlist.name.clone(), 14.0, p.text))
                .on_press_maybe(tid.map(|tid| Msg::PlaylistAdd(playlist.id.clone(), tid)))
                .padding(Padding::new(9.0).left(14))
                .width(Length::Fill)
                .style(move |_, s| btn_clear(p, s)),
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
                .style(move |_, s| neo::input_style(p, s)),
            button(tx("Create", 13.0, p.on_primary))
                .on_press(Msg::PlaylistCreate)
                .padding(Padding::new(9.0).left(16).right(16))
                .style(move |_, s| neo::accent_btn(p, s, neo::R_CTRL)),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    );
    c = c.push(button(tx("Close", 12.0, p.text_muted)).on_press(Msg::PlaylistModal(None)).padding(6).style(move |_, s| btn_clear(p, s)));
    container(neo::raised(p, container(c.padding(24).max_width(380)), neo::R_PANEL, 1.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(move |_| neo::veil(p))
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
    button(ic(kind, 18.0, hud_fg())).on_press(msg).padding(8).style(move |_, s| hud_btn_style(s)).into()
}

fn hud_text<'a>(p: &'static Palette, label: &str, selected: bool, msg: Msg) -> E<'a> {
    button(tx(label.to_string(), 12.0, if selected { neo::accent(p) } else { hud_fg() }))
        .on_press(msg)
        .padding(Padding::new(7.0).left(11).right(11))
        .style(move |_, s| hud_btn_style(s))
        .into()
}

fn video_view<'a>(app: &'a App) -> E<'a> {
    let p = app.palette();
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
            .style(move |_| black_style()),
        ),
        None => {
            let msg = if let Some(err) = &st.err { err.clone() } else { "Loading…".to_string() };
            layers = layers.push(
                container(tx(msg, 14.0, hud_fg())).center_x(Length::Fill).center_y(Length::Fill).style(move |_| black_style()),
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
                    app.video.as_ref().map(|video| favourite_button(app, Tab::Videos, &video.id))
                        .unwrap_or_else(|| iced::widget::Space::new(0, 0).into()),
                    hud_icon(Ico::Full, Msg::VideoFullscreen),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(Padding::new(4.0).left(8).right(8))
            .width(Length::Fill)
            .style(move |_| hud_panel()),
        )
        .width(Length::Fill)
        .padding(14)
        .align_y(Alignment::Start),
    );
    // bottom hud
    let audio_sel = st.tracks.iter().any(|t| t.kind == "audio" && t.selected);
    let sub_sel = st.tracks.iter().any(|t| t.kind == "sub" && t.selected);
    let controls = row![
        neo::round_accent(p,
            ic(if st.paused { Ico::Play } else { Ico::Pause }, 19.0, p.on_primary),
            Some(Msg::VideoToggle),
            46.0
        ),
        hud_text(p, "−10s", false, Msg::VideoSeekBy(-10.0)),
        hud_text(p, "+10s", false, Msg::VideoSeekBy(10.0)),
        tx(format!("{:.1}x", app.video_ui.rate), 12.0, hud_fg()),
        iced::widget::horizontal_space(),
        hud_text(p, "CC", sub_sel, Msg::VideoPanel(2)),
        hud_text(p, "Spd", false, Msg::VideoPanel(3)),
        hud_text(p, "Audio", audio_sel, Msg::VideoPanel(4)),
        hud_text(p, "Mark", false, Msg::VideoMarker),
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
                            .style(move |_, s| neo::slider_style(p, s)),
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
            .style(move |_| hud_panel()),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(14)
        .align_y(Alignment::End),
    );
    container(layers).width(Length::Fill).height(Length::Fill).style(move |_| black_style()).into()
}

fn video_panel<'a>(app: &'a App, st: VStats) -> E<'a> {
    let p = app.palette();
    match app.video_ui.panel {
        2 => {
            let mut c = iced::widget::column![tx("Subtitles", 13.0, p.text).font(bold())].spacing(4);
            for t in st.tracks.iter().filter(|t| t.kind == "sub") {
                c = c.push(
                    button(tx(t.label.clone(), 12.0, if t.selected { p.primary } else { p.text }))
                        .on_press(Msg::VideoSub(t.id))
                        .padding(4)
                        .style(move |_, s| btn_clear(p, s)),
                );
            }
            c = c.push(button(tx("Load .srt or .vtt…", 12.0, p.text)).on_press(Msg::PickSubtitle).padding(4).style(move |_, s| btn_clear(p, s)));
            panel_box(p, c)
        }
        3 => {
            let mut c = iced::widget::column![tx("Speed", 13.0, p.text).font(bold())].spacing(4);
            for r in [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0] {
                c = c.push(
                    button(tx(format!("{r}x"), 12.0, if (app.video_ui.rate - r).abs() < 0.01 { p.primary } else { p.text }))
                        .on_press(Msg::VideoSpeed(r))
                        .padding(4)
                        .style(move |_, s| btn_clear(p, s)),
                );
            }
            panel_box(p, c)
        }
        4 => {
            let mut c = iced::widget::column![tx("Audio tracks", 13.0, p.text).font(bold())].spacing(4);
            for t in st.tracks.iter().filter(|t| t.kind == "audio") {
                c = c.push(
                    button(tx(t.label.clone(), 12.0, if t.selected { p.primary } else { p.text }))
                        .on_press(Msg::VideoAudio(t.id))
                        .padding(4)
                        .style(move |_, s| btn_clear(p, s)),
                );
            }
            panel_box(p, c)
        }
        5 => {
            let mut c = iced::widget::column![button(tx("+ Add marker", 12.0, p.text)).on_press(Msg::VideoMarker).padding(4).style(move |_, s| btn_clear(p, s))].spacing(4);
            if let Some(v) = app.video.as_ref() {
                if let Some(chs) = &v.chapters {
                    for ch in chs {
                        c = c.push(
                            button(tx(format!("{}  {}", fmt_time(ch.t), ch.label), 12.0, p.text))
                                .on_press(Msg::VideoSeek(ch.t))
                                .padding(4)
                                .style(move |_, s| btn_clear(p, s)),
                        );
                    }
                }
            }
            panel_box(p, c)
        }
        _ => iced::widget::Space::new(0, 0).into(),
    }
}


fn panel_box<'a>(p: &'static Palette, c: iced::widget::Column<'a, Msg>) -> E<'a> {
    neo::raised(p, container(c.padding(12).spacing(4)).max_width(280), neo::R_CARD, 0.5)
}

// -------------------------------------------------------------- canvas ---

pub struct VizCanvas {
    pub data: Arc<Mutex<VizData>>,
    pub kind: String,
    pub colors: [iced::Color; 4],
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
        let cols = self.colors;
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

fn art_block(p: &'static Palette, handle: Option<iced::widget::image::Handle>, size: f32, _round: bool) -> Element<'static, Msg> {
    match handle {
        // the cover is pre-cropped and corner-rounded when decoded (see app::decode_image)
        Some(h) => container(image(h).width(Length::Fixed(size)).height(Length::Fixed(size)).content_fit(iced::ContentFit::Cover))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .into(),
        None => container(ic(Ico::Note, size * 0.36, p.text_muted))
            .center_x(Length::Fixed(size))
            .center_y(Length::Fixed(size))
            .style(move |_| neo::panel(p.crust, size * 0.1))
            .into(),
    }
}

fn art_with_play(p: &'static Palette, handle: Option<iced::widget::image::Handle>, size: f32, msg: Option<Msg>) -> Element<'static, Msg> {
    let mut c = iced::widget::column![art_block(p, handle, size, false)].spacing(8).width(Length::Fixed(size));
    if let Some(m) = msg {
        c = c.push(
            button(ic(Ico::Play, 14.0, p.on_primary))
                .on_press(m)
                .padding(Padding::new(8.0).left(16).right(16))
                .style(move |_, s| neo::accent_btn(p, s, 12.0)),
        );
    }
    c.into()
}

fn scroll<'a>(p: &'static Palette, c: iced::widget::Column<'a, Msg>) -> E<'a> {
    iced::widget::scrollable(c)
        .direction(iced::widget::scrollable::Direction::Vertical(
            iced::widget::scrollable::Scrollbar::new().width(6).scroller_width(6).margin(4),
        ))
        .style(move |t, status| neo::scroll_style(p, t, status))
        .height(Length::Fill)
        .width(Length::Fill)
        .into()
}

fn library_page<'a>(app: &App, title: &str, count: usize) -> (std::ops::Range<usize>, E<'a>) {
    const PAGE_SIZE: usize = 30;
    let p = app.palette();
    let last_page = count.saturating_sub(1) / PAGE_SIZE;
    let page = app.library_page.min(last_page);
    let start = page * PAGE_SIZE;
    let mut header = row![tx(title.to_owned(), 28.0, p.text).font(bold()).width(Length::Fill)];
    if last_page > 0 {
        header = header.push(
            button("Previous").on_press_maybe(page.checked_sub(1).map(Msg::LibraryPage))
                .padding([8, 12]).style(move |_, s| neo::flat_btn(p, s)),
        ).push(tx(format!("{} / {}", page + 1, last_page + 1), 13.0, p.text_muted))
        .push(
            button("Next").on_press_maybe((page < last_page).then_some(Msg::LibraryPage(page + 1)))
                .padding([8, 12]).style(move |_, s| neo::flat_btn(p, s)),
        );
    }
    (start..(start + PAGE_SIZE).min(count), header.spacing(12).align_y(Alignment::Center)
        .padding(Padding { top: 16.0, right: 28.0, bottom: 8.0, left: 24.0 })
        .into())
}

fn page_scroll<'a>(p: &'static Palette, content: impl Into<E<'a>>) -> E<'a> {
    iced::widget::scrollable(content)
        .id(iced::widget::scrollable::Id::new("library-page"))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |t, status| neo::scroll_style(p, t, status))
        .into()
}

fn grid_of<'a>(p: &'static Palette, cards: impl IntoIterator<Item = E<'a>>) -> E<'a> {
    page_scroll(p, container(iced::widget::Row::with_children(cards).spacing(16).wrap())
        .width(Length::Fill)
        .padding(page_padding()))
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
fn btn_clear(p: &'static Palette, s: button::Status) -> button::Style {
    neo::flat_btn(p, s)
}

/// App-level window appearance (background + text).
pub fn app_style(p: &'static Palette) -> iced::application::Appearance {
    iced::application::Appearance { background_color: p.base, text_color: p.text }
}
