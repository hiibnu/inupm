use gpui_kit::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity,
    component::{
        ActiveTheme, IconName,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{ContextMenuExt, DropdownMenu},
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Member, Workspace};
use inupm_ui::{PersonToken, TypeScale, availability_label, text, text_with};

use crate::{Shell, nav::RowMenu, panel::Panel};

/// Someone in a list in the right panel. A click opens their profile.
pub fn person_row(
    list: &'static str,
    member: &Member,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    row(list, member, data, None, shell, cx)
}

/// Someone in the conversation in the panel, with what can be done about them.
pub fn member_row(
    member: &Member,
    data: &Workspace,
    role: Option<SharedString>,
    menu: Option<RowMenu>,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> AnyElement {
    let id = member.id.0;
    let name = text_with("channel.menu_of", "name", &member.name);
    let place = div()
        .id(("member-place", id))
        .relative()
        .child(row("member", member, data, role, shell, cx));
    let Some(menu) = menu else {
        return place.into_any_element();
    };
    let button = Button::new(("member-menu", id))
        .ghost()
        .icon(IconName::Ellipsis)
        .accessibility_label(name.clone())
        .tooltip(name)
        .dropdown_menu({
            let menu = menu.clone();
            move |items, window, cx| menu(items, window, cx)
        });
    place
        .child(h_flex().absolute().right_0().top_0().h_full().child(button))
        .context_menu(move |items, window, cx| menu(items, window, cx))
        .into_any_element()
}

fn row(
    list: &'static str,
    member: &Member,
    data: &Workspace,
    role: Option<SharedString>,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let is_me = member.id == data.me();
    let theme = cx.theme();
    let (id, hover, ring) = (member.id, theme.list_hover, theme.ring);
    let name: SharedString = if is_me {
        format!("{} ({})", member.name, text("office.you")).into()
    } else {
        (&member.name).into()
    };
    let detail = match role {
        Some(role) => {
            let parts = [role, availability_label(member, data)];
            let parts = parts.iter().filter(|it| !it.is_empty());
            let parts: Vec<_> = parts.map(SharedString::as_ref).collect();
            parts.join(" · ").into()
        }
        None => availability_label(member, data),
    };
    let shell = shell.clone();
    h_flex()
        .id((list, id.0))
        .test_support()
        .role(Role::Button)
        .aria_label(format!("{name}, {detail}"))
        .mx(rems(-0.75))
        .px_3()
        .py_2()
        .gap_3()
        .rounded(rems(0.875))
        .border_1()
        .border_color(theme.transparent)
        .map(|row| {
            if is_me {
                return row;
            }
            row.focusable()
                .tab_index(0)
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_color(ring))
                .on_click(move |_, window, cx| {
                    // An error means the window closed.
                    _ = shell.update(cx, |shell, cx| {
                        shell.open_panel(Panel::Person(id), window, cx);
                    });
                })
        })
        .child(PersonToken::new(member).presence(data, theme.background))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .type_row()
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(name),
                )
                .child(
                    div()
                        .type_meta()
                        .text_color(theme.muted_foreground)
                        .truncate()
                        .child(detail),
                ),
        )
}
