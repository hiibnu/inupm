//! The inbox and the panel that follows it.

use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, Pixels, Point, SharedString, Window,
    component::menu::{PopupMenu, PopupMenuItem},
};
use inupm_domain::{
    CommentId, DocCommentId, DocId, InboxId, InboxSource, MessageId, MessagePath, Moment, TaskId,
};
use inupm_inbox::{InboxEvent, InboxView};
use inupm_tasks::{Scope, menus::Floating};
use inupm_ui::{plan_title, text};

use super::{Mode, Place, Shell, automation::origin, later::Waiting};
use crate::panel::Panel;

impl Shell {
    /// The inbox, once it was visited.
    pub fn inbox(&self) -> Option<&Entity<InboxView>> {
        self.inbox.as_ref()
    }

    pub(super) fn ensure_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inbox.is_some() {
            return;
        }
        let filter = self.returning.inbox;
        let inbox = cx.new(|cx| {
            let mut inbox = InboxView::new(self.workspace.clone(), cx);
            inbox.set_filter(filter, cx);
            inbox
        });
        self.subscriptions.push(
            cx.subscribe_in(&inbox, window, |this, _, event, window, cx| match *event {
                InboxEvent::Open { item, focus } => {
                    this.show_item(item, focus, window, cx);
                    // Only the keyboard asks for focus, and it never waits.
                    this.is_animated &= !focus;
                }
                InboxEvent::Peek(item) if this.is_item_shown(item, cx) => {
                    this.close_panel(false, window, cx);
                }
                InboxEvent::Peek(item) => {
                    this.show_item(item, false, window, cx);
                    this.is_animated = false;
                }
                InboxEvent::Visit(item) => {
                    this.visit_item(item, window, cx);
                    this.is_animated = false;
                }
                InboxEvent::Selected(item) => this.follow_item(item, window, cx),
                InboxEvent::Restored(item) => this.follow_restored(item, window, cx),
                InboxEvent::Later(item, at) => this.ask_until(item, at, window, cx),
            }),
        );
        // Another list has to come from the server.
        self.subscriptions
            .push(cx.observe(&inbox, |this, _, cx| this.tell_looks(cx)));
        self.inbox = Some(inbox);
    }

    pub(super) fn item_source(&self, item: InboxId, cx: &App) -> Option<InboxSource> {
        let item = self.workspace.read(cx).inbox_item(item);
        let data = self.workspace.read(cx);
        item.map(|item| origin(item.source, data))
    }

    pub(super) fn is_item_shown(&self, item: InboxId, cx: &App) -> bool {
        match self.item_source(item, cx) {
            Some(InboxSource::Task(task) | InboxSource::Comment(task, _)) => {
                self.shown_task(cx) == Some(task)
            }
            Some(InboxSource::Approval(id)) => self.shown_approval(cx) == Some(id),
            Some(InboxSource::CheckIn(id, _)) => self.shown_goal() == Some(id),
            Some(InboxSource::Run(id, _)) => self.shown_rule() == Some(id),
            // A document has a page of its own.
            Some(InboxSource::DocComment(..)) | None => false,
            Some(source) => self.shown_thread(cx) == source.thread(),
        }
    }

    /// Shows what an inbox item is about in the right panel, which also marks
    /// it as read.
    pub(super) fn show_item(
        &mut self,
        item: InboxId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.item_source(item, cx) {
            Some(InboxSource::Task(task)) => self.open_task(task, focus, window, cx),
            Some(InboxSource::Comment(task, comment)) => {
                self.open_task(task, focus, window, cx);
                self.reveal_comment(comment, window, cx);
            }
            Some(InboxSource::Approval(id)) => self.open_approval(id, focus, window, cx),
            Some(InboxSource::CheckIn(id, _)) => self.open_goal(id, focus, window, cx),
            Some(InboxSource::Run(id, _)) => {
                if self.workspace.read(cx).rule(id).is_none() && self.is_panel_open {
                    // What stands there belongs to another item.
                    self.close_panel(false, window, cx);
                }
                self.open_rule(id, focus, window, cx);
            }
            Some(InboxSource::DocComment(doc, comment)) => {
                self.go_to_doc_comment(doc, comment, window, cx);
            }
            Some(InboxSource::Message {
                chat,
                message,
                parent,
            }) => {
                self.open_thread(chat, parent.unwrap_or(message), focus, window, cx);
                self.reveal_reply(message, cx);
            }
            None => {}
        }
        let known = self.workspace.read(cx).inbox_item(item);
        if known.is_some_and(|item| matches!(item.source, InboxSource::Run(..))) {
            // It leads to a task or a message, which is read by itself.
            self.mark(cx, |workspace| workspace.set_inbox_read(item, true));
        }
    }

    /// Scrolls the open thread to one of its messages.
    pub fn reveal_reply(&self, reply: MessageId, cx: &mut Context<Self>) {
        if let Some(Panel::Thread(thread)) = &self.panel {
            thread.update(cx, |thread, cx| thread.point_to(reply, cx));
        }
    }

    /// Whether the inbox is on screen with a panel that shows its items.
    pub(super) fn is_inbox_followed(&self, cx: &App) -> bool {
        self.mode == Mode::Work
            && self.place == Place::Inbox
            && (self.shown_task(cx).is_some()
                || self.shown_thread(cx).is_some()
                || self.shown_approval(cx).is_some()
                || self.shown_goal().is_some()
                || self.shown_rule().is_some())
    }

    /// Shows an item that undo brought back, without marking it as read. A
    /// panel someone is typing in stays.
    pub(super) fn follow_restored(
        &mut self,
        item: InboxId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_inbox_followed(cx) || self.panel_focus.contains_focused(window, cx) {
            return;
        }
        match self.item_source(item, cx) {
            Some(InboxSource::Task(task) | InboxSource::Comment(task, _)) => {
                self.show_task(task, window, cx);
            }
            Some(InboxSource::CheckIn(id, _)) => self.show_goal(id, window, cx),
            Some(InboxSource::Run(id, _)) => self.show_rule(id, window, cx),
            Some(InboxSource::Approval(id)) => self.show_approval(id, window, cx),
            Some(InboxSource::Message {
                chat,
                message,
                parent,
            }) => {
                self.show_thread(chat, parent.unwrap_or(message), window, cx);
                self.reveal_reply(message, cx);
            }
            // The page of a document would cover the inbox.
            Some(InboxSource::DocComment(..)) | None => {}
        }
    }

    /// Keeps an open panel on the selected inbox item.
    pub(super) fn follow_item(
        &mut self,
        item: Option<InboxId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_inbox_followed(cx) {
            return;
        }
        let has_page = |item| {
            matches!(
                self.item_source(item, cx),
                Some(InboxSource::DocComment(..))
            )
        };
        match item {
            // Going through the list must not leave it.
            Some(item) if !has_page(item) => self.show_item(item, false, window, cx),
            _ => self.close_panel(false, window, cx),
        }
    }

    /// Goes to the conversation, project, or page an inbox item comes from.
    pub(super) fn visit_item(
        &mut self,
        item: InboxId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(source) = self.item_source(item, cx) {
            self.visit_source(source, window, cx);
        }
    }

    /// The same for what a notice was about.
    pub(crate) fn visit_source(
        &mut self,
        source: InboxSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match origin(source, self.workspace.read(cx)) {
            InboxSource::Task(id) => self.show_in_project(id, window, cx),
            InboxSource::Comment(id, comment) => {
                self.show_in_project(id, window, cx);
                self.reveal_comment(comment, window, cx);
            }
            InboxSource::Approval(id) => {
                self.open_approvals(window, cx);
                if let Some(page) = &self.approvals {
                    page.update(cx, |page, cx| page.show(id, cx));
                }
                self.open_approval(id, false, window, cx);
            }
            InboxSource::CheckIn(id, _) => self.visit_goal(id, window, cx),
            InboxSource::Run(id, _) => self.visit_rule(id, window, cx),
            InboxSource::DocComment(doc, comment) => {
                self.go_to_doc_comment(doc, comment, window, cx);
            }
            InboxSource::Message {
                chat,
                message,
                parent,
            } => {
                let id = message;
                self.go_to_path(MessagePath { chat, parent, id }, window, cx);
            }
        }
    }

    /// Shows a task among the others of its project.
    fn show_in_project(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.workspace.read(cx).task(id);
        if let Some(project) = task.map(|task| task.project) {
            self.open_tasks(Scope::Project(project), window, cx);
            self.open_task(id, false, window, cx);
            if let Some(tasks) = self.tasks().cloned() {
                tasks.update(cx, |tasks, cx| tasks.select(id, cx));
            }
        }
    }

    /// Scrolls the open task to one of its comments.
    pub(super) fn reveal_comment(
        &self,
        comment: CommentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Panel::Task(panel)) = &self.panel {
            panel.update(cx, |panel, cx| panel.point_to_comment(comment, window, cx));
        }
    }

    fn go_to_doc_comment(
        &mut self,
        id: DocId,
        comment: DocCommentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.uncover(window, cx);
        self.open_doc(id, window, cx);
        if let Some(doc) = self.doc() {
            doc.update(cx, |doc, cx| doc.point_to_comment(comment, window, cx));
        }
    }

    // Later

    /// Offers the times people pick most, or any other in a calendar.
    fn ask_until(
        &mut self,
        item: InboxId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(home) = self.inbox.as_ref().map(|inbox| inbox.focus_handle(cx)) else {
            return;
        };
        let now = self.workspace.read(cx).now();
        let (tomorrow, monday) = now.next_mornings();
        let shell = cx.weak_entity();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let choice = |label: SharedString, until: Moment| {
                let shell = shell.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    // An error means the window closed.
                    _ = shell.update(cx, |shell, cx| shell.put_off(item, until, window, cx));
                })
            };
            let menu = menu
                .label(text("inbox.later"))
                .item(choice(text("inbox.in_an_hour"), now.plus_minutes(60)))
                .item(choice(plan_title(tomorrow, now), tomorrow));
            let menu = match monday {
                Some(monday) => menu.item(choice(plan_title(monday, now), monday)),
                None => menu,
            };
            let shell = shell.clone();
            let pick = PopupMenuItem::new(text("later.pick"));
            menu.separator().item(pick.on_click(move |_, window, cx| {
                let shell = shell.clone();
                // The menu first gives the keyboard back.
                window.defer(cx, move |window, cx| {
                    window.defer(cx, move |window, cx| {
                        // An error means the window closed.
                        _ = shell.update(cx, |shell, cx| {
                            shell.pick_until(item, at, window, cx);
                        });
                    });
                });
            }))
        });
        let clear = |this: &mut Self| this.time_picker = None;
        self.time_picker = Some(Floating::open(at, menu, window, cx, home, clear));
        cx.notify();
    }

    fn pick_until(
        &mut self,
        item: InboxId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(inbox) = &self.inbox {
            let home = inbox.focus_handle(cx);
            self.pick_time(Waiting::Item(item), at, home, window, cx);
        }
    }

    pub(super) fn put_off(
        &mut self,
        item: InboxId,
        until: Moment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(inbox) = &self.inbox {
            inbox.update(cx, |inbox, cx| inbox.put_off(item, until, window, cx));
        }
    }
}
