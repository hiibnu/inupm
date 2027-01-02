//! What a page shows where there is nothing to do: without tasks, and once its
//! project is archived.

use gpui_kit::{
    App, Context, IntoElement, ParentElement, Styled, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, button::Button, v_flex},
    div,
    prelude::FluentBuilder,
};
use inupm_domain::{ProjectId, Scope};
use inupm_ui::{IconTile, TypeScale, app_tokens, text};

use super::{TasksEvent, TasksView};
use crate::archived_bar;

impl TasksView {
    /// The project of this page, once it is archived. Its tasks are only read.
    pub(crate) fn archived(&self, cx: &App) -> Option<ProjectId> {
        let Scope::Project(project) = self.scope else {
            return None;
        };
        let is_open = self.workspace.read(cx).is_project_open(project);
        (!is_open).then_some(project)
    }

    /// Whether someone here can make a task on this page.
    pub(crate) fn takes_tasks(&self, cx: &App) -> bool {
        let data = self.workspace.read(cx);
        let project = match self.scope {
            Scope::Mine => None,
            Scope::Project(project) => Some(project),
            Scope::Channel(chat) => data.channel_project(chat),
        };
        project.is_none_or(|project| data.can_work_in(project))
    }

    pub(super) fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_filtered = self.setup.filter.is_active();
        let is_project = matches!(self.scope, Scope::Project(_));
        let is_new = is_project && !is_filtered && self.takes_tasks(cx);
        let message = match (is_filtered, self.scope) {
            (true, _) => "task.no_match",
            (false, Scope::Mine) => "task.none_mine",
            (false, Scope::Project(_)) => "task.none",
            (false, Scope::Channel(_)) => "task.none_channel",
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .child(IconTile::new(
                Icon::new(AppIcon::ListTodo),
                app_tokens(cx).pastel(1),
                4.5,
            ))
            .child(
                div()
                    .type_message()
                    .text_color(cx.theme().muted_foreground)
                    .child(text(message)),
            )
            .when(is_filtered, |empty| {
                empty.child(
                    Button::new("clear-filter")
                        .outline()
                        .border_color(cx.theme().border)
                        .label(text("task.clear_filter"))
                        .on_click(cx.listener(|this, _, window, cx| this.clear_filter(window, cx))),
                )
            })
            .when(is_new, |empty| {
                empty.child(
                    Button::new("first-task")
                        .outline()
                        .border_color(cx.theme().border)
                        .label(text("project.first_task"))
                        .on_click(cx.listener(|this, _, _, cx| this.create(None, cx))),
                )
            })
    }

    /// Says that the project is archived, below everything in it.
    pub(super) fn render_archived(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let project = self.archived(cx)?;
        let view = cx.weak_entity();
        let reopen = move |_: &mut Window, cx: &mut App| {
            // An error means the page closed.
            _ = view.update(cx, |_, cx| cx.emit(TasksEvent::Reopen(project)));
        };
        let bar = archived_bar(project, self.workspace.read(cx), reopen, cx);
        Some(div().flex_none().px_6().pt_2().pb_5().child(bar))
    }
}
