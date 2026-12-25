//! An address, then a code. There is no password, and any six digits do.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt, Window,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState, OtpEvent, OtpInput, OtpState},
        v_flex,
    },
    div,
};
use inupm_domain::Workspace;
use inupm_ui::{TypeScale, text, text_with};

use super::{card, complaint, heading, letter_tile, ways};
use crate::{APP_NAME, pages::CloseEntry};

/// Digits of a code.
const DIGITS: usize = 6;

pub enum SignInEvent {
    /// Someone typed an address and a code.
    Done(SharedString),
}

pub struct SignIn {
    email: Entity<InputState>,
    code: Entity<OtpState>,
    /// The address that the code would have gone to.
    sent_to: Option<SharedString>,
    problem: Option<&'static str>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<SignInEvent> for SignIn {}

impl Focusable for SignIn {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.sent_to.is_some() {
            self.code.focus_handle(cx)
        } else {
            self.email.focus_handle(cx)
        }
    }
}

impl SignIn {
    pub fn new(known: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let email = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("welcome.email_hint"))
                .default_value(known)
        });
        let code = cx.new(|cx| OtpState::new(DIGITS, window, cx));
        let subscriptions = [
            cx.subscribe_in(&email, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.send(window, cx),
                InputEvent::Change => {
                    this.problem = None;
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
            email,
            code,
            sent_to: None,
            problem: None,
            _subscriptions: subscriptions,
        }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.email.read(cx).value();
        if Workspace::is_email(&typed) {
            self.sent_to = Some(typed.trim().to_owned().into());
            self.problem = None;
        } else {
            self.problem = Some("welcome.email_wrong");
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_whole = self.code.read(cx).value().chars().count() == DIGITS;
        if let Some(email) = self.sent_to.clone().filter(|_| is_whole) {
            cx.emit(SignInEvent::Done(email));
            return;
        }
        self.problem = Some("welcome.code_short");
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sent_to.take().is_none() {
            return;
        }
        self.problem = None;
        self.code
            .update(cx, |code, cx| code.set_value("", window, cx));
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn render_email(&self, cx: &mut Context<Self>) -> AnyElement {
        let problem = self.problem.map(|words| complaint(text(words), cx));
        let next = Button::new("send-code")
            .primary()
            .large()
            .label(text("welcome.go_on"))
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        v_flex()
            .gap_6()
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
            .child(ways(None, next.into_any_element()))
            .into_any_element()
    }

    fn render_code(&self, email: &str, cx: &mut Context<Self>) -> AnyElement {
        let problem = self.problem.map(|words| complaint(text(words), cx));
        let back = Button::new("other-email")
            .ghost()
            .large()
            .label(text("welcome.other_email"))
            .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)));
        let next = Button::new("confirm-code")
            .primary()
            .large()
            .label(text("welcome.sign_in"))
            .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)));
        v_flex()
            .gap_6()
            .child(heading(
                text("welcome.code_title"),
                text_with("welcome.code_hint", "email", email),
                cx,
            ))
            .child(
                v_flex()
                    .gap_2()
                    .child(h_flex().child(OtpInput::new(&self.code).large()))
                    .children(problem),
            )
            .child(ways(Some(back.into_any_element()), next.into_any_element()))
            .into_any_element()
    }
}

impl Render for SignIn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = match self.sent_to.clone() {
            Some(email) => self.render_code(&email, cx),
            None => self.render_email(cx),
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
            .child(
                card(cx)
                    .child(letter_tile(APP_NAME.chars().take(1).collect(), 3., cx).type_heading())
                    .child(step),
            )
            .child(
                div()
                    .max_w(gpui_kit::rems(27.))
                    .text_center()
                    .type_meta()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("welcome.mock")),
            )
    }
}
