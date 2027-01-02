//! Pages of tasks, and making and deleting tasks.

use std::{cell::Cell, sync::Arc};

use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, ParentElement, Window,
    component::{
        Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
    },
    px,
};
use inupm_domain::{
    CallId, ChatTab, ConversationId, DeletedTask, Doc, DocId, MessageId, MessagePath, ProjectId,
    TaskDraft, TaskId, TemplateId, page::follow_part,
};
use inupm_tasks::{
    NewTask, Scope, TasksEvent, TasksView, menus, project_setup::Section as SetupSection,
    title_from,
};
use inupm_ui::{RoomyDialog, notice, text, text_with, undo_button};

use super::{Mode, Place, Shell, TaskCreated, TaskDeleted};
use crate::{panel::Panel, task_panel::TaskPanel};

/// What a task is made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TaskSource {
    Message(ConversationId, MessageId),
    /// A line of a document, by its place in this text. Others may write while
    /// the form is open.
    Line(DocId, usize, Arc<str>),
    /// What people agreed on in a call.
    Call(CallId),
}

impl Shell {
    /// The page of tasks on screen, if there is one.
    pub fn tasks(&self) -> Option<&Entity<TasksView>> {
        match (self.mode, self.here()) {
            (Mode::Work, Place::Tasks(scope)) => self.tasks.get(&scope),
            (Mode::Work, Place::Conversation(id)) => {
                let is_shown = self.pages.chat_tabs.get(&id) == Some(&ChatTab::Tasks);
                let tasks = self.tasks.get(&Scope::Channel(id));
                tasks.filter(|_| is_shown)
            }
            _ => None,
        }
    }

    pub fn open_tasks(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Tasks(scope), window, cx);
    }

    pub(super) fn ensure_tasks(
        &mut self,
        scope: Scope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tasks.contains_key(&scope) {
            return;
        }
        let tasks = cx.new(|cx| TasksView::new(self.workspace.clone(), scope, window, cx));
        self.subscriptions.push(
            cx.subscribe_in(&tasks, window, |this, _, event, window, cx| match *event {
                TasksEvent::Open { task, focus } => {
                    this.open_task(task, focus, window, cx);
                    // Only the keyboard asks for focus, and it never waits.
                    this.is_animated &= !focus;
                }
                TasksEvent::Peek(task) if this.shown_task(cx) == Some(task) => {
                    this.close_panel(false, window, cx);
                }
                TasksEvent::Peek(task) => {
                    this.open_task(task, false, window, cx);
                    this.is_animated = false;
                }
                TasksEvent::Act(task, action) => this.act_on_task(task, action, window, cx),
                TasksEvent::Selected(task) => {
                    if this.shown_task(cx).is_some() {
                        this.open_task(task, false, window, cx);
                    }
                }
                TasksEvent::OpenGoal(id) => this.visit_goal(id, window, cx),
                TasksEvent::OpenMeeting { meeting, focus } => {
                    this.open_meeting(meeting, focus, window, cx);
                }
                TasksEvent::OpenChat(id) => this.open_conversation(id, window, cx),
                TasksEvent::ShowTab(project, tab) => {
                    this.show_project_tab(project, tab, window, cx);
                }
                TasksEvent::SetUp(project) => {
                    this.open_project_setup(project, SetupSection::default(), window, cx);
                }
                TasksEvent::Describe(project) => this.open_project_facts(project, window, cx),
                TasksEvent::ChoosePeople(project) => {
                    this.open_project_members(project, window, cx);
                }
                TasksEvent::ReadUpdates(project) => {
                    this.open_project_updates(project, window, cx);
                }
                TasksEvent::CopyReport(project) => this.copy_project_report(project, window, cx),
                TasksEvent::Reopen(project) => {
                    this.set_project_archived(project, false, window, cx);
                }
                TasksEvent::Create {
                    project,
                    group,
                    due,
                } => {
                    let Some(mut draft) = this.blank_draft(project, window, cx) else {
                        return;
                    };
                    draft.due = due.or(draft.due);
                    if let Some(group) = group {
                        group.fill(&mut draft, this.workspace.read(cx));
                    }
                    this.open_new_task(draft, None, window, cx);
                }
            }),
        );
        // The overview can be open or not.
        let looks = cx.observe(&tasks, |this, _, cx| this.tell_looks(cx));
        self.subscriptions.push(looks);
        self.tasks.insert(scope, tasks);
        self.resume_tasks(scope, window, cx);
    }

    /// The task in the open right panel.
    pub fn shown_task(&self, cx: &App) -> Option<TaskId> {
        match &self.panel {
            Some(Panel::Task(panel)) if self.is_panel_open => Some(panel.read(cx).task()),
            _ => None,
        }
    }

    /// Shows a task in the right panel, which also marks it as read.
    pub fn open_task(
        &mut self,
        task: TaskId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == Mode::Work && self.place == Place::Task(task) {
            self.focus_task_page(window, cx);
            return;
        }
        self.show_task(task, window, cx);
        self.mark(cx, |workspace| workspace.read_task(task));
        if focus && let Some(Panel::Task(panel)) = &self.panel {
            panel.focus_handle(cx).focus(window, cx);
        }
    }

    /// Shows a task from the panel of another one. The page behind it selects
    /// the task too, if it is there.
    pub fn visit_task(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_task(task, false, window, cx);
        self.is_animated = false;
        if let Some(tasks) = self.tasks().cloned()
            && tasks.read(cx).holds(task)
        {
            tasks.update(cx, |tasks, cx| tasks.select(task, cx));
        }
    }

    pub(super) fn show_task(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown_task(cx) != Some(task) {
            let kept = match &self.panel {
                Some(Panel::Task(panel)) if panel.read(cx).task() == task => Some(panel.clone()),
                _ => self.unsent.remove(&task),
            };
            let panel = kept.unwrap_or_else(|| {
                let (workspace, shell) = (self.workspace.clone(), cx.weak_entity());
                cx.new(|cx| TaskPanel::new(task, workspace, shell, window, cx))
            });
            self.open_panel(Panel::Task(panel), window, cx);
        }
    }

    /// A task for a project, or for the first one where someone here can make it.
    /// A guest may have none.
    pub(super) fn blank_draft(
        &self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TaskDraft> {
        let data = self.workspace.read(cx);
        let others = data.projects().into_iter().map(|project| project.id);
        let mut projects = project.into_iter().chain(others);
        if let Some(project) = projects.find(|id| data.can_work_in(*id)) {
            return Some(TaskDraft::blank(project, data.me()));
        }
        let sorry = notice(|| text("task.no_project")).autohide(true);
        window.push_notification(sorry, cx);
        None
    }

    /// Opens the form for a new task, in a project if one is given.
    pub fn new_task_in(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.blank_draft(project, window, cx) else {
            return;
        };
        self.open_new_task(draft, None, window, cx);
    }

    pub(super) fn make_task(
        &mut self,
        path: MessagePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let Some(title) = data.message_at(path).map(|it| title_from(&it.text())) else {
            return;
        };
        // People who already track work from this conversation mean that project.
        let project = data.recent_project(path.chat);
        let Some(mut draft) = self.blank_draft(project, window, cx) else {
            return;
        };
        draft.title = title;
        self.open_new_task(
            draft,
            Some(TaskSource::Message(path.chat, path.id)),
            window,
            cx,
        );
    }

    pub(super) fn open_new_task(
        &mut self,
        draft: TaskDraft,
        source: Option<TaskSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_command();
        let form = cx.new(|cx| NewTask::new(self.workspace.clone(), draft, window, cx));
        self.show_new_task(form, source, window, cx);
    }

    /// The same with a template already chosen, which can still be dropped.
    pub(super) fn open_new_task_from(
        &mut self,
        draft: TaskDraft,
        template: TemplateId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = cx.new(|cx| {
            let mut form = NewTask::new(self.workspace.clone(), draft, window, cx);
            form.use_template(Some(template), window, cx);
            form
        });
        self.show_new_task(form, None, window, cx);
    }

    pub(super) fn show_new_task(
        &mut self,
        form: Entity<NewTask>,
        source: Option<TaskSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = cx.weak_entity();
        let is_new = Cell::new(true);
        let from_panel = self.is_panel_open && self.panel_focus.contains_focused(window, cx);
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                form.update(cx, |form, cx| form.focus(window, cx));
            }
            let confirm = {
                let (form, shell, source) = (form.clone(), shell.clone(), source.clone());
                move |window: &mut Window, cx: &mut App| {
                    let Some(draft) = form.update(cx, NewTask::draft) else {
                        return false;
                    };
                    let source = source.clone();
                    // An error means the window closed.
                    _ = shell.update(cx, |shell, cx| {
                        shell.create_task(&draft, source, from_panel, window, cx);
                    });
                    true
                }
            };
            let submit = confirm.clone();
            dialog
                .w(px(528.))
                .roomy(text("task.new"), form.clone())
                .on_ok(move |_, window, cx| confirm(window, cx))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-task")
                                .ghost()
                                .large()
                                .label(text("task.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("create-task")
                                .primary()
                                .large()
                                .label(text("task.create"))
                                .on_click(move |_, window, cx| {
                                    if submit(window, cx) {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                )
        });
    }

    pub(super) fn create_task(
        &mut self,
        draft: &TaskDraft,
        source: Option<TaskSource>,
        from_panel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let created = self.workspace.update(cx, |workspace, cx| {
            let created = match &source {
                Some(TaskSource::Message(chat, message)) => {
                    workspace.create_task_from(*chat, *message, draft)
                }
                Some(TaskSource::Line(doc, part, body)) => {
                    let created = workspace.create_task(draft);
                    let now = workspace.doc(*doc).map(Doc::body);
                    let part = now.and_then(|now| follow_part(body, now, *part));
                    if let Some((id, part)) = created.zip(part) {
                        workspace.note_task_in_doc(*doc, part, id);
                    }
                    created
                }
                Some(TaskSource::Call(call)) => {
                    let created = workspace.create_task(draft);
                    if let Some(id) = created {
                        workspace.note_call_task(*call, id);
                    }
                    created
                }
                None => workspace.create_task(draft),
            };
            cx.notify();
            created
        });
        let Some(id) = created else {
            return;
        };
        self.finish_command(cx);
        // The page rearranges itself first, once this update ends.
        cx.defer_in(window, move |this, window, cx| {
            if let Some(tasks) = this.tasks().cloned() {
                tasks.update(cx, |tasks, cx| tasks.select(id, cx));
            }
            // The panel that had the keyboard now shows the new task.
            if from_panel {
                this.open_task(id, true, window, cx);
            }
        });
        let key = self
            .workspace
            .read(cx)
            .task(id)
            .map_or_default(|task| task.key.to_string());
        // A template brings its parts along.
        let parts = self.workspace.read(cx).subtasks(id);
        let parts: Vec<_> = parts.map(|part| part.id).collect();
        let (shell, workspace) = (cx.weak_entity(), self.workspace.clone());
        let undo = notice(move || text_with("task.created", "key", &key))
            .id1::<TaskCreated>(("created", id.0))
            .action(undo_button("undo-create", move |window, cx| {
                let is_refused =
                    shell.update(cx, |shell, cx| shell.refuse_archived(id, window, cx));
                // An error means the window closed.
                if is_refused.unwrap_or(true) {
                    return;
                }
                menus::edit(&workspace, cx, |data| {
                    if let Some(TaskSource::Line(doc, ..)) = source {
                        data.forget_task_in_doc(doc, id);
                    }
                    for part in &parts {
                        data.delete_task(*part);
                    }
                    data.delete_task(id).is_some()
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Deletes a task and offers to undo it, which also brings back anything
    /// half-written in its panel.
    pub fn delete_task(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let shown_in = (self.shown_task(cx) == Some(id)).then_some((self.mode, self.place));
        let panel = match &self.panel {
            Some(Panel::Task(panel)) if panel.read(cx).task() == id => Some(panel.clone()),
            _ => self.unsent.get(&id).cloned(),
        };
        if let Some(panel) = &panel {
            panel.update(cx, |panel, cx| panel.save_fields(window, cx));
        }
        let deleted = self.workspace.update(cx, |workspace, cx| {
            let deleted = workspace.delete_task(id)?;
            cx.notify();
            Some(deleted)
        });
        let Some(deleted) = deleted else {
            return;
        };
        let key = deleted.key().clone();
        let shell = cx.weak_entity();
        let undo = notice(move || text_with("task.deleted", "key", &key))
            .id1::<TaskDeleted>(("deleted", id.0))
            .action(undo_button("undo-delete-task", move |window, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    let panel = panel.clone();
                    shell.restore_task(&deleted, panel, shown_in, window, cx);
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    pub(super) fn restore_task(
        &mut self,
        deleted: &DeletedTask,
        panel: Option<Entity<TaskPanel>>,
        shown_in: Option<(Mode, Place)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_back = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.restore_task(deleted)
        });
        if !is_back {
            return;
        }
        let id = deleted.id();
        if let Some(panel) = panel.filter(|panel| panel.read(cx).has_unsent_text(cx)) {
            self.unsent.insert(id, panel);
        }
        // The page rearranges itself first, once this update ends.
        cx.defer_in(window, move |this, window, cx| {
            // An open panel follows the selection, and may be in use by now.
            if this.shown_task(cx).is_none()
                && let Some(tasks) = this.tasks().cloned()
                && tasks.read(cx).holds(id)
            {
                tasks.update(cx, |tasks, cx| tasks.select(id, cx));
            }
            if shown_in == Some((this.mode, this.place)) && !this.is_panel_open {
                this.open_task(id, false, window, cx);
                if this.place == Place::Inbox
                    && let Some(inbox) = this.inbox().cloned()
                {
                    inbox.update(cx, |inbox, cx| inbox.select_task(id, cx));
                }
            }
        });
    }
}
