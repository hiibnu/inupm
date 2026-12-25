//! A new workspace in three steps: its name, who comes along, and where people
//! begin.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt, Window,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{NameProblem, Verified, Workspace, WorkspaceDraft, WorkspaceProblem};
use inupm_ui::{TypeScale, text, text_with_all};

use super::{card, complaint, heading, ways};
use crate::{members::invite_problem, pages::CloseEntry};

pub enum NewWorkspaceEvent {
    Cancelled,
    /// Everything is there and was checked.
    Done(WorkspaceDraft),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Name,
    People,
    Places,
}

impl Step {
    const ALL: [Self; 3] = [Self::Name, Self::People, Self::Places];

    fn number(self) -> usize {
        match self {
            Self::Name => 1,
            Self::People => 2,
            Self::Places => 3,
        }
    }
}

pub struct NewWorkspace {
    workspace: Entity<Workspace>,
    /// Who makes it, unless that is the current member.
    who: Option<Verified>,
    step: Step,
    name: Entity<InputState>,
    emails: Entity<TextareaState>,
    channel: Entity<InputState>,
    project: Entity<InputState>,
    problem: Option<WorkspaceProblem>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<NewWorkspaceEvent> for NewWorkspace {}

impl Focusable for NewWorkspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match (self.step, &self.problem) {
            (Step::Name, _) => self.name.focus_handle(cx),
            (Step::People, _) => self.emails.focus_handle(cx),
            (Step::Places, Some(WorkspaceProblem::Project(_))) => self.project.focus_handle(cx),
            (Step::Places, _) => self.channel.focus_handle(cx),
        }
    }
}

impl NewWorkspace {
    pub fn new(
        workspace: Entity<Workspace>,
        who: Option<Verified>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |hint: &str, value: SharedString| {
            let hint = text(hint);
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let name = field("welcome.name_hint", SharedString::default());
        let channel = field("channel.name_hint", text("welcome.first_channel"));
        let project = field("welcome.project_hint", SharedString::default());
        let emails = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 6)
                .placeholder(text("member.emails_hint"))
        });
        let fields = [&name, &channel, &project];
        let subscriptions = fields.map(|field| {
            cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.go_on(window, cx),
                InputEvent::Change => {
                    this.problem = None;
                    cx.notify();
                }
                _ => {}
            })
        });
        Self {
            workspace,
            who,
            step: Step::Name,
            name,
            emails,
            channel,
            project,
            problem: None,
            _subscriptions: subscriptions.into(),
        }
    }

    fn draft(&self, cx: &App) -> WorkspaceDraft {
        WorkspaceDraft {
            name: self.name.read(cx).value().into(),
            emails: self.emails.read(cx).value().into(),
            channel: self.channel.read(cx).value().into(),
            project: self.project.read(cx).value().into(),
        }
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        let data = self.workspace.read(cx);
        let checked = match self.step {
            Step::Name => draft.check_name().map(|_| Some(Step::People)),
            Step::People => data
                .check_first_invites(&draft, self.who.as_ref())
                .map(|()| Some(Step::Places)),
            Step::Places => draft.check_places().map(|()| None),
        };
        match checked {
            Ok(Some(next)) => {
                self.step = next;
                self.problem = None;
            }
            Ok(None) => {
                cx.emit(NewWorkspaceEvent::Done(draft));
                return;
            }
            Err(problem) => self.problem = Some(problem),
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// One step back, or away from the first.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.step = match self.step {
            Step::Name => {
                cx.emit(NewWorkspaceEvent::Cancelled);
                return;
            }
            Step::People => Step::Name,
            Step::Places => Step::People,
        };
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn problem_words(&self) -> Option<SharedString> {
        Some(match self.problem.as_ref()? {
            WorkspaceProblem::Founder(_) => text("welcome.person_missing"),
            WorkspaceProblem::Name(NameProblem::TooLong) => text("welcome.name_long"),
            WorkspaceProblem::Name(_) => text("welcome.name_missing"),
            WorkspaceProblem::Emails(problem) => invite_problem(problem),
            WorkspaceProblem::Channel(_) => text("channel.name_missing"),
            WorkspaceProblem::Project(NameProblem::TooLong) => text("welcome.project_long"),
            WorkspaceProblem::Project(_) => text("welcome.project_missing"),
        })
    }

    fn render_fields(&self, cx: &App) -> AnyElement {
        let problem = self.problem_words().map(|words| complaint(words, cx));
        let is_project = matches!(self.problem, Some(WorkspaceProblem::Project(_)));
        let labelled = |label: &str, field: &Entity<InputState>| {
            v_flex()
                .gap_1p5()
                .child(
                    div()
                        .type_meta()
                        .text_color(cx.theme().muted_foreground)
                        .child(text(label)),
                )
                .child(Input::new(field).large().aria_label(text(label)))
        };
        let fields = v_flex().gap_1p5();
        match self.step {
            Step::Name => fields
                .child(
                    Input::new(&self.name)
                        .large()
                        .aria_label(text("welcome.name")),
                )
                .children(problem),
            Step::People => fields
                .child(Textarea::new(&self.emails).aria_label(text("member.emails")))
                .children(problem),
            Step::Places => {
                let (channel, project) = if is_project {
                    (None, problem)
                } else {
                    (problem, None)
                };
                fields
                    .gap_4()
                    .child(labelled("welcome.channel", &self.channel).children(channel))
                    .child(labelled("welcome.project", &self.project).children(project))
            }
        }
        .into_any_element()
    }
}

/// Which of the three steps this is.
fn progress(step: Step, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (done, open) = (theme.link, theme.border);
    let (number, all) = (step.number(), Step::ALL.len());
    let words = [("step", &*number.to_string()), ("all", &all.to_string())];
    let words = text_with_all("welcome.step", &words);
    h_flex()
        .gap_3()
        .child(h_flex().gap_1p5().children(Step::ALL.map(|it| {
            div()
                .w(rems(1.5))
                .h(rems(0.25))
                .rounded_full()
                .bg(open)
                .when(it.number() <= number, |line| line.bg(done))
        })))
        .child(
            div()
                .type_meta()
                .tabular()
                .text_color(theme.muted_foreground)
                .child(words),
        )
}

impl Render for NewWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [title, hint, next, back] = match self.step {
            Step::Name => ["name_title", "name_hint_long", "go_on", "cancel"],
            Step::People => ["people_title", "people_hint", "go_on", "back"],
            Step::Places => ["places_title", "places_hint", "create", "back"],
        }
        .map(|key| text(&format!("welcome.{key}")));
        // On the way in there is a step before the first.
        let back = if self.who.is_some() {
            text("welcome.back")
        } else {
            back
        };
        let back = Button::new("step-back")
            .ghost()
            .large()
            .label(back)
            .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)));
        let next = Button::new("step-on")
            .primary()
            .large()
            .label(next)
            .on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx)));
        v_flex()
            .id("new-workspace")
            .test_support()
            .key_context("SignIn")
            .on_action(cx.listener(|this, _: &CloseEntry, window, cx| {
                this.go_back(window, cx);
            }))
            .child(
                card(cx)
                    .child(progress(self.step, cx))
                    .child(heading(title, hint, cx))
                    .child(self.render_fields(cx))
                    .child(ways(
                        Some(back.into_any_element()),
                        Some(next.into_any_element()),
                    )),
            )
    }
}
