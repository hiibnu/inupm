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
use inupm_domain::{Invitation, InviteId, Look, NameProblem, Picture, Profile};
use inupm_settings::{PhotoChosen, PhotoPicker, random_look, remove_photo_button, shuffle_look};
use inupm_ui::{
    FIGURE_HEIGHT, FIGURE_WIDTH, Figure, PersonToken, TypeScale, app_tokens, text, text_with,
};

use super::{card, choose::invited_words, complaint, heading, ways};

/// Of the figure, in rem.
const HEIGHT: f32 = 5.5;
const WIDTH: f32 = HEIGHT * FIGURE_WIDTH / FIGURE_HEIGHT;

pub enum ProfileEvent {
    /// The name was checked.
    Done(Profile),
    Back,
}

pub struct ProfileForm {
    name: Entity<InputState>,
    look: Look,
    photo: Option<Picture>,
    picker: Entity<PhotoPicker>,
    /// What someone joins with it, unless they make a workspace.
    invitation: Option<Invitation>,
    /// Whether there was something else to choose.
    has_choice: bool,
    problem: Option<NameProblem>,
    /// A server keeps no look and no photo yet.
    is_plain: bool,
    is_waiting: bool,
    /// Why it did not go on.
    failure: Option<SharedString>,
    _changes: [Subscription; 3],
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
        let picker = cx.new(|_| PhotoPicker::default());
        let typed = cx.subscribe(&name, |this, _, event, cx| match event {
            InputEvent::PressEnter { .. } => this.go_on(cx),
            InputEvent::Change => {
                this.problem = None;
                this.failure = None;
                cx.notify();
            }
            _ => {}
        });
        let changes = [
            typed,
            cx.observe(&picker, |_, _, cx| cx.notify()),
            cx.subscribe(&picker, |this, _, PhotoChosen(photo), cx| {
                this.photo = Some(photo.clone());
                cx.notify();
            }),
        ];
        Self {
            name,
            look: random_look(),
            photo: None,
            picker,
            invitation: None,
            has_choice,
            problem: None,
            is_plain: false,
            is_waiting: false,
            failure: None,
            _changes: changes,
        }
    }

    /// Asks for nothing but the name.
    pub fn plain(mut self) -> Self {
        self.is_plain = true;
        self
    }

    pub fn set_waiting(&mut self, is_waiting: bool, cx: &mut Context<Self>) {
        self.is_waiting = is_waiting;
        cx.notify();
    }

    pub fn fail(&mut self, words: Option<SharedString>, cx: &mut Context<Self>) {
        self.is_waiting = false;
        self.failure = words;
        cx.notify();
    }

    pub fn set_invitation(&mut self, invitation: Option<Invitation>, cx: &mut Context<Self>) {
        self.invitation = invitation;
        cx.notify();
    }

    /// Fills in a name while there is none, selected so that typing replaces it.
    pub fn suggest_name(&self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |field, cx| {
            if field.value().trim().is_empty() {
                field.set_value(name.to_owned(), window, cx);
                field.select_all(window, cx);
            }
        });
    }

    pub fn joins(&self) -> Option<InviteId> {
        self.invitation.as_ref().map(|it| it.id)
    }

    fn profile(&self, cx: &App) -> Profile {
        Profile {
            name: self.name.read(cx).value().into(),
            look: self.look,
            photo: self.photo.clone(),
        }
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.is_waiting {
            return;
        }
        self.failure = None;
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
            .gap_5()
            .child(
                div()
                    .id("your-look")
                    .role(Role::Image)
                    .aria_label(text("welcome.look"))
                    .child(Figure::new(self.look, HEIGHT)),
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

impl ProfileForm {
    fn render_photo(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let remove = self.photo.is_some().then(|| {
            remove_photo_button().on_click(cx.listener(|this, _, window, cx| {
                this.photo = None;
                this.picker.update(cx, PhotoPicker::clear);
                // The button is gone.
                window.focus_prev(cx);
                cx.notify();
            }))
        });
        let (label, change) = if self.photo.is_some() {
            ("photo.yours", "photo.change")
        } else {
            ("photo.none", "photo.add")
        };
        let controls = PhotoPicker::controls(&self.picker, change, Some("photo.hint"), remove, cx);
        h_flex()
            .gap_5()
            .child(
                // As wide as the figure above it.
                h_flex().w(rems(WIDTH)).justify_center().child(
                    div()
                        .id("your-photo")
                        .test_support()
                        .role(Role::Image)
                        .aria_label(text(label))
                        .child(PersonToken::newcomer(self.look, self.photo.as_ref())),
                ),
            )
            .child(controls.flex_1().min_w_0())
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
                text(if self.is_plain {
                    "welcome.person_plain"
                } else {
                    "welcome.person_about"
                }),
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
        let failure = self.failure.clone().map(|words| complaint(words, cx));
        let problem = problem.or(failure);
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
            .loading(self.is_waiting)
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
            .children((!self.is_plain).then(|| {
                PhotoPicker::drop_on(
                    &self.picker,
                    v_flex()
                        .px_5()
                        .py_4()
                        .gap_4()
                        .rounded(rems(1.25))
                        .bg(app_tokens(cx).own_message)
                        .child(self.render_look(cx))
                        .child(self.render_photo(cx)),
                    cx,
                )
            }))
            .child(ways(
                Some(back.into_any_element()),
                Some(next.into_any_element()),
            ))
    }
}
