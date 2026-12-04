// Neumorphic ("soft UI") design system for Ronova.
//
// Everything here derives its colours from the active theme's palette (see
// `view::col`), so all themes get the same soft look automatically:
//
//   * surfaces share ONE colour (palette index 0) with the window background
//   * raised things = a light shadow top-left + a dark shadow bottom-right
//   * pressed / selected things = a concave (inset) gradient
//
// iced 0.13 only supports a single shadow per widget, so a "raised" element is
// two nested containers (one per shadow). The tiny-skia renderer draws shadows
// on the CPU, so keep BLUR modest and don't put shadows on long lists.
//
// Tuning: change the constants below and rebuild.

use iced::widget::{button, canvas, container, scrollable, slider, text_input};
use iced::{gradient, Background, Border, Color, Element, Gradient, Length, Padding, Point, Radians, Shadow, Size, Vector};

use crate::app::Msg;
use crate::view::col;

type E<'a> = Element<'a, Msg>;

// ------------------------------------------------------------ tuning knobs ---

/// Corner radius of big panels (sidebar, dock, settings sections).
pub const R_PANEL: f32 = 24.0;
/// Corner radius of cards (albums, artists, playlists).
pub const R_CARD: f32 = 20.0;
/// Corner radius of pills / inputs.
pub const R_CTRL: f32 = 14.0;
/// How far the shadows are pushed away from the surface, in px.
const DIST: f32 = 6.0;
/// How soft the shadows are, in px.
const BLUR: f32 = 14.0;

// ----------------------------------------------------------------- colours ---

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

pub fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn luma(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

/// The one surface colour everything is cut from.
pub fn surface() -> Color {
    col(0)
}

pub fn is_light() -> bool {
    luma(surface()) > 0.55
}

pub fn accent() -> Color {
    col(8)
}

/// Shadow colour for the lower-right edge.
pub fn shade_dark() -> Color {
    let s = surface();
    if is_light() {
        mix(s, Color::from_rgb(0.40, 0.47, 0.60), 0.55)
    } else {
        mix(s, Color::BLACK, 0.55)
    }
}

/// Highlight colour for the upper-left edge.
pub fn shade_light() -> Color {
    let s = surface();
    if is_light() {
        Color::WHITE
    } else {
        mix(s, Color::WHITE, 0.085)
    }
}

/// Slightly darker than the surface: slider rails, input wells.
pub fn groove() -> Color {
    mix(surface(), shade_dark(), 0.45)
}

fn grad(angle_deg: f32, from: Color, to: Color) -> Background {
    Background::Gradient(Gradient::Linear(
        gradient::Linear::new(Radians(angle_deg.to_radians())).add_stop(0.0, from).add_stop(1.0, to),
    ))
}

/// Gently bulging surface: light top-left, dark bottom-right.
fn convex() -> Background {
    grad(135.0, mix(surface(), shade_light(), 0.55), mix(surface(), shade_dark(), 0.20))
}

/// Pressed-in surface: dark top-left, light bottom-right.
fn concave() -> Background {
    grad(135.0, mix(surface(), shade_dark(), 0.38), mix(surface(), shade_light(), 0.50))
}

fn shadow(color: Color, dir: f32, depth: f32) -> Shadow {
    Shadow {
        color,
        offset: Vector::new(DIST * depth * dir, DIST * depth * dir),
        blur_radius: BLUR * depth,
    }
}

fn rounded(r: f32) -> Border {
    Border { radius: r.into(), width: 0.0, color: Color::TRANSPARENT }
}

// -------------------------------------------------------------- containers ---

fn raised_outer(r: f32, depth: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(surface())),
        border: rounded(r),
        shadow: shadow(shade_dark(), 1.0, depth),
        ..Default::default()
    }
}

fn raised_inner(r: f32, depth: f32) -> container::Style {
    container::Style {
        background: Some(convex()),
        border: rounded(r),
        shadow: shadow(shade_light(), -1.0, depth),
        ..Default::default()
    }
}

pub fn inset_style(r: f32) -> container::Style {
    container::Style {
        background: Some(concave()),
        border: Border { radius: r.into(), width: 1.0, color: with_alpha(shade_dark(), 0.25) },
        ..Default::default()
    }
}

/// A raised (embossed) block that shrinks to its content.
pub fn raised<'a>(content: impl Into<E<'a>>, radius: f32, depth: f32) -> E<'a> {
    raised_sized(content, radius, depth, Length::Shrink, Length::Shrink)
}

/// A raised block with explicit size. `depth` scales distance and blur (1.0 = full).
pub fn raised_sized<'a>(content: impl Into<E<'a>>, radius: f32, depth: f32, w: Length, h: Length) -> E<'a> {
    let inner = container(content).width(w).height(h).style(move |_| raised_inner(radius, depth));
    container(inner).width(w).height(h).style(move |_| raised_outer(radius, depth)).into()
}

/// A pressed-in well.
pub fn inset<'a>(content: impl Into<E<'a>>, radius: f32, w: Length, h: Length) -> E<'a> {
    container(content).width(w).height(h).style(move |_| inset_style(radius)).into()
}

/// Soft dimmed overlay behind modals and the full player.
pub fn veil() -> container::Style {
    container::Style { background: Some(Background::Color(with_alpha(surface(), 0.965))), ..Default::default() }
}

// ----------------------------------------------------------------- buttons ---

fn disabled_text(c: Color) -> Color {
    with_alpha(c, 0.4)
}

/// Transparent button that lives inside a raised wrapper (cards, round buttons).
/// Hover brightens a touch, pressed turns concave.
pub fn ghost(status: button::Status, radius: f32) -> button::Style {
    let text = col(5);
    match status {
        button::Status::Active => button::Style { text_color: text, border: rounded(radius), ..Default::default() },
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(with_alpha(shade_light(), 0.35))),
            text_color: text,
            border: rounded(radius),
            ..Default::default()
        },
        button::Status::Pressed => button::Style {
            background: Some(concave()),
            text_color: text,
            border: Border { radius: radius.into(), width: 1.0, color: with_alpha(shade_dark(), 0.25) },
            ..Default::default()
        },
        button::Status::Disabled => button::Style { text_color: disabled_text(text), border: rounded(radius), ..Default::default() },
    }
}

/// Accent-coloured action button with a single tinted shadow (no wrapper needed).
pub fn accent_btn(status: button::Status, radius: f32) -> button::Style {
    let a = accent();
    let on_accent = col(2);
    let up = grad(135.0, mix(a, Color::WHITE, 0.22), mix(a, Color::BLACK, 0.12));
    let down = grad(135.0, mix(a, Color::BLACK, 0.18), mix(a, Color::WHITE, 0.12));
    let lift = Shadow {
        color: with_alpha(mix(a, Color::BLACK, 0.55), 0.55),
        offset: Vector::new(3.0, 4.0),
        blur_radius: 10.0,
    };
    match status {
        button::Status::Active => button::Style { background: Some(up), text_color: on_accent, border: rounded(radius), shadow: lift },
        button::Status::Hovered => button::Style {
            background: Some(grad(135.0, mix(a, Color::WHITE, 0.32), mix(a, Color::BLACK, 0.06))),
            text_color: on_accent,
            border: rounded(radius),
            shadow: lift,
        },
        button::Status::Pressed => button::Style { background: Some(down), text_color: on_accent, border: rounded(radius), shadow: Shadow::default() },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(with_alpha(a, 0.35))),
            text_color: disabled_text(on_accent),
            border: rounded(radius),
            shadow: Shadow::default(),
        },
    }
}

/// Sidebar navigation item: selected = pressed in.
pub fn nav_btn(status: button::Status, active: bool) -> button::Style {
    let r = R_CTRL;
    if active {
        return button::Style {
            background: Some(concave()),
            text_color: accent(),
            border: Border { radius: r.into(), width: 1.0, color: with_alpha(shade_dark(), 0.25) },
            ..Default::default()
        };
    }
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hover.then(|| Background::Color(with_alpha(shade_light(), 0.30))),
        text_color: col(6),
        border: rounded(r),
        ..Default::default()
    }
}

/// Plain flat button (list actions, text links).
pub fn flat_btn(status: button::Status) -> button::Style {
    let text = col(5);
    match status {
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(with_alpha(shade_light(), 0.30))),
            text_color: text,
            border: rounded(10.0),
            ..Default::default()
        },
        button::Status::Pressed => button::Style {
            background: Some(concave()),
            text_color: text,
            border: rounded(10.0),
            ..Default::default()
        },
        button::Status::Disabled => button::Style { text_color: disabled_text(text), ..Default::default() },
        button::Status::Active => button::Style { text_color: text, ..Default::default() },
    }
}

/// Raised pill button with a text/content label.
pub fn pill<'a>(label: impl Into<E<'a>>, msg: Option<Msg>, padding: impl Into<Padding>) -> E<'a> {
    raised(
        button(label).on_press_maybe(msg).padding(padding).style(|_, s| ghost(s, R_CTRL)),
        R_CTRL,
        0.55,
    )
}

/// Circular raised button holding `content` (usually an icon).
pub fn round_btn<'a>(content: impl Into<E<'a>>, msg: Option<Msg>, size: f32, depth: f32) -> E<'a> {
    let r = size / 2.0;
    raised(
        button(container(content).center_x(Length::Fill).center_y(Length::Fill))
            .on_press_maybe(msg)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .padding(0)
            .style(move |_, s| ghost(s, r)),
        r,
        depth,
    )
}

/// Circular accent button (play / pause).
pub fn round_accent<'a>(content: impl Into<E<'a>>, msg: Option<Msg>, size: f32) -> E<'a> {
    let r = size / 2.0;
    raised(
        button(container(content).center_x(Length::Fill).center_y(Length::Fill))
            .on_press_maybe(msg)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .padding(0)
            .style(move |_, s| accent_btn(s, r)),
        r,
        0.75,
    )
}

/// Circular toggle: pressed in when on, raised when off.
pub fn round_toggle<'a>(content: impl Into<E<'a>>, on: bool, msg: Msg, size: f32) -> E<'a> {
    let r = size / 2.0;
    let b = button(container(content).center_x(Length::Fill).center_y(Length::Fill))
        .on_press(msg)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .padding(0);
    if on {
        inset(b.style(move |_, s| flat_toggle_on(s, r)), r, Length::Shrink, Length::Shrink)
    } else {
        raised(b.style(move |_, s| ghost(s, r)), r, 0.55)
    }
}

fn flat_toggle_on(status: button::Status, r: f32) -> button::Style {
    button::Style {
        background: matches!(status, button::Status::Hovered).then(|| Background::Color(with_alpha(shade_light(), 0.20))),
        text_color: accent(),
        border: rounded(r),
        ..Default::default()
    }
}

/// Settings radio: raised dot when off, pressed-in with an accent dot when on.
pub fn radio<'a>(on: bool, msg: Option<Msg>) -> E<'a> {
    let size = 26.0;
    let r = size / 2.0;
    if on {
        inset(
            container(
                container(iced::widget::Space::new(Length::Fixed(10.0), Length::Fixed(10.0))).style(|_| container::Style {
                    background: Some(Background::Color(accent())),
                    border: rounded(5.0),
                    ..Default::default()
                }),
            )
            .center_x(Length::Fixed(size))
            .center_y(Length::Fixed(size)),
            r,
            Length::Fixed(size),
            Length::Fixed(size),
        )
    } else {
        raised(
            button(iced::widget::Space::new(Length::Fixed(size), Length::Fixed(size)))
                .on_press_maybe(msg)
                .padding(0)
                .style(move |_, s| ghost(s, r)),
            r,
            0.45,
        )
    }
}

/// On/off switch: pressed-in track, accent knob when on.
pub fn switch<'a>(on: bool, msg: Msg) -> E<'a> {
    let knob: E<'a> = if on {
        container(iced::widget::Space::new(Length::Fixed(20.0), Length::Fixed(20.0)))
            .style(|_| container::Style { background: Some(Background::Color(accent())), border: rounded(10.0), ..Default::default() })
            .into()
    } else {
        raised(iced::widget::Space::new(Length::Fixed(20.0), Length::Fixed(20.0)), 10.0, 0.4)
    };
    let side = if on { iced::alignment::Horizontal::Right } else { iced::alignment::Horizontal::Left };
    let track = inset(
        container(knob).width(Length::Fixed(56.0)).height(Length::Fixed(30.0)).padding(5).align_x(side).align_y(iced::alignment::Vertical::Center),
        15.0,
        Length::Shrink,
        Length::Shrink,
    );
    button(track).on_press(msg).padding(0).style(|_, _| button::Style::default()).into()
}

// ----------------------------------------------------- slider / input / scroll ---

pub fn slider_style(status: slider::Status) -> slider::Style {
    let radius = match status {
        slider::Status::Active => 8.0,
        slider::Status::Hovered => 9.0,
        slider::Status::Dragged => 10.0,
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(accent()), Background::Color(groove())),
            width: 6.0,
            border: rounded(3.0),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius },
            background: Background::Color(accent()),
            border_width: 4.0,
            border_color: mix(surface(), shade_light(), 0.9),
        },
    }
}

pub fn input_style(status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused);
    text_input::Style {
        background: concave(),
        border: Border {
            radius: 16.0.into(),
            width: if focused { 1.5 } else { 1.0 },
            color: if focused { accent() } else { with_alpha(shade_dark(), 0.30) },
        },
        icon: col(6),
        placeholder: with_alpha(col(6), 0.75),
        value: col(5),
        selection: with_alpha(accent(), 0.35),
    }
}

pub fn scroll_style(_theme: &iced::Theme, status: scrollable::Status) -> scrollable::Style {
    let strength = match status {
        scrollable::Status::Active => 0.16,
        scrollable::Status::Hovered { .. } => 0.30,
        scrollable::Status::Dragged { .. } => 0.42,
    };
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller { color: mix(surface(), col(5), strength), border: rounded(4.0) },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail.clone(),
        horizontal_rail: rail,
        gap: None,
    }
}

// ------------------------------------------------------------------- icons ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ico {
    Play,
    Pause,
    Prev,
    Next,
    Shuffle,
    Repeat,
    RepeatOne,
    Volume,
    Mute,
    Queue,
    Close,
    Plus,
    Back,
    Down,
    Full,
    PlaylistAdd,
    Folder,
    Note,
}

pub struct Icon {
    pub kind: Ico,
    pub color: Color,
}

/// An icon at `size` px.
pub fn icon<'a>(kind: Ico, size: f32, color: Color) -> E<'a> {
    canvas(Icon { kind, color }).width(Length::Fixed(size)).height(Length::Fixed(size)).into()
}

impl<Message: std::fmt::Debug + Send + 'static> canvas::Program<Message> for Icon {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        // WORKAROUND (iced_tiny_skia 0.13): a Frame's clip rectangle is queued in widget-local
        // coordinates but later intersected in window coordinates, so with a tight frame some
        // shapes get clipped away depending on float rounding. A huge frame keeps that harmless;
        // the canvas widget still clips to its own bounds via its layer.
        let mut f = canvas::Frame::new(renderer, Size::new(16384.0, 16384.0));
        // icons are drawn on a 24x24 grid
        let s = bounds.width.min(bounds.height) / 24.0;
        let c = self.color;
        let p = move |x: f32, y: f32| Point::new(x * s, y * s);
        let stroke = move || {
            canvas::Stroke::default()
                .with_width(2.0 * s)
                .with_color(c)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round)
        };
        let poly = move |pts: &[(f32, f32)], close: bool| {
            canvas::Path::new(|b| {
                b.move_to(p(pts[0].0, pts[0].1));
                for q in &pts[1..] {
                    b.line_to(p(q.0, q.1));
                }
                if close {
                    b.close();
                }
            })
        };
        // filled shape with a rounded outline (soft corners)
        let solid = |f: &mut canvas::Frame, pts: &[(f32, f32)]| {
            let path = poly(pts, true);
            f.fill(&path, c);
            f.stroke(&path, stroke().with_width(1.6 * s));
        };
        // iced_tiny_skia skips paths whose bounding box has zero width/height (a perfectly
        // vertical/horizontal single stroke), so nudge the end point by a hair in that case.
        let line = |f: &mut canvas::Frame, pts: &[(f32, f32)]| {
            let mut v = pts.to_vec();
            let (x0, y0) = v[0];
            if v.iter().all(|q| q.0 == x0) {
                v.last_mut().unwrap().0 += 0.02;
            }
            if v.iter().all(|q| q.1 == y0) {
                v.last_mut().unwrap().1 += 0.02;
            }
            f.stroke(&poly(&v, false), stroke())
        };

        match self.kind {
            Ico::Play => solid(&mut f, &[(8.0, 5.5), (8.0, 18.5), (18.5, 12.0)]),
            Ico::Pause => {
                for x in [7.0, 14.0] {
                    let path = canvas::Path::rounded_rectangle(p(x, 5.0), Size::new(3.2 * s, 14.0 * s), 1.4.into());
                    f.fill(&path, c);
                }
            }
            Ico::Prev => {
                solid(&mut f, &[(18.5, 5.5), (18.5, 18.5), (8.5, 12.0)]);
                line(&mut f, &[(5.5, 5.5), (5.5, 18.5)]);
            }
            Ico::Next => {
                solid(&mut f, &[(5.5, 5.5), (5.5, 18.5), (15.5, 12.0)]);
                line(&mut f, &[(18.5, 5.5), (18.5, 18.5)]);
            }
            Ico::Shuffle => {
                line(&mut f, &[(3.5, 7.0), (8.0, 7.0), (14.0, 17.0), (19.0, 17.0)]);
                line(&mut f, &[(3.5, 17.0), (8.0, 17.0), (9.8, 14.0)]);
                line(&mut f, &[(12.2, 10.0), (14.0, 7.0), (19.0, 7.0)]);
                line(&mut f, &[(16.8, 4.6), (19.4, 7.0), (16.8, 9.4)]);
                line(&mut f, &[(16.8, 14.6), (19.4, 17.0), (16.8, 19.4)]);
            }
            Ico::Repeat | Ico::RepeatOne => {
                line(&mut f, &[(5.0, 11.0), (5.0, 8.5), (7.0, 6.5), (18.5, 6.5)]);
                line(&mut f, &[(16.0, 4.0), (18.8, 6.5), (16.0, 9.0)]);
                line(&mut f, &[(19.0, 13.0), (19.0, 15.5), (17.0, 17.5), (5.5, 17.5)]);
                line(&mut f, &[(8.0, 15.0), (5.2, 17.5), (8.0, 20.0)]);
                if self.kind == Ico::RepeatOne {
                    line(&mut f, &[(10.6, 10.6), (12.0, 9.6), (12.0, 14.4)]);
                }
            }
            Ico::Volume | Ico::Mute => {
                solid(&mut f, &[(4.0, 9.6), (7.6, 9.6), (12.0, 5.8), (12.0, 18.2), (7.6, 14.4), (4.0, 14.4)]);
                if self.kind == Ico::Volume {
                    for r in [4.4, 7.6] {
                        let arc = canvas::Path::new(|b| {
                            b.arc(canvas::path::Arc {
                                center: p(12.0, 12.0),
                                radius: r * s,
                                start_angle: Radians(-0.75),
                                end_angle: Radians(0.75),
                            })
                        });
                        f.stroke(&arc, stroke().with_width(1.8 * s));
                    }
                } else {
                    line(&mut f, &[(15.5, 9.5), (20.5, 14.5)]);
                    line(&mut f, &[(20.5, 9.5), (15.5, 14.5)]);
                }
            }
            Ico::Queue => {
                line(&mut f, &[(4.0, 6.5), (15.0, 6.5)]);
                line(&mut f, &[(4.0, 12.0), (15.0, 12.0)]);
                line(&mut f, &[(4.0, 17.5), (10.0, 17.5)]);
                solid(&mut f, &[(15.5, 14.0), (15.5, 20.5), (20.5, 17.25)]);
            }
            Ico::Close => {
                line(&mut f, &[(6.0, 6.0), (18.0, 18.0)]);
                line(&mut f, &[(18.0, 6.0), (6.0, 18.0)]);
            }
            Ico::Plus => {
                line(&mut f, &[(12.0, 5.0), (12.0, 19.0)]);
                line(&mut f, &[(5.0, 12.0), (19.0, 12.0)]);
            }
            Ico::Back => line(&mut f, &[(14.5, 5.5), (8.0, 12.0), (14.5, 18.5)]),
            Ico::Down => line(&mut f, &[(5.5, 9.0), (12.0, 15.5), (18.5, 9.0)]),
            Ico::Full => {
                line(&mut f, &[(4.5, 9.0), (4.5, 4.5), (9.0, 4.5)]);
                line(&mut f, &[(15.0, 4.5), (19.5, 4.5), (19.5, 9.0)]);
                line(&mut f, &[(19.5, 15.0), (19.5, 19.5), (15.0, 19.5)]);
                line(&mut f, &[(9.0, 19.5), (4.5, 19.5), (4.5, 15.0)]);
            }
            Ico::PlaylistAdd => {
                line(&mut f, &[(4.0, 6.5), (14.5, 6.5)]);
                line(&mut f, &[(4.0, 11.5), (14.5, 11.5)]);
                line(&mut f, &[(4.0, 16.5), (10.0, 16.5)]);
                line(&mut f, &[(17.5, 13.5), (17.5, 20.0)]);
                line(&mut f, &[(14.25, 16.75), (20.75, 16.75)]);
            }
            Ico::Folder => {
                f.stroke(
                    &poly(&[(3.5, 7.0), (9.5, 7.0), (11.5, 9.0), (20.5, 9.0), (20.5, 18.5), (3.5, 18.5)], true),
                    stroke().with_width(1.8 * s),
                );
            }
            Ico::Note => {
                f.fill(&canvas::Path::circle(p(8.0, 17.5), 2.8 * s), c);
                f.fill(&canvas::Path::circle(p(17.0, 15.5), 2.8 * s), c);
                line(&mut f, &[(10.6, 17.0), (10.6, 6.5)]);
                line(&mut f, &[(19.6, 15.0), (19.6, 4.5)]);
                f.fill(&poly(&[(10.6, 6.5), (19.6, 4.5), (19.6, 8.2), (10.6, 10.2)], true), c);
            }
        }
        vec![f.into_geometry()]
    }
}
