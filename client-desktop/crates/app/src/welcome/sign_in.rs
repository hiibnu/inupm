//! The one way in: an address, proved by a code or by Google, and then whatever
//! the address leads to.
//! Nothing is stored before the last step, which leaves with [`Arrival`].

mod demo;
#[cfg(test)]
mod tests;

use std::time::Duration;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState, OtpEvent, OtpInput, OtpState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    CODE_DIGITS, GoogleAnswer, GoogleProblem, GoogleRequest, Invitation, InviteId, Profile,
    SignInCode, SignInProblem, Verified, Workspace, WorkspaceDraft, WorkspaceId,
};
use inupm_ui::{GoogleMark, TypeScale, text, text_count, text_with};

use super::{
    card,
    choose::{Choice, Choose, ChooseEvent},
    complaint,
    create::{NewWorkspace, NewWorkspaceEvent},
    heading, letter_tile, news,
    profile::{ProfileEvent, ProfileForm},
    ways,
};
use crate::{
    APP_NAME,
    pages::{CODE_CONTEXT, CloseEntry, LeaveCode, OpenEntry, PasteCode},
};

const SECOND: Duration = Duration::from_secs(1);

pub enum SignInEvent {
    /// Someone answered everything.
    Done(Arrival),
}

/// What someone chose on the way in.
#[derive(Clone)]
pub struct Arrival {
    who: Verified,
    declined: Vec<InviteId>,
    /// Only of someone without a workspace.
    profile: Option<Profile>,
    way: Way,
}

#[derive(Clone)]
enum Way {
    Open(WorkspaceId),
    Join(InviteId),
    Create(WorkspaceDraft),
}

impl Arrival {
    /// Puts all of it into the workspace, which is the only thing that counts.
    pub fn arrive(&self, data: &mut Workspace) {
        let (who, profile) = (&self.who, self.profile.as_ref());
        // Should one fail after all, nobody is in, and the screen stays.
        let is_in = match &self.way {
            Way::Open(id) => data.sign_in(who, *id),
            Way::Join(id) => {
                let channel = text("welcome.first_channel");
                data.accept_invitation(who, *id, profile, &channel)
                    .is_some()
            }
            Way::Create(draft) => data.create_workspace_for(who, profile, draft).is_ok(),
        };
        if is_in {
            data.decline_invitations(who, &self.declined);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Email,
    Code,
    /// Someone answers in the browser.
    Google,
    Choose,
    Profile,
    Create,
}

pub struct SignIn {
    workspace: Entity<Workspace>,
    step: Step,
    email: Entity<InputState>,
    code: Entity<OtpState>,
    /// The code that was sent last.
    sent: Option<SignInCode>,
    /// The question that Google has not answered yet, only during that step.
    google: Option<GoogleRequest>,
    waiting: FocusHandle,
    problem: Option<SharedString>,
    google_problem: Option<GoogleProblem>,
    /// Something went well that nothing else shows.
    news: Option<SharedString>,
    /// Whose steps follow. They stay as they are until another address is
    /// proven.
    who: Option<Verified>,
    /// Whether Google proved it, which leaves no code to go back to.
    is_by_google: bool,
    choose: Option<Entity<Choose>>,
    profile: Option<Entity<ProfileForm>>,
    create: Option<Entity<NewWorkspace>>,
    /// Who someone new said they are.
    said: Option<Profile>,
    /// Counts the seconds until another code, while someone sees that.
    countdown: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<SignInEvent> for SignIn {}

impl Focusable for SignIn {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        let next = match self.step {
            Step::Email => None,
            Step::Code => Some(self.code.focus_handle(cx)),
            Step::Google => Some(self.waiting.clone()),
            Step::Choose => self.choose.as_ref().map(|it| it.focus_handle(cx)),
            Step::Profile => self.profile.as_ref().map(|it| it.focus_handle(cx)),
            Step::Create => self.create.as_ref().map(|it| it.focus_handle(cx)),
        };
        next.unwrap_or_else(|| self.email.focus_handle(cx))
    }
}

impl SignIn {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let known = SharedString::from(workspace.read(cx).account_email());
        let email = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("welcome.email_hint"))
                .default_value(known)
        });
        let code = cx.new(|cx| OtpState::new(CODE_DIGITS, window, cx));
        let subscriptions = [
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            cx.subscribe_in(&email, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.send(window, cx),
                InputEvent::Change => {
                    this.problem = None;
                    this.google_problem = None;
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe_in(&code, window, |this, _, event, window, cx| match event {
                OtpEvent::Complete => this.confirm(window, cx),
                OtpEvent::Change => {
                    this.problem = None;
                    cx.notify();
                }
                _ => {}
            }),
        ];
        Self {
            workspace,
            step: Step::Email,
            email,
            code,
            sent: None,
            google: None,
            waiting: cx.focus_handle(),
            problem: None,
            google_problem: None,
            news: None,
            who: None,
            is_by_google: false,
            choose: None,
            profile: None,
            create: None,
            said: None,
            countdown: None,
            _subscriptions: subscriptions,
        }
    }

    fn go(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.step = step;
        self.problem = None;
        self.google_problem = None;
        self.news = None;
        if step != Step::Google {
            self.google = None;
        }
        self.count_down(cx);
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    // The address

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.email.read(cx).value();
        let now = cx.background_executor().now();
        let data = self.workspace.read(cx);
        match data.request_code(&typed, self.sent.as_ref(), now) {
            Ok(code) => {
                if self.sent.as_ref() != Some(&code) {
                    self.clear_code(window, cx);
                }
                self.sent = Some(code);
                self.go(Step::Code, window, cx);
            }
            Err(problem) => {
                self.problem = Some(match problem {
                    SignInProblem::Offline => text("welcome.send_offline"),
                    SignInProblem::Failing => text("welcome.send_failing"),
                    _ => text("welcome.email_wrong"),
                });
                self.google_problem = None;
                self.focus_handle(cx).focus(window, cx);
                cx.notify();
            }
        }
    }

    // The code

    fn clear_code(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.code
            .update(cx, |code, cx| code.set_value("", window, cx));
    }

    fn wait(&self, cx: &App) -> u64 {
        let now = cx.background_executor().now();
        self.sent.as_ref().map_or(0, |code| code.wait(now))
    }

    fn count_down(&mut self, cx: &mut Context<Self>) {
        self.countdown = (self.step == Step::Code && self.wait(cx) > 0).then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(SECOND).await;
                    let left = this.update(cx, |this, cx| {
                        cx.notify();
                        this.wait(cx)
                    });
                    // An error means the screen closed.
                    if !matches!(left, Ok(1..)) {
                        return;
                    }
                }
            })
        });
    }

    fn send_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.sent.clone().filter(|_| self.wait(cx) == 0) else {
            return;
        };
        let now = cx.background_executor().now();
        let data = self.workspace.read(cx);
        self.problem = None;
        self.news = None;
        match data.request_code(last.email(), Some(&last), now) {
            Ok(code) => {
                self.news = Some(text_with("welcome.resent", "email", code.email()));
                self.sent = Some(code);
                self.clear_code(window, cx);
                self.count_down(cx);
            }
            Err(SignInProblem::Offline) => self.problem = Some(text("welcome.send_offline")),
            Err(_) => self.problem = Some(text("welcome.send_failing")),
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.code.read(cx).value().clone();
        let Some(code) = &mut self.sent else {
            return;
        };
        self.news = None;
        let problem = match self.workspace.read(cx).check_code(code, &typed) {
            Ok(who) => {
                self.is_by_google = false;
                self.find(&who, window, cx);
                return;
            }
            Err(problem) => problem,
        };
        // Whatever says nothing about the digits leaves them there.
        let is_used = matches!(
            problem,
            SignInProblem::Wrong { .. } | SignInProblem::Expired | SignInProblem::Void
        );
        if is_used {
            self.clear_code(window, cx);
        }
        self.problem = Some(match problem {
            SignInProblem::Short | SignInProblem::NotAnAddress => text("welcome.code_short"),
            SignInProblem::Offline => text("welcome.check_offline"),
            SignInProblem::Failing => text("welcome.check_failing"),
            SignInProblem::Expired => text("welcome.code_expired"),
            SignInProblem::Void => text("welcome.code_void"),
            SignInProblem::Wrong { left } => {
                text_count("welcome.code_wrong_one", "welcome.code_wrong", left.into())
            }
        });
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Takes a copied code, also from the middle of a sentence or with a space
    /// in it.
    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let copied = cx.read_from_clipboard().and_then(|it| it.text());
        let digits: String = copied
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        if digits.len() == CODE_DIGITS {
            self.code
                .update(cx, |code, cx| code.set_value(digits, window, cx));
            self.confirm(window, cx);
        } else {
            self.problem = Some(text("welcome.code_short"));
            self.news = None;
            cx.notify();
        }
    }

    // Google

    fn ask_google(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.workspace.read(cx).request_google() {
            Ok(request) => {
                self.google = Some(request);
                self.go(Step::Google, window, cx);
            }
            Err(problem) => {
                self.problem = None;
                self.google_problem = Some(problem);
                cx.notify();
            }
        }
    }

    /// Takes what came back from the browser, however late.
    fn hear_google(&mut self, answer: &GoogleAnswer, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self.google.as_ref();
        match self.workspace.read(cx).check_google(waiting, answer) {
            Ok(who) => {
                self.google = None;
                self.is_by_google = true;
                self.find(&who, window, cx);
            }
            Err(GoogleProblem::Unasked) => {}
            Err(problem) => {
                self.go(Step::Email, window, cx);
                self.google_problem = Some(problem);
            }
        }
    }

    // What the address leads to

    fn find(&mut self, who: &Verified, window: &mut Window, cx: &mut Context<Self>) {
        if self.who.as_ref().map(Verified::email) != Some(who.email()) {
            (self.choose, self.profile, self.create) = (None, None, None);
            self.said = None;
        }
        self.who = Some(who.clone());
        let found = self.workspace.read(cx).found_by(who);
        match (&found.workspaces[..], &found.invitations[..]) {
            ([only], []) => self.finish(Way::Open(only.id), cx),
            ([], []) => self.ask_profile(None, false, window, cx),
            (own, invitations) => {
                let only = match (own, invitations) {
                    ([], [only]) => Some(only.clone()),
                    _ => None,
                };
                if self.choose.is_none() {
                    let choose = cx.new(|cx| Choose::new(who, found, cx));
                    cx.subscribe_in(&choose, window, Self::follow_choice)
                        .detach();
                    self.choose = Some(choose);
                    // One invitation needs no list first.
                    if only.is_some() {
                        self.ask_profile(only, true, window, cx);
                        return;
                    }
                }
                self.go(Step::Choose, window, cx);
            }
        }
    }

    fn follow_choice(
        &mut self,
        choose: &Entity<Choose>,
        event: &ChooseEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = match event {
            ChooseEvent::Chosen(choice) => *choice,
            ChooseEvent::Back => {
                self.go(self.before_proof(), window, cx);
                return;
            }
        };
        let found = choose.read(cx).found();
        let is_known = !found.workspaces.is_empty();
        let invitation = match choice {
            Choice::Open(id) => {
                self.finish(Way::Open(id), cx);
                return;
            }
            Choice::Join(id) if is_known => {
                self.finish(Way::Join(id), cx);
                return;
            }
            Choice::Join(id) => found.invitations.iter().find(|it| it.id == id).cloned(),
            Choice::Create if is_known => {
                self.ask_workspace(window, cx);
                return;
            }
            Choice::Create => None,
        };
        self.ask_profile(invitation, true, window, cx);
    }

    fn ask_profile(
        &mut self,
        invitation: Option<Invitation>,
        has_choice: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = self.profile.clone().unwrap_or_else(|| {
            let form = cx.new(|cx| ProfileForm::new(has_choice, window, cx));
            cx.subscribe_in(&form, window, |this, form, event, window, cx| match event {
                ProfileEvent::Back => this.go_back(window, cx),
                ProfileEvent::Done(profile) => {
                    this.said = Some(profile.clone());
                    match form.read(cx).joins() {
                        Some(id) => this.finish(Way::Join(id), cx),
                        None => this.ask_workspace(window, cx),
                    }
                }
            })
            .detach();
            form
        });
        let name = self.who.as_ref().and_then(Verified::name);
        form.update(cx, |form, cx| {
            form.set_invitation(invitation, cx);
            if let Some(name) = name {
                form.suggest_name(name, window, cx);
            }
        });
        self.profile = Some(form);
        self.go(Step::Profile, window, cx);
    }

    fn ask_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.create.is_none() {
            let who = self.who.clone();
            let workspace = self.workspace.clone();
            let form = cx.new(|cx| NewWorkspace::new(workspace, who, window, cx));
            cx.subscribe_in(&form, window, |this, _, event, window, cx| match event {
                NewWorkspaceEvent::Cancelled => this.go_back(window, cx),
                NewWorkspaceEvent::Done(draft) => this.finish(Way::Create(draft.clone()), cx),
            })
            .detach();
            self.create = Some(form);
        }
        self.go(Step::Create, window, cx);
    }

    fn finish(&self, way: Way, cx: &mut Context<Self>) {
        let Some(who) = self.who.clone() else {
            return;
        };
        let declined = self.choose.as_ref();
        cx.emit(SignInEvent::Done(Arrival {
            who,
            declined: declined.map_or_default(|it| it.read(cx).declined().to_vec()),
            profile: self.said.clone(),
            way,
        }));
    }

    /// Where someone goes back to from the first step behind the proof.
    fn before_proof(&self) -> Step {
        if self.is_by_google {
            Step::Email
        } else {
            Step::Code
        }
    }

    /// One step back. Whatever was typed stays for coming here again.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = if self.choose.is_some() {
            Step::Choose
        } else {
            self.before_proof()
        };
        let step = match self.step {
            Step::Email => return,
            Step::Code | Step::Google => Step::Email,
            Step::Choose => self.before_proof(),
            Step::Create if self.said.is_some() => Step::Profile,
            Step::Profile | Step::Create => before,
        };
        self.go(step, window, cx);
    }

    // On screen

    fn render_email(&self, cx: &mut Context<Self>) -> AnyElement {
        let problem = self.problem.clone().map(|words| complaint(words, cx));
        let next = Button::new("send-code")
            .primary()
            .large()
            .label(text("welcome.go_on"))
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        card(cx)
            .child(letter_tile(APP_NAME.chars().take(1).collect(), 3., cx).type_heading())
            .child(heading(
                text_with("welcome.title", "app", APP_NAME),
                text("welcome.hint"),
                cx,
            ))
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Input::new(&self.email)
                            .large()
                            .aria_label(text("welcome.email")),
                    )
                    .children(problem),
            )
            .child(ways(None, Some(next.into_any_element())))
            .child(self.render_google(cx))
            .into_any_element()
    }

    /// The other way to prove an address.
    fn render_google(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let line = || div().flex_1().h_px().bg(theme.border);
        let divider = h_flex()
            .gap_3()
            .type_meta()
            .text_color(theme.muted_foreground)
            .child(line())
            .child(text("welcome.or"))
            .child(line());
        let words = self.google_problem.map(|problem| match problem {
            GoogleProblem::Offline => complaint(text("welcome.google_offline"), cx),
            GoogleProblem::Failing => complaint(text("welcome.google_failing"), cx),
            // It was their own choice, so nothing is wrong.
            GoogleProblem::Cancelled => news(text("welcome.google_cancelled"), cx),
            GoogleProblem::Failed | GoogleProblem::Unasked => {
                complaint(text("welcome.google_failed"), cx)
            }
        });
        let button = Button::new("ask-google")
            .outline()
            .large()
            .w_full()
            .accessibility_label(text("welcome.google"))
            .child(
                h_flex()
                    .gap_2p5()
                    .child(GoogleMark::new(1.25))
                    .child(text("welcome.google")),
            )
            .on_click(cx.listener(|this, _, window, cx| this.ask_google(window, cx)));
        v_flex()
            .gap_6()
            .child(divider)
            .child(v_flex().gap_2().child(button).children(words))
    }

    fn render_browser(&self, cx: &mut Context<Self>) -> AnyElement {
        let cancel = Button::new("leave-google")
            .ghost()
            .large()
            .label(text("welcome.cancel"))
            .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)));
        let [title, hint] = ["welcome.google_title", "welcome.google_hint"].map(text);
        card(cx)
            .id("google")
            .test_support()
            .track_focus(&self.waiting)
            .role(Role::Group)
            .aria_label(format!("{title}. {hint}"))
            .child(letter_tile(APP_NAME.chars().take(1).collect(), 3., cx).type_heading())
            .child(heading(title, hint, cx))
            .child(ways(Some(cancel.into_any_element()), None))
            .into_any_element()
    }

    fn render_code(&self, cx: &mut Context<Self>) -> AnyElement {
        let problem = self.problem.clone().map(|words| complaint(words, cx));
        let news = self.news.clone().map(|words| news(words, cx));
        let email = self.sent.as_ref().map_or_default(|it| it.email().clone());
        let wait = self.wait(cx);
        let again = Button::new("send-again")
            .ghost()
            .disabled(wait > 0)
            .label(if wait > 0 {
                text_count("welcome.resend_in_one", "welcome.resend_in", wait)
            } else {
                text("welcome.resend")
            })
            // It has to be read while it waits.
            .when(wait > 0, |button| {
                button.text_color(cx.theme().muted_foreground)
            })
            // Its words stand where those above begin.
            .ml(rems(-0.625))
            .on_click(cx.listener(|this, _, window, cx| this.send_again(window, cx)));
        let back = Button::new("other-email")
            .ghost()
            .large()
            .label(text("welcome.other_email"))
            .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)));
        let next = Button::new("confirm-code")
            .primary()
            .large()
            .label(text("welcome.go_on"))
            .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)));
        let field = div()
            .id("code")
            .test_support()
            .key_context(CODE_CONTEXT)
            // The field of the kit has the keyboard, but no name and no place in
            // the order of Tab.
            .track_focus(&self.code.focus_handle(cx).tab_stop(true))
            .role(Role::TextInput)
            .aria_label(text("welcome.code"))
            .aria_value(self.code.read(cx).value().clone())
            .on_action(cx.listener(|this, _: &OpenEntry, window, cx| this.confirm(window, cx)))
            .on_action(cx.listener(|this, _: &PasteCode, window, cx| this.paste(window, cx)))
            // The way back would find this same field again. It is the first, so
            // the one before it is the last.
            .on_action(|_: &LeaveCode, window, cx| {
                window.blur(cx);
                window.focus_prev(cx);
            })
            .child(OtpInput::new(&self.code).large());
        card(cx)
            .child(letter_tile(APP_NAME.chars().take(1).collect(), 3., cx).type_heading())
            .child(heading(
                text("welcome.code_title"),
                text_with("welcome.code_hint", "email", &email),
                cx,
            ))
            .child(
                v_flex()
                    .items_start()
                    .gap_2()
                    .child(h_flex().child(field))
                    .children(problem)
                    .children(news)
                    .child(again),
            )
            .child(ways(
                Some(back.into_any_element()),
                Some(next.into_any_element()),
            ))
            .into_any_element()
    }
}

impl Render for SignIn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = match self.step {
            Step::Email => Some(self.render_email(cx)),
            Step::Code => Some(self.render_code(cx)),
            Step::Google => Some(self.render_browser(cx)),
            Step::Choose => self.choose.clone().map(IntoElement::into_any_element),
            Step::Profile => self.profile.clone().map(IntoElement::into_any_element),
            Step::Create => self.create.clone().map(IntoElement::into_any_element),
        };
        v_flex()
            .id("sign-in")
            .test_support()
            .key_context("SignIn")
            .on_action(cx.listener(|this, _: &CloseEntry, window, cx| {
                this.go_back(window, cx);
            }))
            .items_center()
            .gap_5()
            .max_w_full()
            .children(step)
            .child(self.render_demo(cx))
    }
}
