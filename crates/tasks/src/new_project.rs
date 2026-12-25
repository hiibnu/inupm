//! The form for a new project.

use gpui_kit::{
    App, AppContext, Context, Entity, Hsla, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window,
    base::input::InputEvent,
    component::{
        ActiveTheme, Sizable,
        input::{Input, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{NameProblem, PrefixProblem, ProjectDraft, Workspace};
use inupm_ui::{TypeScale, text, text_with};

/// The caller puts it in a dialog and reads [`NewProject::draft`] when it is
/// confirmed.
pub struct NewProject {
    workspace: Entity<Workspace>,
    name: Entity<InputState>,
    prefix: Entity<InputState>,
    /// The prefix that was filled in for the name. Another one is a choice of
    /// the member and stays.
    suggested: SharedString,
    /// Someone tried to go on with the form as it is.
    is_tried: bool,
    _subscriptions: [Subscription; 2],
}

impl NewProject {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(text("project.name_hint")));
        let prefix = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = [
            cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                if let InputEvent::Change = event {
                    this.suggest(window, cx);
                }
            }),
            // What is said about the prefix depends on it.
            cx.observe(&prefix, |_, _, cx| cx.notify()),
        ];
        Self {
            workspace,
            name,
            prefix,
            suggested: SharedString::default(),
            is_tried: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    /// Lets the prefix follow the name until someone writes their own.
    fn suggest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.prefix.read(cx).value() != self.suggested {
            return;
        }
        let name = self.name.read(cx).value();
        let suggested = SharedString::from(self.workspace.read(cx).suggest_prefix(&name));
        self.suggested = suggested.clone();
        self.prefix
            .update(cx, |prefix, cx| prefix.set_value(suggested, window, cx));
    }

    fn check_name(&self, cx: &App) -> Result<String, NameProblem> {
        let typed = self.name.read(cx).value();
        self.workspace.read(cx).check_project_name(&typed, None)
    }

    fn check_prefix(&self, cx: &App) -> Result<String, PrefixProblem> {
        let typed = self.prefix.read(cx).value();
        self.workspace.read(cx).check_prefix(&typed)
    }

    /// The finished draft. If something is wrong, the form says so and the
    /// keyboard goes to the first field that needs it.
    pub fn draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<ProjectDraft> {
        self.is_tried = true;
        cx.notify();
        let Ok(name) = self.check_name(cx) else {
            self.focus(window, cx);
            return None;
        };
        let Ok(prefix) = self.check_prefix(cx) else {
            self.prefix
                .update(cx, |prefix, cx| prefix.focus(window, cx));
            return None;
        };
        Some(ProjectDraft { name, prefix })
    }

    fn name_note(&self, cx: &App) -> Option<SharedString> {
        let words = match self.check_name(cx).err()? {
            NameProblem::Taken => "name.taken",
            NameProblem::TooLong => "name.too_long",
            NameProblem::NotAllowed => "name.not_allowed",
            NameProblem::Missing if self.is_tried => "name.missing",
            NameProblem::Missing => return None,
        };
        Some(text(words))
    }

    fn prefix_note(&self, cx: &App) -> (Hsla, SharedString) {
        let theme = cx.theme();
        match self.check_prefix(cx) {
            Ok(prefix) => {
                let key = format!("{prefix}-1");
                let words = text_with("project.prefix_hint", "key", &key);
                (theme.muted_foreground, words)
            }
            Err(PrefixProblem::Missing) if self.is_tried => {
                (theme.danger, text("project.prefix_missing"))
            }
            Err(PrefixProblem::Missing) => (theme.muted_foreground, text("project.prefix_rule")),
            Err(PrefixProblem::Unclear) => (theme.danger, text("project.prefix_rule")),
            Err(PrefixProblem::Taken) => (theme.danger, text("project.prefix_taken")),
        }
    }
}

impl Render for NewProject {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name_note = self.name_note(cx).map(|words| (cx.theme().danger, words));
        let prefix_note = Some(self.prefix_note(cx));
        v_flex()
            .pt_2()
            .gap_4()
            .child(field(&self.name, "project.name", name_note, None))
            .child(field(&self.prefix, "project.prefix", prefix_note, Some(8.)))
    }
}

/// A field under its name, with what there is to say about it below. `width` is
/// in rem.
fn field(
    input: &Entity<InputState>,
    label: &str,
    note: Option<(Hsla, SharedString)>,
    width: Option<f32>,
) -> impl IntoElement + use<> {
    let label = text(label);
    v_flex()
        .gap_1p5()
        .child(div().type_row().child(label.clone()))
        .child(
            div()
                .when_some(width, |field, width| field.w(rems(width)))
                .child(Input::new(input).large().aria_label(label)),
        )
        .children(note.map(|(color, words)| div().type_meta().text_color(color).child(words)))
}
