//! What only happens when a server lets people in.

use gpui_kit::{
    AnyElement, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement,
    ParentElement, Role, StatefulInteractiveElement, Subscription, TestSupportExt, Window,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
    },
};
use inupm_domain::{GoogleProblem, InviteId};
use inupm_protocol::InvitationKey;
use inupm_ui::text;

use super::{Inside, Question, SignIn, SignInEvent, Step, Way};
use crate::{
    remote::{Failure, Remote, Reply},
    shell,
    update::look_for_update,
    welcome::{
        card,
        choose::Choice,
        door::{create_words, enter_words},
        heading,
        link::{PasteLink, PasteLinkEvent},
        loss_words, ways,
    },
};

impl SignIn {
    pub(super) fn follow_remote(
        remote: &Entity<Remote>,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        let known = remote.downgrade();
        [
            cx.observe(remote, |_, _, cx| cx.notify()),
            // Nobody goes on with a proof that is still open.
            cx.on_release(move |_, cx| {
                // An error means that the application ends.
                _ = known.update(cx, Remote::drop_proof);
            }),
        ]
    }

    /// For an account that has no workspace to open by itself.
    pub fn go_inside(&mut self, inside: Inside, window: &mut Window, cx: &mut Context<Self>) {
        self.who = Some(inside.who);
        self.choose = None;
        self.show_choice(inside.found, window, cx);
    }

    /// Shows that the session ended, on the first step.
    pub fn tell_session_over(&mut self, cx: &mut Context<Self>) {
        self.problem = Some(text("welcome.session_over"));
        cx.notify();
    }

    /// Whether there is something behind this to go back to.
    pub(super) fn can_leave(&self, cx: &Context<Self>) -> bool {
        let remote = self.door.server();
        remote.is_some_and(|remote| remote.read(cx).can_go_back())
    }

    /// Drops whatever is on its way.
    pub(super) fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        if self.waiting.take().is_some() {
            self.show_waiting(false, None, cx);
            cx.notify();
        }
    }

    fn show_waiting(&self, is_waiting: bool, choice: Option<Choice>, cx: &mut Context<Self>) {
        if let Some(it) = &self.choose {
            it.update(cx, |it, cx| it.set_waiting(choice, cx));
        }
        if let Some(it) = &self.profile {
            it.update(cx, |it, cx| it.set_waiting(is_waiting, cx));
        }
        if let Some(it) = &self.create {
            it.update(cx, |it, cx| it.set_waiting(is_waiting, cx));
        }
        if let Some(it) = &self.link {
            it.update(cx, |it, cx| it.set_joining(is_waiting, cx));
        }
    }

    /// Goes on with an answer, at once or when it is there. Nothing else can be
    /// asked meanwhile.
    pub(super) fn ask<T: 'static>(
        &mut self,
        question: Question,
        reply: Reply<T>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let answer = match reply {
            Reply::Now(answer) => {
                then(self, answer, window, cx);
                return;
            }
            Reply::Later(answer) => answer,
        };
        self.problem = None;
        self.google_problem = None;
        let waiting = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            // An error means that the screen closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.stop_waiting(cx);
                then(this, answer, window, cx);
            });
        });
        self.waiting = Some((question, waiting));
        cx.notify();
    }

    pub(super) fn waits_for(&self, question: Question) -> bool {
        self.waiting.as_ref().is_some_and(|it| it.0 == question)
    }

    pub(super) fn take_google(
        &mut self,
        answer: Result<Inside, GoogleProblem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(inside) => {
                self.is_by_google = true;
                self.let_in(inside, window, cx);
            }
            Err(problem) => {
                if problem == GoogleProblem::Outdated {
                    look_for_update(cx);
                }
                self.go(Step::Email, window, cx);
                self.google_problem = Some(problem);
            }
        }
    }

    // Another account

    /// Leaves the first step behind the proof. A code opens a server only once,
    /// so nobody comes back here without another one, and the session ends.
    pub(super) fn leave_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(remote) = self.door.server().cloned() {
            let may_go = remote.read(cx).can_sign_out(cx);
            if may_go && remote.update(cx, Remote::losses).is_empty() {
                remote.update(cx, Remote::sign_out);
                return;
            }
        }
        self.go(self.before_proof(), window, cx);
    }

    /// Goes on with whoever proved their address. If something of another
    /// account would be lost, someone has to say first that it may be.
    pub(super) fn let_in(&mut self, inside: Inside, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remote) = self.door.server() else {
            self.find(inside, window, cx);
            return;
        };
        // Another window may have been written in meanwhile.
        shell::finish_others(window, cx);
        let losses = remote.update(cx, Remote::proof_costs);
        if losses.is_empty() {
            self.accept(inside, window, cx);
        } else {
            self.pending = Some((inside, losses));
            self.go(Step::Replace, window, cx);
        }
    }

    fn accept(&mut self, inside: Inside, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remote) = self.door.server().cloned() else {
            return;
        };
        self.sent = None;
        if remote.update(cx, Remote::accept_proof) {
            cx.emit(SignInEvent::Back);
        } else {
            self.find(inside, window, cx);
        }
    }

    pub(super) fn refuse_replacement(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        self.sent = None;
        if let Some(remote) = self.door.server() {
            remote.update(cx, Remote::drop_proof);
        }
    }

    pub(super) fn render_replacement(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, losses) = self.pending.as_ref()?;
        let title = text("session.other_title");
        let words = loss_words("session.other_one", "session.other", losses);
        let stay = Button::new("keep-account")
            .ghost()
            .large()
            .label(text("session.stay"))
            .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)));
        let go_on = Button::new("replace-account")
            .danger()
            .large()
            .label(text("session.replace"))
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some((inside, _)) = this.pending.take() {
                    this.accept(inside, window, cx);
                }
            }));
        let card = card(cx)
            .id("replace-question")
            .test_support()
            .track_focus(&self.card)
            .role(Role::Group)
            .aria_label(format!("{title}. {words}"))
            .child(heading(title, words, cx))
            .child(ways(
                Some(stay.into_any_element()),
                Some(go_on.into_any_element()),
            ));
        Some(card.into_any_element())
    }

    // Coming in

    /// Whether the account has a name to join with.
    pub(super) fn has_name(&self, cx: &Context<Self>) -> bool {
        let remote = self.door.server();
        remote.is_none_or(|it| it.read(cx).account_name(cx).is_some())
    }

    pub(super) fn ask_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remote) = self.door.server().cloned() else {
            return;
        };
        if self.link.is_none() {
            let form = cx.new(|cx| PasteLink::new(remote, window, cx));
            cx.subscribe_in(&form, window, |this, _, event, window, cx| match event {
                PasteLinkEvent::Back => this.go_back(window, cx),
                PasteLinkEvent::Join(token, _) if this.has_name(cx) => {
                    this.finish(Way::Link(*token), window, cx);
                }
                PasteLinkEvent::Join(token, invitation) => {
                    this.token = Some(*token);
                    this.ask_profile(Some(invitation.clone()), true, window, cx);
                }
            })
            .detach();
            self.link = Some(form);
        }
        self.go(Step::Link, window, cx);
    }

    /// Asks the server for the last step. The workspace opens by itself, and
    /// this screen closes with it.
    pub(super) fn enter(
        &mut self,
        remote: &Entity<Remote>,
        way: &Way,
        declined: Vec<InviteId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.waiting.is_some() {
            return;
        }
        let person = self.said.as_ref().and_then(|it| it.check_name().ok());
        let person = person.or_else(|| remote.read(cx).account_name(cx));
        let person = person.unwrap_or_default();
        let new = match way {
            Way::Create(draft) => self
                .create
                .as_ref()
                .and_then(|form| form.update(cx, |form, _| form.request(draft, person.clone()))),
            _ => None,
        };
        let reply = remote.update(cx, |remote, cx| {
            remote.turn_down(declined);
            match way {
                Way::Open(id) => remote.enter(*id, cx),
                Way::Join(id) => match id.on_wire() {
                    Some(id) => Reply::Later(remote.join(InvitationKey::Id { id }, person, cx)),
                    None => Reply::Now(Err(Failure::Unavailable)),
                },
                Way::Link(token) => {
                    let key = InvitationKey::Token { token: *token };
                    Reply::Later(remote.join(key, person, cx))
                }
                Way::Create(_) => match new {
                    Some((new, emails)) => Reply::Later(remote.create(&new, emails, cx)),
                    None => Reply::Now(Err(Failure::Failing)),
                },
            }
        });
        let choice = match way {
            Way::Open(id) => Some(Choice::Open(*id)),
            Way::Join(id) => Some(Choice::Join(*id)),
            Way::Link(_) | Way::Create(_) => None,
        };
        let is_waiting = matches!(reply, Reply::Later(_));
        self.ask(
            Question::Enter,
            reply,
            window,
            cx,
            |this, done, window, cx| {
                if let Err(failure) = done {
                    this.tell_not_in(failure, window, cx);
                }
            },
        );
        if is_waiting {
            self.show_waiting(true, choice, cx);
        }
    }

    fn tell_not_in(&mut self, failure: Failure, window: &mut Window, cx: &mut Context<Self>) {
        let words = Some(enter_words(failure));
        if failure == Failure::SignedOut {
            self.go(Step::Email, window, cx);
            self.problem = words;
            return;
        }
        match self.step {
            Step::Profile => {
                if let Some(it) = &self.profile {
                    it.update(cx, |it, cx| it.fail(words, cx));
                }
            }
            Step::Create => {
                if let Some(it) = &self.create {
                    it.update(cx, |it, cx| it.fail(Some(create_words(failure)), cx));
                }
            }
            Step::Link => {
                if let Some(it) = &self.link {
                    it.update(cx, |it, cx| it.fail(enter_words(failure), cx));
                }
            }
            _ => {
                if let Some(it) = &self.choose {
                    it.update(cx, |it, cx| it.fail(words, cx));
                }
            }
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }
}
