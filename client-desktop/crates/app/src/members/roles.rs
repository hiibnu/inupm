//! What each role may do. The table is read from the rules, so it cannot say
//! anything else.

use gpui_kit::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Access, Permission, Workspace};
use inupm_ui::{TypeScale, text, text_with};

use super::access_label;

fn permission_label(what: Permission) -> SharedString {
    text(match what {
        Permission::SeeOpenPlaces => "member.may_see",
        Permission::CreateChannels => "member.may_create",
        Permission::SetUpProjects => "member.may_set_up",
        Permission::ManageTeams | Permission::ManageEmoji => "member.may_manage_teams",
        Permission::MakeRules => "member.may_automate",
        Permission::InvitePeople => "member.may_invite",
        Permission::ConnectApps => "member.may_connect",
        Permission::ManageRooms => "member.may_manage_rooms",
        Permission::ManageMembers => "member.may_manage",
        Permission::ManageOwners => "member.may_own",
    })
}

pub fn render(data: &Workspace, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, border) = (theme.muted_foreground, theme.border);
    let own = data.access();
    let cell = || div().flex().flex_none().justify_center().w(rems(5.5));
    let head = h_flex()
        .h(rems(2.75))
        .px_3()
        .type_meta()
        .text_color(muted)
        .child(div().flex_1())
        .children(Access::ALL.map(|access| {
            cell()
                .when(access == own, |cell| {
                    cell.font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                })
                .child(access_label(access))
        }));
    // Everybody may do this, which a table of exceptions would hide.
    let first = std::iter::once((text("member.may_talk"), [true; 4]));
    // Whoever may do one of these may do both, so they are one row.
    let others = Permission::ALL.into_iter();
    let others = others.filter(|what| match what {
        Permission::ManageEmoji => false,
        // Elsewhere the rooms are those of the office.
        Permission::ManageRooms => data.has_own_rooms(),
        _ => true,
    });
    let others = others.map(|what| {
        let may = Access::ALL.map(|access| access.may(what));
        (permission_label(what), may)
    });
    let rows = first.chain(others).enumerate().map(|(ix, (label, may))| {
        let who: Vec<_> = Access::ALL
            .iter()
            .zip(may)
            .filter(|(_, may)| *may)
            .map(|(access, _)| access_label(*access).to_string())
            .collect();
        h_flex()
            .id(("role-row", ix))
            .test_support()
            .role(Role::Row)
            .aria_label(format!("{label}: {}", who.join(", ")))
            .min_h(rems(3.))
            .px_3()
            .border_t_1()
            .border_color(border)
            .child(div().flex_1().min_w_0().py_2().type_row().child(label))
            .children(may.map(|may| {
                cell().child(if may {
                    Icon::new(IconName::Check)
                        .small()
                        .text_color(theme.foreground)
                } else {
                    Icon::new(IconName::Minus)
                        .small()
                        .text_color(muted.opacity(0.5))
                })
            }))
    });
    let rows: Vec<_> = rows.collect();
    v_flex()
        .id("roles")
        .test_support()
        .role(Role::Table)
        .aria_label(text("member.roles"))
        .max_w(rems(48.))
        .gap_3()
        .child(div().px_3().type_row().text_color(muted).child(text_with(
            "member.your_role",
            "role",
            &access_label(own),
        )))
        .child(v_flex().child(head).children(rows))
        .into_any_element()
}
