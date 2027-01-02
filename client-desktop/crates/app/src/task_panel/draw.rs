//! How the panel of a task looks from top to bottom.

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, Context, DragMoveEvent, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::Textarea,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::MessageText;
use inupm_domain::{Capability, TalkPlace, Task, Workspace};
use inupm_tasks::{
    ChangeDue, ChangeOwner, ChangePriority, ChangeRepeat, ChangeStatus, ChangeTags, CreateTask,
    DETAILS_CONTEXT, EditDescription, MoveTask,
    menus::{Floating, Property, close_on_scroll},
};
use inupm_ui::{TypeScale, files::drop_area, soft_input, text, typing_line};

use super::{
    CancelTitle, StopAnswering, TITLE_CONTEXT, TaskPanel, actions, approvals, handoff, heading,
    history, passages::Passage, relations, step_moves::DraggedStep, subtasks, talk,
};

impl TaskPanel {
    fn render_title(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if self.is_fixed(cx) {
            let title = SharedString::from(&self.known_title);
            return div().py_2().type_title().child(title).into_any_element();
        }
        let is_edited = self.title.focus_handle(cx).is_focused(window);
        div()
            .id("task-title")
            .test_support()
            .key_context(TITLE_CONTEXT)
            .on_action(cx.listener(|this, _: &CancelTitle, window, cx| {
                this.reset_title(window, cx);
                this.focus.focus(window, cx);
            }))
            // Lines the text up with everything below it.
            .mx(rems(-0.75))
            .rounded(rems(0.75))
            .border_1()
            .border_color(if is_edited {
                theme.ring
            } else {
                theme.transparent
            })
            .when(!is_edited, |title| {
                title.hover(|title| title.bg(theme.list_hover))
            })
            .child(
                Textarea::new(&self.title)
                    .appearance(false)
                    .bordered(false)
                    .type_title()
                    .aria_label(text("task.title")),
            )
            .into_any_element()
    }

    fn render_description(
        &self,
        task: &Task,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let is_fixed = self.is_fixed(cx);
        if is_fixed && task.description.is_empty() {
            return None;
        }
        let start = cx.listener(|this, _, window, cx| this.write(Passage::Description, window, cx));
        let section = v_flex().id("task-description").test_support().gap_2();
        let editor = self.passages.get(&Passage::Description);
        if let Some(editor) = editor.filter(|_| !is_fixed) {
            let section = section.child(heading(text("task.description")));
            return Some(section.child(editor.composer.clone()));
        }
        if task.description.is_empty() {
            return Some(
                section.child(
                    h_flex().child(
                        Button::new("add-description")
                            .ghost()
                            .ml(rems(-0.625))
                            .px(rems(0.625))
                            .text_color(cx.theme().muted_foreground)
                            .icon(AppIcon::Pencil)
                            .label(text("task.add_description"))
                            .on_click(start),
                    ),
                ),
            );
        }
        let section = section
            .child(
                h_flex()
                    .justify_between()
                    .child(heading(text("task.description")))
                    .children((!is_fixed).then(|| {
                        Button::new("edit-description")
                            .ghost()
                            .small()
                            .icon(AppIcon::Pencil)
                            .accessibility_label(text("task.edit_description"))
                            .tooltip(text("task.edit_description"))
                            .on_click(start)
                    })),
            )
            .child(MessageText::new(&task.description, self.workspace.read(cx)).on_card());
        Some(section)
    }

    /// Nothing for a task that is itself a part, because there is one level.
    fn render_subtasks(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let is_fixed = self.is_fixed(cx);
        if data.parent_of(task.id).is_some() || is_fixed && data.subtasks(task.id).next().is_none()
        {
            return None;
        }
        let shell = self.shell.clone();
        let open = move |id, window: &mut Window, cx: &mut App| {
            Self::visit(&shell, id, window, cx);
        };
        let field = div()
            .id("new-subtask")
            .test_support()
            .child(soft_input(&self.new_subtask, cx).aria_label(text("task.add_subtask")));
        Some(
            subtasks::render(task, data, open, cx)
                .id("task-subtasks")
                .test_support()
                .children((!is_fixed).then_some(field)),
        )
    }

    fn render_history(&self, task: &Task, cx: &Context<Self>) -> impl IntoElement + use<> {
        let panel = cx.entity().downgrade();
        let set = move |extent, cx: &mut App| {
            // An error means the panel closed.
            _ = panel.update(cx, |panel, cx| {
                panel.history = extent;
                cx.notify();
            });
        };
        history::render(task, self.history, &self.workspace, set, cx)
    }

    fn listen_for_changes<E: InteractiveElement>(root: E, cx: &Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &ChangeStatus, window, cx| {
            this.choose(Property::Status, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeOwner, window, cx| {
            this.choose(Property::Owner, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangePriority, window, cx| {
            this.choose(Property::Priority, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeDue, window, cx| {
            this.choose(Property::Due, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeRepeat, window, cx| {
            this.open_repeat(this.focus.clone(), window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeTags, window, cx| {
            this.open_tags(this.focus.clone(), window, cx);
        }))
        .on_action(cx.listener(|this, _: &EditDescription, window, cx| {
            this.write(Passage::Description, window, cx);
        }))
        .on_action(cx.listener(|this, _: &MoveTask, window, cx| {
            if this.workspace.read(cx).offers(Capability::TaskDetails) {
                this.choose(Property::Project, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &CreateTask, window, cx| {
            let data = this.workspace.read(cx);
            let project = data.task(this.task).map(|task| task.project);
            // An error means the window closed.
            _ = this
                .shell
                .update(cx, |shell, cx| shell.new_task_in(project, window, cx));
        }))
    }
}

impl Render for TaskPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.workspace.read(cx);
        let root = v_flex()
            .id("task-panel")
            .test_support()
            .size_full()
            .track_focus(&self.focus)
            .key_context(DETAILS_CONTEXT)
            .map(|root| Self::listen_for_changes(root, cx))
            .map(|root| Self::listen_for_acts(root, cx))
            .children(self.menu.as_ref().map(Floating::render))
            .children(self.calendar.as_ref().map(Floating::render))
            .children(self.tag_picker.as_ref().map(Floating::render));
        let Some(task) = data.task(self.task) else {
            return root;
        };
        let has_details = data.offers(Capability::TaskDetails);
        let has_comments = data.offers(Capability::Comments);
        let has_files = data.offers(Capability::Files) && data.offers(Capability::TaskFiles);
        // Direct children of the scrolling area, so it can scroll to one.
        let details = v_flex()
            .id("task-details")
            .test_support()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(close_on_scroll)
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<DraggedStep>, _, cx| {
                    this.drag_near_edge(event, cx);
                }),
            )
            .px_6()
            .pb_6()
            .gap_6()
            .child(self.render_title(window, cx))
            .child(self.render_properties(task, data, cx))
            .children(self.render_description(task, cx))
            .when(has_files, |details| {
                details.children(self.render_files(task, data, cx))
            })
            .when(has_details, |details| {
                details
                    .children(self.render_subtasks(task, data, cx))
                    .children(relations::render(task, data, cx))
            })
            .children(approvals::render(task, data, &self.shell, cx))
            .when(has_details, |details| {
                details.children(self.render_steps(task, data, cx))
            })
            .when(data.offers(Capability::TaskHistory), |details| {
                details
                    .child(handoff::render(task, data, cx))
                    .child(self.render_history(task, cx))
            })
            .children(talk::render(task.id, &self.workspace, &self.shell, cx))
            .when(has_comments, |details| {
                details.child(self.render_comments(task, data, cx))
            })
            .child(actions::render(task, data, cx));
        if self.is_closed(cx) {
            let bar = self.render_archived(task, data, cx);
            return root.child(details).child(bar);
        }
        if !has_comments {
            return root.child(details);
        }
        let write = self.comment.clone();
        let drop = move |paths: Vec<PathBuf>, window: &mut Window, cx: &mut App| {
            write.update(cx, |composer, cx| composer.attach_paths(paths, window, cx));
        };
        let words = text("files.drop_comment");
        let root = root.relative().child(details).child(
            div()
                .flex_none()
                .when(self.answering.is_some(), |write| {
                    write.key_context("Answering")
                })
                .on_action(cx.listener(|this, _: &StopAnswering, _, cx| {
                    this.set_answering(None, cx);
                }))
                .px_4()
                .pt_2()
                .pb_4()
                .children(typing_line(data, TalkPlace::Task(task.id), cx))
                .children(self.render_answering(task, data, cx))
                .child(self.comment.clone()),
        );
        if !has_files {
            return root;
        }
        drop_area(root, words, drop, cx)
    }
}
