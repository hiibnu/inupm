use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    component::{
        ActiveTheme, Sizable,
        input::{Input, InputState},
        v_flex,
    },
    div,
};
use inupm_domain::{NameProblem, SectionId, Workspace};
use inupm_ui::{TypeScale, text};

/// The name of a new section, or a new name for an existing one. The caller
/// puts it in a dialog and reads [`SectionForm::name`] when it is confirmed.
pub struct SectionForm {
    workspace: Entity<Workspace>,
    renamed: Option<SectionId>,
    field: Entity<InputState>,
    /// Someone tried to go on without a name.
    is_missing: bool,
}

impl SectionForm {
    pub fn new(
        workspace: Entity<Workspace>,
        renamed: Option<SectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut sections = workspace.read(cx).sections().iter();
        let section = sections.find(|section| Some(section.id) == renamed);
        let name = section.map_or_else(SharedString::default, |section| (&section.name).into());
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx)
                .placeholder(text("sidebar.name_hint"))
                .default_value(name);
            // Typing replaces the old name.
            field.select_all(window, cx);
            field
        });
        // What is said about the name depends on the name.
        cx.observe(&field, |_, _, cx| cx.notify()).detach();
        Self {
            workspace,
            renamed,
            field,
            is_missing: false,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    fn check(&self, cx: &Context<Self>) -> Result<String, NameProblem> {
        let typed = self.field.read(cx).value();
        self.workspace
            .read(cx)
            .check_section_name(&typed, self.renamed)
    }

    /// The finished name. If it cannot be used, the form says why and the
    /// keyboard returns to it.
    pub fn name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let name = self.check(cx);
        self.is_missing = name == Err(NameProblem::Missing);
        cx.notify();
        if name.is_err() {
            self.focus(window, cx);
        }
        name.ok()
    }
}

impl Render for SectionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = match self.check(cx) {
            Err(NameProblem::Taken) => Some("sidebar.name_taken"),
            Err(NameProblem::TooLong) => Some("sidebar.name_too_long"),
            Err(NameProblem::Missing) if self.is_missing => Some("sidebar.name_missing"),
            _ => None,
        };
        let note = problem.map(|problem| {
            div()
                .type_meta()
                .text_color(cx.theme().danger)
                .child(text(problem))
        });
        v_flex()
            .pt_2()
            .gap_1p5()
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text("sidebar.name")),
            )
            .children(note)
    }
}
