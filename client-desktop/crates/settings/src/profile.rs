use std::hash::{BuildHasher, RandomState};

use gpui_kit::{
    AnyElement, App, Div, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::Radio,
    component::{
        ActiveTheme, WindowExt, button::Button, h_flex, input::InputState, switch::Switch, v_flex,
    },
    div, rems,
};
use inupm_domain::{Capability, Hair, Look, Member, NameProblem, Workspace, Zone};
use inupm_ui::{
    Figure, PersonToken, TokenSize, TypeScale, app_tokens, look_colors, notice, soft_input, text,
    text_with, undo_button, zone_label,
};

use crate::{
    PhotoPicker,
    controls::{block, framed, option, row, rows, segments, set},
    photo::remove_photo_button,
};

/// Identifies the notification that offers undo.
pub struct PhotoRemoved;

pub struct Fields {
    pub name: Entity<InputState>,
    pub role: Entity<InputState>,
    pub team: Entity<InputState>,
    pub phone: Entity<InputState>,
    pub email: Entity<InputState>,
    pub photo: Entity<PhotoPicker>,
}

pub fn render(workspace: &Entity<Workspace>, fields: &Fields, cx: &App) -> AnyElement {
    let data = workspace.read(cx);
    let Some(me) = data.member(data.me()) else {
        return div().into_any_element();
    };
    let has_contact = data.offers(Capability::Contact);
    let has_look = data.offers(Capability::Look);
    let has_photo = data.offers(Capability::Photo);
    let problem = Member::check_name(&fields.name.read(cx).value()).err();
    let problem = problem.map(|problem| match problem {
        NameProblem::TooLong => "settings.name_long",
        _ => "settings.name_missing",
    });
    let details = rows(
        [
            row(
                text("settings.name"),
                Some(text("settings.name_hint")),
                v_flex()
                    .w(rems(18.))
                    .max_w_full()
                    .gap_2()
                    .child(
                        soft_input(&fields.name, cx)
                            .id("settings-name")
                            .aria_label(text("settings.name")),
                    )
                    .children(problem.map(|problem| {
                        div()
                            .id("name-missing")
                            .test_support()
                            .type_meta()
                            .text_color(cx.theme().danger)
                            .child(text(problem))
                    })),
                cx,
            ),
            field_row("settings.role", &fields.role, cx),
            field_row("settings.team", &fields.team, cx),
        ]
        .into_iter()
        // Not every server knows teams.
        .take(if has_contact { 3 } else { 2 }),
        cx,
    );
    let contact = has_contact.then(|| {
        let contact = rows(
            [
                field_row("settings.phone", &fields.phone, cx),
                field_row("settings.email", &fields.email, cx),
                row(
                    text("settings.zone"),
                    Some(text("settings.zone_hint")),
                    zones(me.contact.zone, workspace, cx),
                    cx,
                ),
            ],
            cx,
        );
        block("settings.contact", None, cx).child(contact)
    });
    let preview = has_photo.then(|| {
        let preview = preview(me, workspace, &fields.photo, cx);
        PhotoPicker::drop_on(&fields.photo, preview, cx)
    });
    let look = has_look.then(|| {
        block("settings.look", Some("settings.look_hint"), cx).child(look_rows(workspace, me, cx))
    });
    v_flex()
        .gap_10()
        .children(preview)
        .child(details)
        .children(contact)
        .children(look)
        .into_any_element()
}

fn field_row(name: &'static str, field: &Entity<InputState>, cx: &App) -> Div {
    let field = div()
        .w(rems(18.))
        .max_w_full()
        .child(soft_input(field, cx).id(name).aria_label(text(name)));
    row(text(name), None, field, cx)
}

fn zones(current: Zone, workspace: &Entity<Workspace>, cx: &App) -> impl IntoElement + use<> {
    let options = Zone::ALL.map(|zone| {
        let (label, is_chosen) = (zone_label(zone), zone == current);
        let workspace = workspace.clone();
        let option = option(label.clone(), label.clone(), is_chosen, move |_, _, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.set_my_contact(|contact| contact.zone = zone);
                cx.notify();
            });
        });
        (option, label, is_chosen)
    });
    segments("zone", text("settings.zone"), options, cx)
}

/// The two places where others see the current member.
fn preview(
    me: &Member,
    workspace: &Entity<Workspace>,
    photo: &Entity<PhotoPicker>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let remove = me.photo.is_some().then(|| {
        let (workspace, photo) = (workspace.clone(), photo.clone());
        remove_photo_button().on_click(move |_, window, cx| {
            photo.update(cx, PhotoPicker::clear);
            remove_photo(&workspace, window, cx);
        })
    });
    let has_photo = me.photo.is_some();
    h_flex()
        .flex_wrap()
        .p_6()
        .gap_5()
        .rounded(rems(1.25))
        .bg(app_tokens(cx).own_message)
        .child(
            div()
                .id("profile-photo")
                .test_support()
                .role(Role::Image)
                .aria_label(text(if has_photo {
                    "photo.yours"
                } else {
                    "photo.none"
                }))
                .child(PersonToken::new(me).size(TokenSize::Hero)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w(rems(9.))
                .gap_1()
                .child(
                    div()
                        .type_title()
                        .truncate()
                        .child(SharedString::from(&me.name)),
                )
                .child(
                    div()
                        .type_message()
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .child(SharedString::from(&me.role)),
                )
                .child(PhotoPicker::controls(photo, "photo.change", None, remove, cx).pt_3()),
        )
        .child(Figure::new(me.look, 6.5))
}

/// Takes the photo away and offers to undo it.
fn remove_photo(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let removed = workspace.update(cx, |workspace, cx| {
        cx.notify();
        workspace.remove_my_photo()
    });
    let Some(removed) = removed else {
        return;
    };
    // The button is gone, and what stands before it is next.
    window.focus_prev(cx);
    let workspace = workspace.clone();
    let undo = notice(|| text("photo.removed"))
        .id::<PhotoRemoved>()
        .action(undo_button("undo-remove-photo", move |_, cx| {
            workspace.update(cx, |workspace, cx| {
                if workspace.restore_my_photo(removed.clone()) {
                    cx.notify();
                }
            });
        }))
        .autohide(true);
    window.push_notification(undo, cx);
}

fn look_rows(workspace: &Entity<Workspace>, me: &Member, cx: &App) -> impl IntoElement + use<> {
    let look = me.look;
    let colors = look_colors();
    let hair = Hair::ALL.into_iter().enumerate().map(|(ix, hair)| {
        let shown = Look { hair, ..look };
        choice(
            ("hair", ix),
            text_with("settings.look_hair_option", "number", &(ix + 1).to_string()),
            hair == look.hair,
            workspace,
            shown,
            cx,
        )
        .rounded(rems(1.))
        .child(PersonToken::new(me).look(shown))
    });
    // The darkest hair would vanish on a dark card, and the palest skin on a
    // light one.
    let outline = cx.theme().input;
    let swatches =
        |part: &'static str, colors: Vec<Hsla>, current: u8, with: fn(Look, u8) -> Look| {
            set(part, text(&format!("settings.look_{part}")))
                .flex()
                .flex_wrap()
                .gap_1()
                .children((0u8..).zip(colors).map(|(ix, color)| {
                    let number = (ix + 1).to_string();
                    choice(
                        (part, usize::from(ix)),
                        text_with(&format!("settings.look_{part}_option"), "number", &number),
                        usize::from(ix) == usize::from(current),
                        workspace,
                        with(look, ix),
                        cx,
                    )
                    .rounded_full()
                    .child(
                        div()
                            .size(rems(1.625))
                            .rounded_full()
                            .border_1()
                            .border_color(outline)
                            .bg(color),
                    )
                }))
        };
    rows(
        [
            v_flex()
                .py_4()
                .gap_3()
                .child(
                    div()
                        .type_row()
                        .font_weight(FontWeight::NORMAL)
                        .child(text("settings.look_hair")),
                )
                .child(
                    set("hair", text("settings.look_hair"))
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(hair),
                ),
            row(
                text("settings.look_hair_color"),
                None,
                swatches("hair_color", colors.hair, look.hair_color, |look, ix| {
                    Look {
                        hair_color: ix,
                        ..look
                    }
                }),
                cx,
            ),
            row(
                text("settings.look_skin"),
                None,
                swatches("skin", colors.skin, look.skin, |look, ix| Look {
                    skin: ix,
                    ..look
                }),
                cx,
            ),
            row(
                text("settings.look_outfit"),
                None,
                swatches("outfit", colors.outfit, look.outfit, |look, ix| Look {
                    outfit: ix,
                    ..look
                }),
                cx,
            ),
            row(
                text("settings.look_glasses"),
                None,
                glasses(workspace, look),
                cx,
            ),
            row(text("settings.look_surprise"), None, shuffle(workspace), cx),
        ],
        cx,
    )
}

fn glasses(workspace: &Entity<Workspace>, look: Look) -> Switch {
    let workspace = workspace.clone();
    Switch::new("glasses")
        .checked(look.glasses)
        .accessibility_label(text("settings.look_glasses"))
        .on_change(move |glasses, _, cx| {
            let glasses = *glasses;
            set_look(&workspace, Look { glasses, ..look }, cx);
        })
}

fn shuffle(workspace: &Entity<Workspace>) -> Button {
    let workspace = workspace.clone();
    shuffle_look(move |look, _, cx| set_look(&workspace, look, cx))
}

/// A button that offers another look each time.
pub fn shuffle_look(take: impl Fn(Look, &mut Window, &mut App) + 'static) -> Button {
    Button::new("shuffle-look")
        .outline()
        .icon(AppIcon::Dices)
        .label(text("settings.look_shuffle"))
        .on_click(move |_, window, cx| take(random_look(), window, cx))
}

/// Something that gives the current member the `shown` look.
fn choice(
    (part, ix): (&'static str, usize),
    label: SharedString,
    is_chosen: bool,
    workspace: &Entity<Workspace>,
    shown: Look,
    cx: &App,
) -> Radio {
    let workspace = workspace.clone();
    let option = option((part, ix), label, is_chosen, move |_, _, cx| {
        set_look(&workspace, shown, cx);
    });
    framed(option, is_chosen, cx).p(rems(0.1875))
}

fn set_look(workspace: &Entity<Workspace>, look: Look, cx: &mut App) {
    workspace.update(cx, |workspace, cx| {
        workspace.set_my_look(look);
        cx.notify();
    });
}

pub fn random_look() -> Look {
    // The standard library seeds every hasher differently, which is random
    // enough for a face.
    let [skin, hair, hair_color, outfit, glasses, ..] =
        RandomState::new().hash_one(()).to_le_bytes();
    let colors = look_colors();
    let pick = |byte: u8, count: usize| u8::try_from(usize::from(byte) % count).unwrap_or(0);
    Look {
        skin: pick(skin, colors.skin.len()),
        hair: Hair::ALL[usize::from(hair) % Hair::ALL.len()],
        hair_color: pick(hair_color, colors.hair.len()),
        outfit: pick(outfit, colors.outfit.len()),
        glasses: glasses % 3 == 0,
    }
}
