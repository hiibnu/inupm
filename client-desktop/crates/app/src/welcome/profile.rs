//! The name and the look of someone new.

use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt, Window,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div, rems,
};
use inupm_domain::{Invitation, InviteId, Look, NameProblem, Profile};
use inupm_settings::{random_look, shuffle_look};
use inupm_ui::{Figure, TypeScale, app_tokens, text, text_with};

use super::{card, choose::invited_words, complaint, heading, ways};

pub enum ProfileEvent {
    /// The name was checked.
    Done(Profile),
    Back,
}

pub struct ProfileForm {
    name: Entity<InputState>,
    look: Look,
    /// What someone joins with it, unless they make a workspace.
    invitation: Option<Invitation>,
    /// Whether there was something else to choose.
    has_choice: bool,
    problem: Option<NameProblem>,
    _changes: Subscription,
}

impl EventEmitter<ProfileEvent> for ProfileForm {}

impl Focusable for ProfileForm {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl ProfileForm {
    pub fn new(has_choice: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name =
            cx.new(|cx| InputState::new(window, cx).placeholder(text("welcome.person_hint")));
        let changes = cx.subscribe(&name, |this, _, event, cx| match event {
            InputEvent::PressEnter { .. } => this.go_on(cx),
            InputEvent::Change => {
                this.problem = None;
                cx.notify();
            }
            _ => {}
        });
        Self {
            name,
            look: random_look(),
            invitation: None,
            has_choice,
            problem: None,
            _changes: changes,
        }
    }

    pub fn set_invitation(&mut self, invitation: Option<Invitation>, cx: &mut Context<Self>) {
        self.invitation = invitation;
        cx.notify();
    }

    pub fn joins(&self) -> Option<InviteId> {
        self.invitation.as_ref().map(|it| it.id)
    }

    fn profile(&self, cx: &App) -> Profile {
        Profile {
            name: self.name.read(cx).value().into(),
            look: self.look,
        }
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        let profile = self.profile(cx);
        match profile.check_name() {
            Ok(_) => cx.emit(ProfileEvent::Done(profile)),
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    fn render_look(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let shuffle = shuffle_look(move |look, _, cx| {
            // An error means the form closed.
            _ = this.update(cx, |this, cx| {
                this.look = look;
                cx.notify();
            });
        });
        h_flex()
            .px_5()
            .py_3()
            .gap_5()
            .rounded(rems(1.25))
            .bg(app_tokens(cx).own_message)
            .child(
                div()
                    .id("your-look")
                    .role(Role::Image)
                    .aria_label(text("welcome.look"))
                    .child(Figure::new(self.look, 5.5)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_3()
                    .child(div().type_row().child(text("welcome.look")))
                    .child(shuffle),
            )
    }
}

impl Render for ProfileForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let invitation = self.invitation.as_ref();
        let (title, hint, next): (_, SharedString, _) = match invitation {
            Some(invitation) => (
                text_with("welcome.join_title", "name", &invitation.workspace),
                invited_words(invitation),
                "welcome.join",
            ),
            None => (
                text("welcome.person_title"),
                text("welcome.person_about"),
                "welcome.go_on",
            ),
        };
        let problem = self.problem.map(|problem| {
            let words = match problem {
                NameProblem::TooLong => "welcome.person_long",
                _ => "welcome.person_missing",
            };
            complaint(text(words), cx)
        });
        let back = Button::new("leave-profile")
            .ghost()
            .large()
            .label(text(if self.has_choice {
                "welcome.other_ways"
            } else {
                "welcome.back"
            }))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ProfileEvent::Back)));
        let next = Button::new("finish-profile")
            .primary()
            .large()
            .label(text(next))
            .on_click(cx.listener(|this, _, window, cx| {
                this.go_on(cx);
                if this.problem.is_some() {
                    this.focus_handle(cx).focus(window, cx);
                }
            }));
        card(cx)
            .id("your-profile")
            .test_support()
            .child(heading(title, hint, cx))
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .type_meta()
                            .text_color(cx.theme().muted_foreground)
                            .child(text("welcome.person")),
                    )
                    .child(
                        Input::new(&self.name)
                            .large()
                            .aria_label(text("welcome.person")),
                    )
                    .children(problem),
            )
            .child(self.render_look(cx))
            .child(ways(
                Some(back.into_any_element()),
                Some(next.into_any_element()),
            ))
    }
}
