//! Everyone in a call. A camera that is on shows its picture, and the whole
//! figure in a call that is only played. One that is off shows the portrait.

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Call, Caller, Member, MemberId, Workspace};
use inupm_media::{Line, Quality, TileKind};
use inupm_ui::{
    Elevation, Figure, IconTile, PersonToken, ReactionGlyph, TokenSize, TypeScale, app_tokens,
    reaction_label, text, text_with,
};

use super::picture::Live;

/// More people than this stand together on the last tile.
const TILES: usize = 8;
const CORNER: f32 = 1.25;
/// Wide enough to cover the corners of a picture around the round ones: more than
/// 0.42 of `CORNER`, and some for the soft edge.
const FRAME: f32 = 0.75;

/// How much room each tile has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Room {
    Large,
    Medium,
    /// In the row below a shared screen.
    Small,
}

/// Everyone with a tile of their own.
pub fn shown_people(call: &Call) -> &[Caller] {
    let count = call.people.len();
    &call.people[..if count > TILES { TILES - 1 } else { count }]
}

/// The tiles of everyone, in rows of the same height. `speaker` is for a call
/// that is only played.
pub fn tiles(
    call: &Call,
    speaker: Option<MemberId>,
    live: Option<Live<'_>>,
    data: &Workspace,
    cx: &App,
) -> AnyElement {
    let count = call.people.len();
    let people = shown_people(call);
    let shown = people.len();
    let room = match (call.sharing, shown) {
        (Some(_), _) => Room::Small,
        (None, ..=3) => Room::Large,
        _ => Room::Medium,
    };
    let mut all: Vec<_> = people
        .iter()
        .filter_map(|caller| {
            let is_speaking =
                speaker == Some(caller.member) || caller.is_speaking && !caller.is_muted;
            tile(caller, is_speaking, room, live, data, cx)
        })
        .collect();
    if count > shown {
        all.push(more_tile(count - shown, cx));
    }
    let columns = match (room, all.len()) {
        (Room::Small, count) | (_, count @ ..=3) => count,
        (_, 4) => 2,
        (_, ..=6) => 3,
        _ => 4,
    };
    let mut rows = Vec::new();
    let mut all = all.into_iter().peekable();
    while all.peek().is_some() {
        let row: Vec<_> = all.by_ref().take(columns.max(1)).collect();
        rows.push(
            h_flex()
                .flex_1()
                .min_h_0()
                .max_h(rems(24.))
                .w_full()
                .justify_center()
                .gap_4()
                .children(row),
        );
    }
    match call.sharing.and_then(|id| data.member(id)) {
        Some(member) => v_flex()
            .size_full()
            .gap_4()
            .child(screen(member, live, data, cx))
            .children(rows.into_iter().map(|row| row.flex_none().h(rems(6.5))))
            .into_any_element(),
        None => v_flex()
            .size_full()
            .justify_center()
            .gap_4()
            .children(rows)
            .into_any_element(),
    }
}

fn surface(cx: &App) -> Div {
    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems(CORNER))
        .overflow_hidden()
        .bg(cx.theme().muted)
}

/// How someone is connected, if there is something to say about it.
fn trouble(member: MemberId, live: Option<Live<'_>>) -> Option<(&'static str, AppIcon)> {
    let stay = live?.stay;
    if stay.line() != Line::Connected {
        return None;
    }
    let quality = stay.person(member).map(|it| it.quality);
    Some(match quality {
        None => ("call.is_connecting", AppIcon::Ellipsis),
        Some(Quality::Poor) => ("call.poor_connection", AppIcon::SignalLow),
        Some(Quality::Lost) => ("call.lost_connection", AppIcon::WifiOff),
        Some(Quality::Unknown | Quality::Good) => return None,
    })
}

/// Nothing is known of the microphone of someone who is not connected yet.
fn is_muted(caller: &Caller, trouble: Option<(&'static str, AppIcon)>) -> bool {
    caller.is_muted && trouble.is_none_or(|(words, _)| words != "call.is_connecting")
}

/// A picture has square corners. This lies on them.
fn round_corners(radius: f32, cx: &App) -> Div {
    div()
        .absolute()
        .inset(rems(-FRAME))
        .rounded(rems(radius + FRAME))
        .border(rems(FRAME))
        .border_color(cx.theme().background)
}

fn tile(
    caller: &Caller,
    is_speaking: bool,
    room: Room,
    live: Option<Live<'_>>,
    data: &Workspace,
    cx: &App,
) -> Option<AnyElement> {
    let member = data.member(caller.member)?;
    let theme = cx.theme();
    let name: SharedString = if member.id == data.me() {
        text("line.you")
    } else {
        member.first_name().to_owned().into()
    };
    let figure = match room {
        Room::Large => 12.,
        Room::Medium => 8.,
        Room::Small => 5.5,
    };
    let picture = live.filter(|_| caller.has_camera);
    let picture = picture.and_then(|it| it.picture(member.id, TileKind::Camera, cx));
    let trouble = trouble(member.id, live);
    let has_picture = picture.is_some();
    // Nobody is drawn in place of a real camera.
    let is_drawn = caller.has_camera && live.is_none();
    let person = if let Some(picture) = picture {
        div().absolute().inset_0().child(picture).into_any_element()
    } else if is_drawn {
        div()
            .absolute()
            .bottom(rems(-0.375))
            .when(room == Room::Small, |it| it.right(rems(1.25)))
            .child(Figure::new(member.look, figure))
            .into_any_element()
    } else {
        let size = if room == Room::Small {
            TokenSize::Large
        } else {
            TokenSize::Hero
        };
        PersonToken::new(member).size(size).into_any_element()
    };
    let reaction = caller.reaction.as_ref().map(|kind| {
        chip(cx)
            .absolute()
            .top_3()
            .map(|chip| match (room, caller.has_hand_up) {
                // The face stands on the right of a low tile.
                (Room::Small, true) => chip.left(rems(3.25)),
                (Room::Small, false) => chip.left_3(),
                _ => chip.right_3(),
            })
            .p_1p5()
            .child(ReactionGlyph::new(kind, 1.75, data))
    });
    let hand = caller.has_hand_up.then(|| {
        chip(cx)
            .absolute()
            .top_3()
            .left_3()
            .p_1p5()
            .child(Icon::new(AppIcon::Hand).small().text_color(theme.link))
    });
    Some(
        surface(cx)
            .id(("caller", member.id.0))
            .test_support()
            .role(Role::Group)
            .aria_label(label(caller, &name, is_speaking, trouble, data))
            .flex_1()
            .min_w_0()
            .h_full()
            .max_w(rems(if room == Room::Small { 12. } else { 34. }))
            .when(is_drawn, |tile| {
                tile.bg(app_tokens(cx).person(member.id).opacity(
                    // A whole tile of the full tint would shout in the dark.
                    if theme.mode.is_dark() { 0.35 } else { 1. },
                ))
            })
            .border_2()
            .border_color(if is_speaking {
                theme.link
            } else {
                theme.transparent
            })
            // The name needs the left half of a low tile.
            .when(room == Room::Small, |tile| {
                tile.justify_end().pr(rems(1.25))
            })
            .child(person)
            .children(has_picture.then(|| round_corners(CORNER, cx)))
            .children(hand)
            .children(reaction)
            .child(
                // As wide as the tile, so that a long name ends within it.
                h_flex()
                    .absolute()
                    .bottom_2p5()
                    .left_2p5()
                    .right_2p5()
                    .when(room == Room::Small, |it| it.left_1p5().right_1p5())
                    .child(
                        name_chip(name, caller, is_speaking, trouble, cx)
                            .when(room == Room::Small, |chip| chip.px_1p5().gap_1()),
                    ),
            )
            .into_any_element(),
    )
}

/// Lies on a drawing, so it needs a ground of its own.
fn chip(cx: &App) -> Div {
    h_flex()
        .rounded(rems(0.625))
        .bg(cx.theme().popover)
        .raised(cx)
}

fn name_chip(
    name: SharedString,
    caller: &Caller,
    is_speaking: bool,
    trouble: Option<(&'static str, AppIcon)>,
    cx: &App,
) -> impl Styled + IntoElement + use<> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    chip(cx)
        .id(("caller-name", caller.member.0))
        .test_support()
        .min_w_0()
        .h(rems(1.625))
        .px_2()
        .gap_1p5()
        .type_meta()
        .font_weight(FontWeight::MEDIUM)
        .when(is_muted(caller, trouble), |chip| {
            chip.child(Icon::new(AppIcon::MicOff).xsmall().text_color(muted))
        })
        .when(is_speaking, |chip| {
            // The same mark that people have above their head in the office.
            chip.child(
                h_flex().gap(px(2.)).children(
                    [5., 11., 8., 4.]
                        .map(|height| div().w(px(2.)).h(px(height)).rounded_full().bg(theme.link)),
                ),
            )
        })
        .child(div().min_w_0().truncate().child(name))
        .children(trouble.map(|(_, icon)| Icon::new(icon).xsmall().text_color(muted)))
}

fn label(
    caller: &Caller,
    name: &str,
    is_speaking: bool,
    trouble: Option<(&'static str, AppIcon)>,
    data: &Workspace,
) -> String {
    let reaction = caller.reaction.as_ref();
    let facts = [
        is_speaking.then(|| text("office.speaking_now")),
        is_muted(caller, trouble).then(|| text("call.is_muted")),
        caller.has_camera.then(|| text("call.has_camera")),
        caller.has_hand_up.then(|| text("call.hand_is_up")),
        reaction.map(|kind| reaction_label(kind, data)),
        trouble.map(|(words, _)| text(words)),
    ];
    let facts = facts.into_iter().flatten().map(|it| it.to_string());
    std::iter::once(name.to_owned())
        .chain(facts)
        .collect::<Vec<_>>()
        .join(", ")
}

fn more_tile(count: usize, cx: &App) -> AnyElement {
    let words = text_with("call.more_people", "count", &count.to_string());
    surface(cx)
        .id("more-callers")
        .test_support()
        .role(Role::Group)
        .aria_label(words.clone())
        .flex_1()
        .min_w_0()
        .h_full()
        .px_2()
        .text_center()
        .type_row()
        .text_color(cx.theme().muted_foreground)
        .child(div().min_w_0().child(words))
        .into_any_element()
}

/// The shared screen of someone else. Before it comes, instead of one's own, and
/// in a call that is only played, words stand there.
fn screen(member: &Member, live: Option<Live<'_>>, data: &Workspace, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let is_mine = member.id == data.me();
    let title = if is_mine {
        text("call.you_share")
    } else {
        text_with("call.shares", "name", member.first_name())
    };
    let picture = live.filter(|_| !is_mine);
    let picture = picture.and_then(|it| it.picture(member.id, TileKind::Screen, cx));
    if let Some(picture) = picture {
        return surface(cx)
            .id("shared-screen")
            .test_support()
            .role(Role::Image)
            .aria_label(title)
            .flex_1()
            .min_h_0()
            .w_full()
            .child(picture)
            .child(round_corners(CORNER, cx))
            .into_any_element();
    }
    let hint = text(match (is_mine, live.is_some()) {
        (true, true) => "call.you_share_now",
        (true, false) => "call.you_share_hint",
        (false, true) => "call.shares_soon",
        (false, false) => "call.shares_hint",
    });
    surface(cx)
        .id("shared-screen")
        .test_support()
        .aria_label(format!("{title}. {hint}"))
        .flex_1()
        .min_h_0()
        .w_full()
        .border_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .items_center()
                .gap_3()
                .px_6()
                .text_center()
                .child(IconTile::new(
                    Icon::new(AppIcon::ScreenShare),
                    app_tokens(cx).pastel(1),
                    3.5,
                ))
                .child(div().type_heading().child(title))
                .child(
                    div()
                        .max_w(rems(26.))
                        .type_row()
                        .text_color(theme.muted_foreground)
                        .child(hint),
                ),
        )
        .into_any_element()
}
