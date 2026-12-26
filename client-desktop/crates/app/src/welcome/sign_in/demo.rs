//! The quiet note below the card. It says what is only pretended, and helps to
//! try every way in. All of it goes when there is a server.

use gpui_kit::{
    App, Context, Div, Focusable, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div, rems,
};
use inupm_domain::{Connection, GoogleReply, GoogleRequest, mock, mock::Example};
use inupm_ui::{TypeScale, text, text_with_all};

use super::{SignIn, Step};

impl SignIn {
    pub(super) fn render_demo(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_joining = || {
            let form = self.profile.as_ref();
            form.is_some_and(|form| form.read(cx).joins().is_some())
        };
        let words = match self.step {
            Step::Email => "welcome.demo_email",
            Step::Code => "welcome.demo_code",
            Step::Google => "welcome.demo_google",
            Step::Profile if is_joining() => "welcome.demo_join",
            _ => "welcome.demo_hint",
        };
        let cut = match self.workspace.read(cx).connection() {
            Connection::Online | Connection::Ended => None,
            Connection::Offline => Some("settings.connection_offline"),
            Connection::Failing => Some("settings.connection_failing"),
        };
        let examples = match &self.google {
            Some(request) => Some(self.render_answers(request, cx)),
            None => (self.step == Step::Email).then(|| self.render_addresses(cx)),
        };
        v_flex()
            .id("demo-note")
            .test_support()
            .role(Role::Note)
            .w(rems(29.))
            .max_w_full()
            .px_8()
            .gap_2()
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .child(div().child(text(words)))
            .children(cut.map(|state| Self::render_connection(state, cx)))
            .children(examples)
    }

    /// The settings that cut the connection are out of reach here.
    fn render_connection(state: &str, cx: &mut Context<Self>) -> Div {
        h_flex()
            .gap_3()
            .flex_wrap()
            .child(format!("{}: {}", text("settings.connection"), text(state)))
            .child(
                Button::new("connect-again")
                    .outline()
                    .label(text("welcome.demo_connect"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.problem = None;
                        this.google_problem = None;
                        this.workspace.update(cx, |workspace, cx| {
                            workspace.set_connection(Connection::Online);
                            cx.notify();
                        });
                        this.focus_handle(cx).focus(window, cx);
                        cx.notify();
                    })),
            )
    }

    fn render_addresses(&self, cx: &mut Context<Self>) -> Div {
        let examples = mock::examples(self.workspace.read(cx));
        let rows = examples.into_iter().map(|(example, email)| {
            let (id, state) = match example {
                Example::Registered => ("try-registered", "welcome.demo_registered"),
                Example::Invited => ("try-invited", "welcome.demo_invited"),
                Example::New => ("try-new", "welcome.demo_new"),
            };
            let (email, state) = (SharedString::from(email), text(state));
            let label = [("email", &*email), ("state", &*state)];
            let label = text_with_all("welcome.demo_try", &label);
            row(id, label, email.clone(), state, cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.try_address(email.clone(), window, cx);
                },
            ))
        });
        // The words in the buttons line up with those above.
        v_flex().mx(rems(-0.75)).children(rows)
    }

    /// What the browser could bring back.
    fn render_answers(&self, request: &GoogleRequest, cx: &mut Context<Self>) -> Div {
        let examples = mock::examples(self.workspace.read(cx));
        let accounts = examples.into_iter().map(|(example, email)| {
            let (id, state) = match example {
                Example::Registered => ("google-registered", "welcome.demo_registered"),
                Example::Invited => ("google-invited", "welcome.demo_invited"),
                Example::New => ("google-new", "welcome.demo_new"),
            };
            let state = text(state);
            let label = [("email", &*email), ("state", &*state)];
            let label = text_with_all("welcome.demo_google_try", &label);
            let reply = mock::google_account(example, email.clone());
            (id, label, SharedString::from(email), state, reply)
        });
        let cancelled = text("welcome.demo_google_cancel");
        let cancelled = (
            "google-cancelled",
            cancelled.clone(),
            cancelled,
            SharedString::default(),
            GoogleReply::Cancelled,
        );
        let rows = accounts.chain([cancelled]);
        let rows = rows.map(|(id, label, words, state, reply)| {
            let answer = request.answer(reply);
            row(id, label, words, state, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.hear_google(&answer, window, cx);
            }))
        });
        v_flex().mx(rems(-0.75)).children(rows)
    }

    fn try_address(&mut self, email: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.email
            .update(cx, |field, cx| field.set_value(email, window, cx));
        self.send(window, cx);
    }
}

/// Something to try, and what it stands for.
fn row(
    id: &'static str,
    label: SharedString,
    words: SharedString,
    state: SharedString,
    cx: &App,
) -> Button {
    let (ink, muted) = (cx.theme().foreground, cx.theme().muted_foreground);
    Button::new(id)
        .ghost()
        .w_full()
        .px_3()
        .accessibility_label(label)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .justify_between()
                .gap_3()
                .type_meta()
                .child(div().min_w_0().truncate().text_color(ink).child(words))
                .child(
                    h_flex()
                        .flex_none()
                        .gap_2()
                        .text_color(muted)
                        .child(state)
                        .child(Icon::new(IconName::ChevronRight).xsmall()),
                ),
        )
}
