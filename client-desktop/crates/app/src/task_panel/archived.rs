//! A task that only shows, because its project was put away or a guest reads it.

use gpui_kit::{App, Context, IntoElement, ParentElement, Styled, Window, div};
use inupm_domain::{Task, Workspace};
use inupm_tasks::{TaskAction, archived_bar};

use super::TaskPanel;

impl TaskPanel {
    /// Whether the task only shows.
    pub(super) fn is_fixed(&self, cx: &App) -> bool {
        !self.workspace.read(cx).can_change_task(self.task)
    }

    /// Whether it takes no comments either, as in an archived project.
    pub(super) fn is_closed(&self, cx: &App) -> bool {
        !self.workspace.read(cx).can_comment_on(self.task)
    }

    /// Closes what would change the task once it only shows, or takes no
    /// comments either. Fields go away with it, so the keyboard returns to the
    /// panel.
    pub(super) fn follow_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = (self.is_fixed(cx), self.is_closed(cx));
        let before = std::mem::replace(&mut self.was_fixed, now);
        if (before.0 || !now.0) && (before.1 || !now.1) {
            return;
        }
        (self.menu, self.calendar, self.tag_picker) = (None, None, None);
        if self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
    }

    /// Explains why the task does not change, if it does not.
    pub(super) fn refuse_archived(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_fixed = self.is_fixed(cx);
        if is_fixed {
            self.act(TaskAction::Relate, window, cx);
        }
        is_fixed
    }

    /// Stands where people write in any other task.
    pub(super) fn render_archived(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (shell, project) = (self.shell.clone(), task.project);
        let reopen = move |window: &mut Window, cx: &mut App| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.set_project_archived(project, false, window, cx);
            });
        };
        let bar = archived_bar(project, data, reopen, cx);
        div().flex_none().px_4().pt_2().pb_4().child(bar)
    }
}
