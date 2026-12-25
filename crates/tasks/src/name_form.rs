//! Asks for one name in a small dialog: for a view, a template, or anything
//! else that a page keeps.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Window,
    component::{
        ActiveTheme, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
        input::{Input, InputState},
        v_flex,
    },
    div, px,
};
use inupm_domain::{NameProblem, Workspace};
use inupm_ui::{RoomyDialog, TypeScale, text};

type Check = Box<dyn Fn(&Workspace, &str) -> Result<String, NameProblem>>;

/// The words of a dialog that asks for a name, all but the title as keys.
pub struct NameWords {
    pub title: SharedString,
    pub hint: Option<SharedString>,
    pub placeholder: &'static str,
    pub confirm: &'static str,
    pub taken: &'static str,
    pub too_long: &'static str,
}

/// The field with what is wrong about the name.
struct NameForm {
    workspace: Entity<Workspace>,
    words: Rc<NameWords>,
    field: Entity<InputState>,
    check: Check,
    /// Someone tried to go on without a name.
    is_missing: bool,
}

impl NameForm {
    fn checked(&self, cx: &App) -> Result<String, NameProblem> {
        let typed = self.field.read(cx).value();
        (self.check)(self.workspace.read(cx), &typed)
    }

    /// The finished name. If it cannot be used, the form says why and the
    /// keyboard returns to it.
    fn name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let name = self.checked(cx);
        self.is_missing = name == Err(NameProblem::Missing);
        cx.notify();
        if name.is_err() {
            self.field.update(cx, |field, cx| field.focus(window, cx));
        }
        name.ok()
    }
}

impl Render for NameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = match self.checked(cx) {
            Err(NameProblem::Taken) => Some(self.words.taken),
            Err(NameProblem::TooLong) => Some(self.words.too_long),
            Err(NameProblem::NotAllowed) => Some("name.not_allowed"),
            Err(NameProblem::Missing) if self.is_missing => Some("name.missing"),
            _ => None,
        };
        let theme = cx.theme();
        let note = |words: SharedString, color| {
            div()
                .type_meta()
                .text_color(color)
                .child(words)
                .into_any_element()
        };
        let below = if let Some(problem) = problem {
            Some(note(text(problem), theme.danger))
        } else {
            let hint = self.words.hint.clone();
            hint.map(|hint| note(hint, theme.muted_foreground))
        };
        v_flex()
            .pt_2()
            .gap_2()
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text("name.label")),
            )
            .children(below)
    }
}

/// Opens the dialog. `then` gets a name that `check` accepts.
pub fn ask_name(
    workspace: &Entity<Workspace>,
    words: NameWords,
    start: SharedString,
    window: &mut Window,
    cx: &mut App,
    check: impl Fn(&Workspace, &str) -> Result<String, NameProblem> + 'static,
    then: impl Fn(&str, &mut Window, &mut App) + 'static,
) {
    let words = Rc::new(words);
    let form = cx.new(|cx| {
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx)
                .placeholder(text(words.placeholder))
                .default_value(start);
            // Typing replaces the old name.
            field.select_all(window, cx);
            field
        });
        // What is said about the name depends on the name.
        cx.observe(&field, |_, _, cx| cx.notify()).detach();
        NameForm {
            workspace: workspace.clone(),
            words: words.clone(),
            field,
            check: Box::new(check),
            is_missing: false,
        }
    });
    let submit = {
        let form = form.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            let Some(name) = form.update(cx, |form, cx| form.name(window, cx)) else {
                return false;
            };
            then(&name, window, cx);
            true
        })
    };
    let is_new = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if is_new.replace(false) {
            let field = form.read(cx).field.clone();
            field.update(cx, |field, cx| field.focus(window, cx));
        }
        let (enter, click) = (submit.clone(), submit.clone());
        dialog
            .w(px(488.))
            .roomy(words.title.clone(), form.clone())
            .on_ok(move |_, window, cx| enter(window, cx))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel-name")
                            .ghost()
                            .large()
                            .label(text("task.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("confirm-name")
                            .primary()
                            .large()
                            .label(text(words.confirm))
                            .on_click(move |_, window, cx| {
                                if click(window, cx) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
}
