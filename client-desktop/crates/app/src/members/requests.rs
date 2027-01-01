//! Invitations on a server. Every change is a request, whose answer is the
//! whole list as it is afterwards.

use std::{rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Task, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, IconName, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        spinner::Spinner,
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Access, ConversationId, InviteId, InviteProblem, MemberId, Permission, Workspace,
};
use inupm_protocol::{Invited, LinkChange, WaitingInvitation};
use inupm_ui::{
    Actor, IconTile, TypeScale, notice, robot_tint, text, text_count, text_with_all, when_label,
};

use super::{access_label, invite::InviteForm};
use crate::{
    automation::chat_name,
    remote::{Failure, Remote},
    welcome::enter_words,
};

/// Others change the list too, and nothing tells of that.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// Identifies the notification about a request.
struct Asked;

/// What the server is asked for just now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Busy {
    Again(InviteId),
    Withdraw(InviteId),
    Link(LinkChange),
}

pub struct ServerInvites {
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    failure: Option<Failure>,
    busy: Option<(Busy, Task<()>)>,
    /// Goes on asking while someone sees the list.
    looking: Option<Task<()>>,
    people: usize,
    _subscriptions: [Subscription; 2],
}

impl ServerInvites {
    pub fn new(
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe(&remote, |_, _, cx| cx.notify()),
            cx.observe(&workspace, |this, workspace, cx| {
                let people = workspace.read(cx).members().len();
                if std::mem::replace(&mut this.people, people) != people && this.looking.is_some() {
                    // Someone may have come in with one of them.
                    this.look(cx);
                }
                cx.notify();
            }),
        ];
        Self {
            people: workspace.read(cx).members().len(),
            workspace,
            remote,
            failure: None,
            busy: None,
            looking: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_shown(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        match (is_shown, self.looking.is_some()) {
            (true, false) => self.look(cx),
            (false, true) => self.looking = None,
            _ => {}
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, cx| {
                    let may = this.workspace.read(cx).may(Permission::InvitePeople);
                    may.then(|| this.remote.update(cx, Remote::ask_invites))
                });
                // An error means that the page closed.
                let Ok(asked) = asked else {
                    return;
                };
                if let Some(asked) = asked {
                    let failure = asked.await.err();
                    let told = this.update(cx, |this, cx| {
                        this.failure = failure;
                        cx.notify();
                    });
                    if told.is_err() {
                        return;
                    }
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    /// Asks for one thing at a time, and tells how it went.
    fn ask(&mut self, what: Busy, done: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let asked = self.remote.update(cx, |remote, cx| match what {
            Busy::Again(id) => remote.send_invite_again(id, cx),
            Busy::Withdraw(id) => remote.withdraw_invite(id, cx),
            Busy::Link(to) => remote.change_link(to, cx),
        });
        let asking = cx.spawn_in(window, async move |this, cx| {
            let failure = asked.await.err();
            // An error means that the page closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                let words = notice(move || failure.map_or_else(|| text(done), request_words));
                window.push_notification(words.id::<Asked>().autohide(true), cx);
                cx.notify();
            });
        });
        self.busy = Some((what, asking));
        cx.notify();
    }

    fn is_busy_with(&self, what: Busy) -> bool {
        self.busy.as_ref().is_some_and(|it| it.0 == what)
    }

    fn render_row(&self, invite: &WaitingInvitation, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let (id, email) = (InviteId::from(invite.id), SharedString::from(&invite.email));
        let by = Actor::of(MemberId::from(invite.by), data).map_or_default(|by| by.name());
        let at = when_label(data.moment_of(invite.sent_at), data.now());
        let role = access_label(Access::from(invite.access));
        let role = match invite.channel {
            Some(chat) => {
                let place = chat_name(ConversationId::from(chat), data);
                text_with_all("member.guest_of", &[("role", &role), ("place", &place)])
            }
            None => role,
        };
        let sent = text_with_all("member.sent_by", &[("name", &by), ("time", &at)]);
        let mut below = format!("{role} · {sent}");
        if data.moment_of(invite.expires_at) <= data.now() {
            below = format!("{below} · {}", text("member.invite_over"));
        } else if !invite.is_mailed {
            below = format!("{below} · {}", text("member.not_mailed"));
        }
        let is_busy = self.busy.is_some();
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
                    .child(div().type_meta().tabular().text_color(muted).child(below)),
            )
            .child(
                Button::new(("invite-again", id.0))
                    .outline()
                    .border_color(border)
                    .disabled(is_busy)
                    .loading(self.is_busy_with(Busy::Again(id)))
                    .label(text("member.send_again"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask(Busy::Again(id), "member.on_its_way", window, cx);
                    })),
            )
            .child(
                Button::new(("invite-withdraw", id.0))
                    .ghost()
                    .icon(IconName::Close)
                    .disabled(is_busy)
                    .loading(self.is_busy_with(Busy::Withdraw(id)))
                    .accessibility_label(text("member.withdraw"))
                    .tooltip(text("member.withdraw"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask(Busy::Withdraw(id), "member.withdrawn", window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_link(&self, url: Option<&str>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let is_busy = self.busy.is_some();
        let switch = Switch::new("invite-link")
            .checked(url.is_some())
            .disabled(is_busy)
            .accessibility_label(text("member.link"))
            .on_change(cx.listener(|this, is_on: &bool, window, cx| {
                let (to, done) = if *is_on {
                    (LinkChange::On, "member.link_on")
                } else {
                    (LinkChange::Off, "member.link_off")
                };
                this.ask(Busy::Link(to), done, window, cx);
            }));
        let tools = url.map(|url| {
            let (address, copied) = (SharedString::from(url.to_owned()), url.to_owned());
            h_flex()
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
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            let done = notice(|| text("member.link_copied"));
                            window.push_notification(done.autohide(true), cx);
                        }),
                )
                .child(
                    Button::new("renew-link")
                        .ghost()
                        .icon(AppIcon::RefreshCw)
                        .disabled(is_busy)
                        .loading(self.is_busy_with(Busy::Link(LinkChange::Renew)))
                        .label(text("member.renew_link"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let renew = Busy::Link(LinkChange::Renew);
                            this.ask(renew, "member.link_renewed", window, cx);
                        })),
                )
        });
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
            .children(tools)
    }
}

impl Render for ServerInvites {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.workspace.read(cx).id();
        let muted = cx.theme().muted_foreground;
        let remote = self.remote.read(cx);
        let list = remote.invites(id);
        let failure = self.failure.map(|failure| {
            let words = request_words(failure);
            div()
                .id("invites-problem")
                .test_support()
                .role(Role::Alert)
                .aria_label(words.clone())
                .px_3()
                .type_meta()
                .text_color(cx.theme().danger)
                .child(words)
        });
        let body = list.map(|list| {
            let link = list.link.as_ref().map(|it| it.url.as_str());
            let rows = list.waiting.iter().map(|it| self.render_row(it, cx));
            let rows: Vec<_> = rows.collect();
            v_flex()
                .gap_6()
                .child(self.render_link(link, cx))
                .when(rows.is_empty(), |body| {
                    let none = div().px_3().type_row().text_color(muted);
                    body.child(none.child(text("member.no_invites")))
                })
                .child(v_flex().children(rows))
        });
        let is_loading = body.is_none() && self.failure.is_none();
        v_flex()
            .id("invites")
            .test_support()
            .gap_4()
            .children(failure)
            .children(body)
            .when(is_loading, |page| {
                page.child(div().px_3().child(Spinner::new().color(muted)))
            })
    }
}

/// Why a request of a manager did not work.
pub(crate) fn request_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Unreachable => text("member.ask_offline"),
        Failure::Unavailable => text("member.ask_gone"),
        Failure::Failing | Failure::Malformed => text("member.ask_failing"),
        other => enter_words(other),
    }
}

/// Sends the form off. The dialog closes when the server took all of it.
pub fn invite(
    form: &Entity<InviteForm>,
    remote: &Entity<Remote>,
    done: Rc<dyn Fn(&mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    form.update(cx, |form, cx| {
        if form.asking.is_some() {
            return;
        }
        (form.problem, form.failure) = (None, None);
        let draft = form.draft(cx);
        let emails = match draft.check_addresses() {
            Ok(emails) => emails,
            Err(problem) => {
                form.refuse(problem, window, cx);
                return;
            }
        };
        let count = emails.len() as u64;
        let asked = remote.update(cx, |remote, cx| remote.invite(&draft, emails, cx));
        form.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            // An error means that the dialog closed.
            _ = this.update_in(cx, |form, window, cx| {
                form.asking = None;
                cx.notify();
                let problem = match answer {
                    Ok(Invited::Sent(_)) => {
                        done(cx);
                        window.close_dialog(cx);
                        let words = notice(move || {
                            text_count("member.one_invited", "member.count_invited", count)
                        });
                        window.push_notification(words.id::<Asked>().autohide(true), cx);
                        return;
                    }
                    Ok(Invited::Member { email }) => InviteProblem::Member(email),
                    Ok(Invited::Waiting { email }) => InviteProblem::Waiting(email),
                    Ok(Invited::NoChannel) => InviteProblem::NoChannel,
                    Ok(Invited::Unknown) => {
                        form.failure = Some(text("server.outdated"));
                        return;
                    }
                    Err(failure) => {
                        form.failure = Some(request_words(failure));
                        return;
                    }
                };
                form.refuse(problem, window, cx);
            });
        }));
        cx.notify();
    });
}
