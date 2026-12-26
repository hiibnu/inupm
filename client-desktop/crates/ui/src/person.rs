use std::{collections::HashMap, sync::Arc};

use gpui_kit::{
    App, BorderStyle, Bounds, Global, Hsla, IntoElement, ParentElement, PathBuilder, Pixels,
    RenderImage, RenderOnce, SharedString, Styled, Window, canvas, component::ActiveTheme, div,
    fill, img, point, prelude::FluentBuilder, px, quad, rems, size, transparent_black,
};
use inupm_domain::{Capability, Look, Member, MemberId, Picture, Presence, Workspace};

use crate::{
    FIGURE_HEIGHT, FIGURE_WIDTH, Facing, Step, TypeScale, app_tokens, figure_svg,
    photo::{self, Face},
    portrait_svg,
};

/// Largest avatar drawn from the small raster, in rem.
const SMALL_PORTRAIT: f32 = 3.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenSize {
    Small,
    Medium,
    Large,
    Hero,
}

impl TokenSize {
    /// The corner of a portrait, as a part of its side.
    pub const ROUNDNESS: f32 = 0.32;

    pub(crate) fn rems(self) -> f32 {
        match self {
            Self::Small => 1.5,
            Self::Medium => 2.,
            Self::Large => 2.75,
            Self::Hero => 6.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Drawing {
    SmallPortrait,
    Portrait,
    Figure,
}

/// Far more than one screen shows, so nothing visible is ever dropped.
const MOST_DRAWINGS: usize = 128;

/// Rasterised people, drawn once per look and kind. Trying on looks makes many
/// that nobody needs again, so the ones unused for longest go.
#[derive(Default)]
struct Portraits {
    drawings: HashMap<(Look, Drawing), Drawn>,
    /// Counts the times a drawing was asked for.
    clock: u64,
}

struct Drawn {
    image: Option<Arc<RenderImage>>,
    last_used: u64,
}

impl Portraits {
    /// Removes the drawing unused for longest once there are too many.
    fn trim(&mut self) -> Option<Arc<RenderImage>> {
        if self.drawings.len() <= MOST_DRAWINGS {
            return None;
        }
        let oldest = self
            .drawings
            .iter()
            .min_by_key(|(_, drawn)| drawn.last_used);
        let oldest = *oldest?.0;
        self.drawings.remove(&oldest)?.image
    }
}

impl Global for Portraits {}

fn draw(
    look: Look,
    drawing: Drawing,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let renderer = cx.svg_renderer();
    let portraits = cx.default_global::<Portraits>();
    portraits.clock += 1;
    let now = portraits.clock;
    let drawn = portraits
        .drawings
        .entry((look, drawing))
        .or_insert_with(|| {
            let (svg, scale) = match drawing {
                Drawing::SmallPortrait => (portrait_svg(look), 1.25),
                Drawing::Portrait => (portrait_svg(look), 2.5),
                Drawing::Figure => (figure_svg(look, Facing::Front, Step::Standing), 2.5),
            };
            Drawn {
                image: renderer.render_single_frame(svg.as_bytes(), scale).ok(),
                last_used: now,
            }
        });
    drawn.last_used = now;
    let image = drawn.image.clone();
    if let Some(unused) = portraits.trim() {
        cx.drop_image(unused, Some(window));
    }
    image
}

/// The whole figure as it walks through the office.
#[derive(IntoElement)]
pub struct Figure {
    look: Look,
    height: f32,
}

impl Figure {
    /// `height` is in rem.
    pub fn new(look: Look, height: f32) -> Self {
        Self { look, height }
    }
}

impl RenderOnce for Figure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let width = self.height * FIGURE_WIDTH / FIGURE_HEIGHT;
        div()
            .flex_none()
            .w(rems(width))
            .h(rems(self.height))
            .children(
                draw(self.look, Drawing::Figure, window, cx).map(|image| img(image).size_full()),
            )
    }
}

/// A person's photo, or their portrait on the tint that follows their ID.
#[derive(IntoElement)]
pub struct PersonToken {
    member: MemberId,
    shown: Shown,
    initials: SharedString,
    size: TokenSize,
    presence: Option<(PresenceDot, Hsla)>,
}

enum Shown {
    Photo(Look, Picture),
    Look(Look),
    /// Only to choose from, so it says nothing about a photo.
    Offer(Look),
}

impl Shown {
    fn of(look: Look, photo: Option<&Picture>) -> Self {
        match photo {
            Some(photo) => Self::Photo(look, photo.clone()),
            None => Self::Look(look),
        }
    }
}

impl PersonToken {
    pub fn new(member: &Member) -> Self {
        Self {
            member: member.id,
            shown: Shown::of(member.look, member.photo.as_ref()),
            initials: member.initials().into(),
            size: TokenSize::Large,
            presence: None,
        }
    }

    /// Someone who is about to become a member.
    pub fn newcomer(look: Look, photo: Option<&Picture>) -> Self {
        Self {
            member: MemberId(0),
            shown: Shown::of(look, photo),
            initials: SharedString::default(),
            size: TokenSize::Large,
            presence: None,
        }
    }

    /// Shows another look than the person has, for choosing one.
    #[must_use]
    pub fn look(mut self, look: Look) -> Self {
        self.shown = Shown::Offer(look);
        self
    }

    #[must_use]
    pub fn size(mut self, size: TokenSize) -> Self {
        self.size = size;
        self
    }

    /// Adds the availability mark, cut out of the `surface` behind the token.
    #[must_use]
    pub fn presence(mut self, data: &Workspace, surface: Hsla) -> Self {
        let known = data.member(self.member);
        let mark = known
            .filter(|_| data.offers(Capability::Presence))
            .and_then(|member| PresenceDot::of(member, data));
        self.presence = mark.map(|mark| (mark, surface));
        self
    }
}

impl RenderOnce for PersonToken {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tint = app_tokens(cx).person(self.member);
        let length = self.size.rems();
        let radius = rems(length * TokenSize::ROUNDNESS);
        let is_small = length <= SMALL_PORTRAIT;
        let (look, face) = match &self.shown {
            Shown::Photo(look, photo) => {
                let face = photo::face(self.member, photo, is_small, window, cx);
                (*look, Some(face))
            }
            Shown::Look(look) => {
                photo::forget(self.member, window, cx);
                (*look, None)
            }
            Shown::Offer(look) => (*look, None),
        };
        let (portrait, is_photo) = match face {
            Some(Face::Photo(image)) => (Some(image), true),
            Some(Face::Coming) => (None, true),
            Some(Face::Unreadable) | None => {
                let drawing = if is_small {
                    Drawing::SmallPortrait
                } else {
                    Drawing::Portrait
                };
                (draw(look, drawing, window, cx), false)
            }
        };
        // A photo can have the colour of what is behind it.
        let line = is_photo.then(|| cx.theme().border);
        let mark = (length * 0.3).max(0.6875);
        div()
            .relative()
            .flex_none()
            .size(rems(length))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size_full()
                    .rounded(radius)
                    .bg(tint)
                    .map(|token| match portrait {
                        Some(image) => token.child(img(image).size_full().rounded(radius)),
                        // Another face for a moment would only flash.
                        None if is_photo => token,
                        None => token.type_micro().child(self.initials),
                    }),
            )
            .children(line.map(|line| {
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius)
                    .border_1()
                    .border_color(line)
            }))
            .children(self.presence.map(|(dot, surface)| {
                div()
                    .absolute()
                    .right(rems(-0.1875))
                    .bottom(rems(-0.1875))
                    .p(rems(0.125))
                    .rounded_full()
                    .bg(surface)
                    .child(dot.size(mark))
            }))
    }
}

/// Overlapping portraits for a group of people.
#[derive(IntoElement)]
pub struct AvatarStack {
    people: Vec<PersonToken>,
    more: usize,
    surface: Hsla,
}

impl AvatarStack {
    /// `surface` is the colour behind the stack. `more` counts people who are
    /// not shown.
    pub fn new(people: Vec<PersonToken>, more: usize, surface: Hsla) -> Self {
        Self {
            people,
            more,
            surface,
        }
    }
}

impl RenderOnce for AvatarStack {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let surface = self.surface;
        let muted = cx.theme().muted_foreground;
        div()
            .flex()
            .flex_none()
            .items_center()
            .children(self.people.into_iter().enumerate().map(|(ix, token)| {
                div()
                    .when(ix > 0, |cell| cell.ml(rems(-0.5)))
                    .p(rems(0.125))
                    .rounded(rems(0.6875))
                    .bg(surface)
                    .child(token)
            }))
            .when(self.more > 0, |stack| {
                stack.child(
                    div()
                        .pl_1p5()
                        .type_meta()
                        .tabular()
                        .text_color(muted)
                        .child(format!("+{}", self.more)),
                )
            })
    }
}

/// Availability as a small mark. Each state has its own shape, and callers
/// place the text label next to it or in the row's accessible name.
#[derive(IntoElement)]
pub struct PresenceDot {
    presence: Presence,
    is_quiet: bool,
    size: f32,
}

impl PresenceDot {
    pub fn new(presence: Presence) -> Self {
        Self {
            presence,
            is_quiet: false,
            size: 0.625,
        }
    }

    /// The mark of someone now, which is a moon while they are not to be
    /// disturbed. Nothing while nobody knows whether they are there.
    pub fn of(member: &Member, data: &Workspace) -> Option<Self> {
        let presence = data.presence_of(member.id)?;
        Some(Self {
            is_quiet: data.quiet_until(member.id).is_some(),
            ..Self::new(presence)
        })
    }

    /// `size` is in rem.
    #[must_use]
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for PresenceDot {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = app_tokens(cx).presence(self.presence);
        let (presence, is_quiet) = (self.presence, self.is_quiet);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                if is_quiet {
                    paint_quiet(bounds, color, window);
                } else {
                    paint_presence(presence, bounds, color, window);
                }
            },
        )
        .flex_none()
        .size(rems(self.size))
    }
}

/// Paints the availability mark: a disc when free, a disc with a bar while
/// focusing, a disc with two dots in conversation, and a ring when away.
pub fn paint_presence(
    presence: Presence,
    bounds: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    let unit = bounds.size.width / 10.;
    let radius = bounds.size.width / 2.;
    let part = |x: f32, y: f32, w: f32, h: f32| {
        Bounds::new(
            bounds.origin + point(unit * x, unit * y),
            size(unit * w, unit * h),
        )
    };
    match presence {
        Presence::Away | Presence::Offline => window.paint_quad(quad(
            bounds,
            radius,
            transparent_black(),
            unit * if presence == Presence::Away { 2.6 } else { 1.6 },
            color,
            BorderStyle::Solid,
        )),
        Presence::Open => window.paint_quad(fill(bounds, color).corner_radii(radius)),
        Presence::Focusing => {
            window.paint_quad(fill(bounds, color).corner_radii(radius));
            let bar = fill(part(2.2, 4.1, 5.6, 1.8), gpui_kit::white());
            window.paint_quad(bar.corner_radii(px(1.)));
        }
        Presence::InConversation => {
            window.paint_quad(fill(bounds, color).corner_radii(radius));
            for x in [2.4, 5.6] {
                let dot = fill(part(x, 4., 2., 2.), gpui_kit::white());
                window.paint_quad(dot.corner_radii(unit));
            }
        }
    }
}

/// Paints the mark of someone who should not be disturbed: a crescent moon.
pub fn paint_quiet(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let unit = bounds.size.width / 10.;
    let at = |x: f32, y: f32| bounds.origin + point(unit * x, unit * y);
    let circle = |radius: f32| point(unit * radius, unit * radius);
    let mut moon = PathBuilder::fill();
    moon.move_to(at(5.4, 0.2));
    moon.arc_to(circle(4.9), px(0.), true, false, at(9.8, 6.2));
    moon.arc_to(circle(4.2), px(0.), false, true, at(5.4, 0.2));
    moon.close();
    if let Ok(path) = moon.build() {
        window.paint_path(path, color);
    }
}
