//! The page of the people, with four sides.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, ScrollHandle, StatefulInteractiveElement, Styled,
    Subscription, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Access, Permission, Workspace};
use inupm_ui::{
    Chosen, Marks, Returns, Sight, app_tokens, code_of, soft_input, switch_option, text,
    text_count, value_of,
};

use super::{
    audit, invite, open_invite, requests::ServerInvites, roles, server_audit::ServerAudit,
};
use crate::{pages, remote};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    People,
    Invites,
    Roles,
    Audit,
}

const SIDES: [(&str, Side); 4] = [
    ("people", Side::People),
    ("invites", Side::Invites),
    ("roles", Side::Roles),
    ("audit", Side::Audit),
];

pub struct MembersView {
    pub(super) workspace: Entity<Workspace>,
    pub(super) field: Entity<InputState>,
    side: Side,
    /// Whether the page is on screen.
    is_shown: bool,
    pub(super) scroll: ScrollHandle,
    pub(super) marks: Marks,
    /// The invitations and the audit that a server keeps.
    on_server: Option<(Entity<ServerInvites>, Entity<ServerAudit>)>,
    /// For the sides without a field.
    body: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl Focusable for MembersView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.side == Side::People {
            self.field.focus_handle(cx)
        } else {
            self.body.clone()
        }
    }
}

/// Only the people have a place to return to. The other sides are read once and
/// left.
impl Returns for MembersView {
    fn sights(&self, cx: &App) -> Vec<Sight> {
        if self.side != Side::People {
            return Vec::new();
        }
        self.marks.sight(&self.scroll, self.everyone(cx))
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        self.marks.return_to(sights, self.everyone(cx));
        cx.notify();
    }

    fn chosen(&self, cx: &App) -> Chosen {
        let mut chosen = Chosen::default();
        let side = code_of(&SIDES, &self.side);
        if let Some(side) = side.filter(|_| self.side != Side::default()) {
            chosen.add("side", side);
        }
        chosen.add_words(&self.field.read(cx).value());
        chosen
    }

    fn choose_again(&mut self, chosen: &Chosen, window: &mut Window, cx: &mut Context<Self>) {
        let side = chosen.get("side").and_then(|side| value_of(&SIDES, side));
        let side = side.filter(|side| self.can_show(*side, cx));
        self.turn_to(side.unwrap_or_default(), cx);
        let words = chosen.words().to_owned();
        self.field
            .update(cx, |field, cx| field.set_value(words, window, cx));
        cx.notify();
    }
}

impl MembersView {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("member.find")));
        let on_server = remote::current(cx).map(|remote| {
            let invites = cx.new(|cx| ServerInvites::new(workspace.clone(), remote.clone(), cx));
            let audit = cx.new(|cx| ServerAudit::new(workspace.clone(), remote, cx));
            (invites, audit)
        });
        let subscriptions = [
            cx.observe(&workspace, |this, _, cx| {
                // Someone may have lost the right to read a side just now.
                if !this.can_show(this.side, cx) {
                    this.turn_to(Side::People, cx);
                }
                cx.notify();
            }),
            cx.observe(&field, |_, _, cx| cx.notify()),
        ];
        Self {
            workspace,
            field,
            side: Side::default(),
            is_shown: false,
            scroll: ScrollHandle::new(),
            marks: Marks::default(),
            on_server,
            body: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn turn_to(&mut self, side: Side, cx: &mut Context<Self>) {
        self.side = side;
        self.tell_sides(cx);
    }

    /// What a server keeps is only asked for while someone can read it.
    pub fn set_shown(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        if is_shown != self.is_shown {
            self.is_shown = is_shown;
            self.tell_sides(cx);
        }
    }

    fn tell_sides(&self, cx: &mut Context<Self>) {
        let shown = self.is_shown.then_some(self.side);
        if let Some((invites, audit)) = &self.on_server {
            invites.update(cx, |it, cx| it.set_shown(shown == Some(Side::Invites), cx));
            audit.update(cx, |it, cx| it.set_shown(shown == Some(Side::Audit), cx));
        }
    }

    pub fn side(&self) -> Side {
        self.side
    }

    pub fn show(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_show(side, cx) && side != self.side {
            self.turn_to(side, cx);
            self.marks.forget();
        }
        self.scroll = ScrollHandle::new();
        self.focus(window, cx);
        cx.notify();
    }

    fn can_show(&self, side: Side, cx: &App) -> bool {
        let data = self.workspace.read(cx);
        match side {
            Side::People | Side::Roles => true,
            Side::Invites => data.may(Permission::InvitePeople),
            Side::Audit => data.can_see_audit(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle(cx).focus(window, cx);
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.set_placeholder(text("member.find"), window, cx);
        });
        cx.notify();
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let count = data.members().len() as u64;
        let below = text_count("channel.one_member", "channel.members", count);
        let tint = app_tokens(cx).pastel(0);
        let workspace = self.workspace.clone();
        pages::header(AppIcon::UsersRound, tint, text("member.page"), below, cx).children(
            data.may(Permission::InvitePeople).then(|| {
                Button::new("invite-people")
                    .primary()
                    .large()
                    .icon(IconName::Plus)
                    .label(text("member.invite"))
                    .on_click(move |_, window, cx| {
                        open_invite(&workspace, (Access::Member, None), None, |_| {}, window, cx);
                    })
            }),
        )
    }

    fn render_tools(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // Below this width the words of the sides have no room.
        let shows_label = window.viewport_size().width >= gpui_kit::px(760.);
        let sides = [
            (
                "members-people",
                "member.people",
                AppIcon::Users,
                Side::People,
            ),
            (
                "members-invites",
                "member.invites",
                AppIcon::Mail,
                Side::Invites,
            ),
            (
                "members-roles",
                "member.roles",
                AppIcon::ShieldCheck,
                Side::Roles,
            ),
            (
                "members-audit",
                "member.audit",
                AppIcon::FileClock,
                Side::Audit,
            ),
        ];
        let sides: Vec<_> = sides
            .into_iter()
            .filter(|(.., side)| self.can_show(*side, cx))
            .map(|(id, label, icon, side)| {
                switch_option(
                    id,
                    text(label),
                    icon,
                    self.side == side,
                    shows_label,
                    cx,
                    cx.listener(move |this, _, window, cx| this.show(side, window, cx)),
                )
            })
            .collect();
        let muted = cx.theme().muted_foreground;
        h_flex()
            .flex_none()
            .flex_wrap()
            .px_6()
            .pb_4()
            .gap_3()
            .justify_between()
            .child(
                h_flex()
                    .id("members-sides")
                    .role(Role::TabList)
                    .flex_none()
                    .p(rems(0.1875))
                    .gap(rems(0.1875))
                    .rounded(rems(0.8125))
                    .bg(cx.theme().tab_bar_segmented)
                    .children(sides),
            )
            .when(self.side == Side::People, |tools| {
                tools.child(
                    div().flex_1().min_w(rems(11.)).max_w(rems(22.)).child(
                        soft_input(&self.field, cx)
                            .large()
                            .cleanable(true)
                            .aria_label(text("member.find"))
                            .prefix(Icon::new(IconName::Search).small().text_color(muted)),
                    ),
                )
            })
    }
}

impl Render for MembersView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyElement = match self.side {
            Side::People => self.render_people(cx),
            Side::Invites => match &self.on_server {
                Some((invites, _)) => invites.clone().into_any_element(),
                None => invite::render(&self.workspace, cx),
            },
            Side::Roles => roles::render(self.workspace.read(cx), cx),
            Side::Audit => match &self.on_server {
                Some((_, audit)) => audit.clone().into_any_element(),
                None => audit::render(self.workspace.read(cx), cx),
            },
        };
        v_flex()
            .size_full()
            .child(self.render_header(cx))
            .child(self.render_tools(window, cx))
            .child(
                div()
                    .id("members")
                    .track_focus(&self.body)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("members-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(div().px_3().pb_8().child(body)),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}
