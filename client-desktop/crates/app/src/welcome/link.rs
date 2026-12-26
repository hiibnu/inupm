//! Coming in with a link that someone sent. Only a server has any.

use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, TestSupportExt, Window,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    rems,
};
use inupm_domain::Invitation;
use inupm_protocol::Secret;
use inupm_ui::{TypeScale, text, text_with};

use super::{card, choose::invited_words, complaint, enter_words, heading, initial, ways};
use crate::{
    pages::CloseEntry,
    remote::{LinkProblem, Remote},
};

pub enum PasteLinkEvent {
    Back,
    /// Someone saw where the link leads, and wants to go there.
    Join(Secret, Invitation),
}

pub struct PasteLink {
    remote: Entity<Remote>,
    field: Entity<InputState>,
    problem: Option<SharedString>,
    found: Option<(Secret, Invitation)>,
    looking: Option<Task<()>>,
    is_joining: bool,
    _typed: Subscription,
}

impl EventEmitter<PasteLinkEvent> for PasteLink {}

impl Focusable for PasteLink {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl PasteLink {
    pub fn new(remote: Entity<Remote>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field =
            cx.new(|cx| InputState::new(window, cx).placeholder(text("welcome.link_field")));
        let typed = cx.subscribe(&field, |this, _, event, cx| match event {
            InputEvent::PressEnter { .. } => this.go_on(cx),
            // Another link leads somewhere else.
            InputEvent::Change if !this.is_joining => {
                this.problem = None;
                this.found = None;
                this.looking = None;
                cx.notify();
            }
            _ => {}
        });
        Self {
            remote,
            field,
            problem: None,
            found: None,
            looking: None,
            is_joining: false,
            _typed: typed,
        }
    }

    /// Joining goes on somewhere else, or ended.
    pub fn set_joining(&mut self, is_joining: bool, cx: &mut Context<Self>) {
        self.is_joining = is_joining;
        cx.notify();
    }

    pub fn fail(&mut self, words: SharedString, cx: &mut Context<Self>) {
        self.is_joining = false;
        self.problem = Some(words);
        cx.notify();
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.looking.is_some() || self.is_joining {
            return;
        }
        self.problem = None;
        cx.notify();
        if let Some((token, invitation)) = &self.found {
            cx.emit(PasteLinkEvent::Join(*token, invitation.clone()));
            return;
        }
        let typed = self.field.read(cx).value();
        let token = match self.remote.read(cx).read_link(&typed) {
            Ok(token) => token,
            Err(problem) => {
                self.problem = Some(text(match problem {
                    LinkProblem::NoLink => "welcome.link_wrong",
                    LinkProblem::Elsewhere => "welcome.link_elsewhere",
                }));
                return;
            }
        };
        let asked = self.remote.update(cx, |remote, cx| remote.look(token, cx));
        self.looking = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            // An error means that the form closed.
            _ = this.update(cx, |this, cx| {
                this.looking = None;
                match answer {
                    Ok(invitation) => this.found = Some((token, invitation)),
                    Err(failure) => this.problem = Some(enter_words(failure)),
                }
                cx.notify();
            });
        }));
    }

    /// Stops what goes on, or else leaves.
    fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.looking.take().is_none() {
            self.is_joining = false;
            cx.emit(PasteLinkEvent::Back);
        }
        cx.notify();
    }
}

impl Render for PasteLink {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.problem.clone().map(|words| complaint(words, cx));
        let theme = cx.theme();
        let found = self.found.as_ref().map(|(_, invitation)| {
            let name = &invitation.workspace;
            let title = text_with("welcome.join_title", "name", name);
            let words = invited_words(invitation);
            h_flex()
                .id("found-invitation")
                .test_support()
                .role(Role::Status)
                .aria_label(format!("{title}. {words}"))
                .items_start()
                .p_4()
                .gap_3()
                .rounded(rems(1.))
                .bg(theme.muted)
                .child(initial(name, 2.625, cx).type_heading())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(gpui_kit::div().type_row().child(title))
                        .child(
                            gpui_kit::div()
                                .type_meta()
                                .text_color(theme.muted_foreground)
                                .child(words),
                        ),
                )
        });
        let next = if self.found.is_some() {
            "welcome.join"
        } else {
            "welcome.link_look"
        };
        let is_waiting = self.looking.is_some() || self.is_joining;
        let back = Button::new("leave-link")
            .ghost()
            .large()
            .label(text(if is_waiting {
                "welcome.cancel"
            } else {
                "welcome.back"
            }))
            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)));
        let next = Button::new("follow-link")
            .primary()
            .large()
            .loading(is_waiting)
            .label(text(next))
            .on_click(cx.listener(|this, _, _, cx| this.go_on(cx)));
        v_flex()
            .id("paste-invitation")
            .test_support()
            .key_context("SignIn")
            .on_action(cx.listener(|this, _: &CloseEntry, _, cx| this.go_back(cx)))
            .child(
                card(cx)
                    .child(heading(
                        text("welcome.link_title"),
                        text("welcome.link_hint"),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                Input::new(&self.field)
                                    .large()
                                    .aria_label(text("welcome.link_field")),
                            )
                            .children(problem),
                    )
                    .children(found)
                    .child(ways(
                        Some(back.into_any_element()),
                        Some(next.into_any_element()),
                    )),
            )
    }
}
