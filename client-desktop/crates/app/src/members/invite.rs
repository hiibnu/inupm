//! Asking people to come, by their address or by a link.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Task,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Textarea, TextareaState},
        menu::DropdownMenu,
        switch::Switch,
        v_flex,
    },
    div, rems,
};
use inupm_domain::{
    Access, ConversationId, Invite, InviteDraft, InviteId, InviteProblem, Permission, Workspace,
};
use inupm_ui::{
    Actor, Choices, IconTile, TypeScale, choose, notice, robot_tint, text, text_count, text_with,
    text_with_all, undo_button, when_label,
};

use super::{access_label, requests};
use crate::{
    automation::{channels, chat_name},
    remote,
    shell::Form,
};

/// Identify the notifications of this file.
struct Invited;
struct LinkChanged;

pub struct InviteForm {
    workspace: Entity<Workspace>,
    emails: Entity<TextareaState>,
    access: Access,
    /// Only a guest is asked into one channel.
    chat: Option<ConversationId>,
    pub problem: Option<InviteProblem>,
    /// The server is asked. Dropping it drops the answer.
    pub asking: Option<Task<()>>,
    /// Why the server did not take it.
    pub failure: Option<SharedString>,
}

impl InviteForm {
    fn new(
        workspace: Entity<Workspace>,
        access: Access,
        chat: Option<ConversationId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let emails = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(text("member.emails_hint"))
        });
        Self {
            workspace,
            emails,
            access,
            chat,
            problem: None,
            asking: None,
            failure: None,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.emails
            .update(cx, |emails, cx| emails.focus(window, cx));
    }

    pub fn draft(&self, cx: &App) -> InviteDraft {
        InviteDraft {
            emails: self.emails.read(cx).value().into(),
            access: self.access,
            chat: self.chat,
        }
    }

    pub fn refuse(&mut self, problem: InviteProblem, window: &mut Window, cx: &mut Context<Self>) {
        if problem != InviteProblem::NoChannel {
            self.focus(window, cx);
        }
        self.problem = Some(problem);
        cx.notify();
    }
}

pub fn invite_problem(problem: &InviteProblem) -> SharedString {
    match problem {
        InviteProblem::Missing => text("member.no_email"),
        InviteProblem::TooMany => text("member.too_many"),
        InviteProblem::Wrong(it) => text_with("member.wrong_email", "email", it),
        InviteProblem::Member(it) => text_with("member.is_member", "email", it),
        InviteProblem::Waiting(it) => text_with("member.is_waiting", "email", it),
        InviteProblem::NoChannel => text("member.no_channel"),
        InviteProblem::NotAllowed => text("member.not_allowed"),
    }
}

/// Opens the form. The channel is the one that someone comes from, and `done`
/// hears that people were invited.
pub fn open_invite(
    workspace: &Entity<Workspace>,
    (access, chat): (Access, Option<ConversationId>),
    emails: Option<SharedString>,
    done: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if !workspace.read(cx).may(Permission::InvitePeople) {
        return;
    }
    let workspace = workspace.clone();
    let form = cx.new(|cx| InviteForm::new(workspace.clone(), access, chat, window, cx));
    if let Some(typed) = emails {
        form.update(cx, |form, cx| {
            form.emails
                .update(cx, |emails, cx| emails.set_value(typed, window, cx));
        });
    }
    let (field, asking) = (form.clone(), form.clone());
    let done: Rc<dyn Fn(&mut App)> = Rc::new(done);
    Form {
        title: text("member.invite_title"),
        confirm: "member.send_invites",
        body: form.clone().into(),
        focus: Box::new(move |window, cx| {
            field.update(cx, |form, cx| form.focus(window, cx));
        }),
        submit: Rc::new(move |window, cx| {
            if let Some(remote) = remote::current(cx) {
                requests::invite(&form, &remote, done.clone(), window, cx);
                return false;
            }
            let draft = form.read(cx).draft(cx);
            let sent = workspace.update(cx, |workspace, cx| {
                cx.notify();
                workspace.invite(&draft)
            });
            match sent {
                Ok(ids) => {
                    done(cx);
                    offer_undo(&workspace, ids, window, cx);
                    true
                }
                Err(problem) => {
                    form.update(cx, |form, cx| form.refuse(problem, window, cx));
                    false
                }
            }
        }),
    }
    .open_with(move |cx| asking.read(cx).asking.is_some(), window, cx);
}

fn offer_undo(
    workspace: &Entity<Workspace>,
    ids: Vec<InviteId>,
    window: &mut Window,
    cx: &mut App,
) {
    let (count, workspace) = (ids.len() as u64, workspace.clone());
    let key = ids.first().map_or(0, |id| id.0);
    let undo = notice(move || text_count("member.one_invited", "member.count_invited", count))
        .id1::<Invited>(("invited", key))
        .action(undo_button("undo-invite", move |_, cx| {
            workspace.update(cx, |workspace, cx| {
                cx.notify();
                for id in &ids {
                    workspace.set_invite_withdrawn(*id, true);
                }
            });
        }))
        .autohide(true);
    window.push_notification(undo, cx);
}

fn pick<T: Copy + PartialEq + 'static>(
    id: &'static str,
    label: &str,
    choices: Choices<T>,
    current: T,
    form: &Entity<InviteForm>,
    set: impl Fn(&mut InviteForm, T) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, border) = (theme.muted_foreground, theme.border);
    let known = choices.iter().find(|choice| choice.0 == current);
    let value = known.map_or_else(|| text("rule.choose"), |choice| choice.1.clone());
    let form = form.downgrade();
    let button = Button::new(id)
        .outline()
        .border_color(border)
        .accessibility_label(format!("{}: {value}", text(label)))
        .child(
            h_flex()
                .gap_2()
                .type_row()
                .child(value)
                .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
        )
        .dropdown_menu(move |menu, _, _| {
            let (form, set) = (form.clone(), set.clone());
            choose(menu, &choices, current, move |value, _, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| {
                    set(form, value);
                    cx.notify();
                });
            })
        });
    h_flex()
        .gap_3()
        .type_row()
        .child(
            div()
                .flex_none()
                .w(rems(6.))
                .text_color(muted)
                .child(text(label)),
        )
        .child(button)
        .into_any_element()
}

impl Render for InviteForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let roles = [Access::Member, Access::Admin, Access::Guest];
        let roles = roles.map(|access| (access, access_label(access))).to_vec();
        let form = cx.entity();
        let role = pick(
            "invite-role",
            "member.role",
            roles,
            self.access,
            &form,
            |form, access| form.access = access,
            cx,
        );
        let is_guest = self.access == Access::Guest;
        let chat = is_guest.then(|| {
            let choices = channels(self.workspace.read(cx)).into_iter();
            let choices = choices.map(|(id, name)| (Some(id), name)).collect();
            pick(
                "invite-channel",
                "app.channel",
                choices,
                self.chat,
                &form,
                |form, chat| form.chat = chat,
                cx,
            )
        });
        let theme = cx.theme();
        let hint = text(match self.access {
            Access::Admin | Access::Owner => "member.admin_hint",
            Access::Member => "member.member_hint",
            Access::Guest => "member.guest_hint",
        });
        let problem = self.problem.as_ref().map(invite_problem);
        let problem = problem.or_else(|| self.failure.clone());
        // Nothing is sent without a server.
        let note = match (remote::current(cx).is_some(), self.asking.is_some()) {
            (false, _) => Some(text("member.invite_mock")),
            (true, true) => Some(text("member.sending")),
            (true, false) => None,
        };
        v_flex()
            .pt_2()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(Textarea::new(&self.emails).aria_label(text("member.emails")))
                    .children(problem.map(|words| {
                        div()
                            .id("invite-problem")
                            .test_support()
                            .role(Role::Alert)
                            .aria_label(words.clone())
                            .type_meta()
                            .text_color(theme.danger)
                            .child(words)
                    })),
            )
            .child(role)
            .children(chat)
            .child(
                v_flex()
                    .gap_1()
                    .type_meta()
                    .text_color(theme.muted_foreground)
                    .child(hint)
                    .children(note.map(|it| div().id("invite-note").test_support().child(it))),
            )
    }
}

// The list

pub fn render(workspace: &Entity<Workspace>, cx: &App) -> AnyElement {
    let data = workspace.read(cx);
    let invites = data.invites();
    let rows: Vec<_> = invites.map(|it| render_row(it, workspace, cx)).collect();
    let muted = cx.theme().muted_foreground;
    let list = if rows.is_empty() {
        let none = div().px_3().type_row().text_color(muted);
        none.child(text("member.no_invites")).into_any_element()
    } else {
        v_flex().children(rows).into_any_element()
    };
    v_flex()
        .id("invites")
        .test_support()
        .gap_6()
        .child(render_link(workspace, cx))
        .child(list)
        .into_any_element()
}

fn render_row(invite: &Invite, workspace: &Entity<Workspace>, cx: &App) -> AnyElement {
    let data = workspace.read(cx);
    let theme = cx.theme();
    let (muted, border) = (theme.muted_foreground, theme.border);
    let (id, email) = (invite.id, SharedString::from(&invite.email));
    let by = Actor::of(invite.by, data).map_or_default(|by| by.name());
    let at = when_label(invite.at, data.now());
    let role = access_label(invite.access);
    let role = match invite.chat {
        Some(chat) => {
            let place = chat_name(chat, data);
            text_with_all("member.guest_of", &[("role", &role), ("place", &place)])
        }
        None => role,
    };
    let sent = text_with_all("member.sent_by", &[("name", &by), ("time", &at)]);
    let below = format!("{role} · {sent}");
    let again = workspace.clone();
    let withdraw = workspace.clone();
    h_flex()
        .id(("invite", id.0))
        .test_support()
        .role(Role::Group)
        .aria_label(format!("{email}, {below}"))
        .min_h(rems(4.))
        .px_3()
        .gap_3()
        .child(IconTile::new(AppIcon::Mail, robot_tint(cx), 2.25))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().type_row().truncate().child(email))
                .child(
                    div()
                        .type_meta()
                        .tabular()
                        .truncate()
                        .text_color(muted)
                        .child(below),
                ),
        )
        .child(
            Button::new(("invite-again", id.0))
                .outline()
                .border_color(border)
                .label(text("member.send_again"))
                .on_click(move |_, window, cx| {
                    let is_sent = again.update(cx, |workspace, cx| {
                        cx.notify();
                        workspace.send_invite_again(id)
                    });
                    if is_sent {
                        let done = notice(|| text("member.sent_again"));
                        window.push_notification(done.autohide(true), cx);
                    }
                }),
        )
        .child(
            Button::new(("invite-withdraw", id.0))
                .ghost()
                .icon(IconName::Close)
                .accessibility_label(text("member.withdraw"))
                .tooltip(text("member.withdraw"))
                .on_click(move |_, window, cx| {
                    let workspace = withdraw.clone();
                    let is_gone = workspace.update(cx, |workspace, cx| {
                        cx.notify();
                        workspace.set_invite_withdrawn(id, true)
                    });
                    if is_gone {
                        let undo = notice(|| text("member.withdrawn"))
                            .id1::<Invited>(("withdrawn", id.0))
                            .action(undo_button("undo-withdraw", move |_, cx| {
                                workspace.update(cx, |workspace, cx| {
                                    cx.notify();
                                    workspace.set_invite_withdrawn(id, false);
                                });
                            }))
                            .autohide(true);
                        window.push_notification(undo, cx);
                    }
                }),
        )
        .into_any_element()
}

fn render_link(workspace: &Entity<Workspace>, cx: &App) -> impl IntoElement + use<> {
    let data = workspace.read(cx);
    let theme = cx.theme();
    let (muted, border) = (theme.muted_foreground, theme.border);
    let is_on = data.invite_link().is_on;
    let address = SharedString::from(data.invite_address());
    let toggle = workspace.clone();
    let switch = Switch::new("invite-link")
        .checked(is_on)
        .accessibility_label(text("member.link"))
        .on_change(move |is_on: &bool, _, cx| {
            let is_on = *is_on;
            toggle.update(cx, |workspace, cx| {
                cx.notify();
                workspace.set_invite_link(is_on);
            });
        });
    let (copied, renew) = (address.clone(), workspace.clone());
    let tools = h_flex()
        .gap_2()
        .flex_wrap()
        .child(
            div()
                .flex_1()
                .min_w(rems(16.))
                .truncate()
                .type_row()
                .child(address),
        )
        .child(
            Button::new("copy-link")
                .outline()
                .border_color(border)
                .icon(AppIcon::Copy)
                .label(text("member.copy_link"))
                .on_click(move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
                    let done = notice(|| text("member.link_copied"));
                    window.push_notification(done.autohide(true), cx);
                }),
        )
        .child(
            Button::new("renew-link")
                .ghost()
                .icon(AppIcon::RefreshCw)
                .label(text("member.renew_link"))
                .on_click(move |_, window, cx| renew_link(&renew, window, cx)),
        );
    v_flex()
        .mx_3()
        .p_4()
        .gap_3()
        .rounded(rems(1.))
        .bg(theme.muted)
        .child(
            h_flex()
                .gap_3()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().type_row().child(text("member.link")))
                        .child(
                            div()
                                .type_meta()
                                .text_color(muted)
                                .child(text("member.link_hint")),
                        ),
                )
                .child(switch),
        )
        .children(is_on.then_some(tools))
}

fn renew_link(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let before = workspace.update(cx, |workspace, cx| {
        cx.notify();
        workspace.renew_invite_link()
    });
    let Some(before) = before else {
        return;
    };
    let workspace = workspace.clone();
    let undo = notice(|| text("member.link_renewed"))
        .id1::<LinkChanged>("link")
        .action(undo_button("undo-link", move |_, cx| {
            let before = before.clone();
            workspace.update(cx, |workspace, cx| {
                cx.notify();
                workspace.restore_invite_link(before);
            });
        }))
        .autohide(true);
    window.push_notification(undo, cx);
}
