//! Everyone in a call, drawn. A camera that is on shows the whole figure, one
//! that is off the portrait.

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Call, Caller, MemberId, Workspace};
use inupm_ui::{
    Elevation, Figure, IconTile, PersonToken, ReactionGlyph, TokenSize, TypeScale, app_tokens,
    reaction_label, text, text_with,
};

/// More people than this stand together on the last tile.
const TILES: usize = 8;
const CORNER: f32 = 1.25;

/// How much room each tile has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Room {
    Large,
    Medium,
    /// In the row below a shared screen.
    Small,
}

/// The tiles of everyone, in rows of the same height.
pub fn tiles(call: &Call, speaker: Option<MemberId>, data: &Workspace, cx: &App) -> AnyElement {
    let count = call.people.len();
    let shown = if count > TILES { TILES - 1 } else { count };
    let room = match (call.sharing, shown) {
        (Some(_), _) => Room::Small,
        (None, ..=3) => Room::Large,
        _ => Room::Medium,
    };
    let mut all: Vec<_> = call.people[..shown]
        .iter()
        .filter_map(|caller| {
            let is_speaking = speaker == Some(caller.member);
            tile(caller, is_speaking, room, data, cx)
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
            .child(screen(member.id == data.me(), member.first_name(), cx))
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

fn tile(
    caller: &Caller,
    is_speaking: bool,
    room: Room,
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
    let person = if caller.has_camera {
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
            .aria_label(label(caller, &name, is_speaking, data))
            .flex_1()
            .min_w_0()
            .h_full()
            .max_w(rems(if room == Room::Small { 12. } else { 34. }))
            .when(caller.has_camera, |tile| {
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
            .children(hand)
            .children(reaction)
            .child(name_chip(name, caller, is_speaking, cx))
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

fn name_chip(name: SharedString, caller: &Caller, is_speaking: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    chip(cx)
        .absolute()
        .bottom_2p5()
        .left_2p5()
        .max_w_full()
        .h(rems(1.625))
        .px_2()
        .gap_1p5()
        .type_meta()
        .font_weight(FontWeight::MEDIUM)
        .when(caller.is_muted, |chip| {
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
}

fn label(caller: &Caller, name: &str, is_speaking: bool, data: &Workspace) -> String {
    let reaction = caller.reaction.as_ref();
    let facts = [
        is_speaking.then(|| text("office.speaking_now")),
        caller.is_muted.then(|| text("call.is_muted")),
        caller.has_camera.then(|| text("call.has_camera")),
        caller.has_hand_up.then(|| text("call.hand_is_up")),
        reaction.map(|kind| reaction_label(kind, data)),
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
        .flex_1()
        .min_w_0()
        .h_full()
        .type_row()
        .text_color(cx.theme().muted_foreground)
        .child(words)
        .into_any_element()
}

/// Stands where a shared screen will be. Nothing is recorded, and it says so.
fn screen(is_mine: bool, name: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (title, hint) = if is_mine {
        (text("call.you_share"), text("call.you_share_hint"))
    } else {
        (
            text_with("call.shares", "name", name),
            text("call.shares_hint"),
        )
    };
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
