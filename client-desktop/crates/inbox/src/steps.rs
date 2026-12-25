//! What someone does with rows of the inbox, and how it is taken back.

use gpui_kit::{
    Context, Pixels, Point, ScrollStrategy, SharedString, Window, component::WindowExt,
};
use inupm_domain::{InboxId, Moment, Workspace};
use inupm_ui::{notice, plan_label, text, text_count, text_with, undo_button};

use crate::view::{Filter, InboxEvent, InboxView, Step};

/// Identifies the notification that offers undo.
struct Undone;

impl InboxView {
    pub(crate) fn toggle_read(&mut self, id: InboxId, cx: &mut Context<Self>) {
        let ids = self.items_with(id);
        self.update(cx, |workspace| {
            let is_unread = |id: &InboxId| {
                let item = workspace.inbox_item(*id);
                item.is_some_and(inupm_domain::InboxItem::is_unread)
            };
            if ids.iter().any(is_unread) {
                let changed = ids.iter().filter(|id| workspace.set_inbox_read(**id, true));
                changed.count() > 0
            } else {
                workspace.set_inbox_read(id, false)
            }
        });
    }

    /// Everything in the rows with nothing unread.
    pub(crate) fn read_items(&self) -> Vec<InboxId> {
        let rows = self.rows.iter().filter(|row| !row.is_unread);
        rows.flat_map(|row| row.items.iter().copied()).collect()
    }

    /// The row that takes the place of the selected one when these go.
    fn next_without(&self, ids: &[InboxId]) -> Option<InboxId> {
        let ix = self.selected_row()?;
        let (before, after) = self.rows.split_at(ix);
        let mut near = after.iter().chain(before.iter().rev());
        let row = near.find(|row| !ids.contains(&row.lead.id))?;
        Some(row.lead.id)
    }

    /// Does something that takes rows out of sight. When the selected one goes,
    /// the next one takes its place, so a whole inbox clears with one key.
    fn take_away(
        &mut self,
        ids: &[InboxId],
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Workspace) -> Step,
    ) -> Step {
        let is_selection_gone = self.selected.is_some_and(|id| ids.contains(&id));
        let next = self.next_without(ids);
        let step = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            edit(workspace)
        });
        self.arrange(cx);
        if is_selection_gone {
            self.select(next, cx);
        }
        step
    }

    /// Clears items and offers to undo it.
    pub(crate) fn clear(&mut self, ids: &[InboxId], window: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let count = ids.len() as u64;
        let step = self.take_away(ids, cx, |workspace| {
            workspace.set_inbox_cleared(ids, true);
            Step::Cleared(ids.to_vec())
        });
        let words = move || text_count("inbox.one_cleared", "inbox.cleared", count);
        self.offer_undo(step, words, window, cx);
    }

    /// Asks until when a row stays away, or brings back one that is away.
    pub(crate) fn put_off_or_wake(
        &mut self,
        id: InboxId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.filter != Filter::Later {
            cx.emit(InboxEvent::Later(id, at));
            return;
        }
        let ids = self.items_with(id);
        let step = self.take_away(&ids, cx, |workspace| Step::Moved(workspace.wake_up(&ids)));
        self.offer_undo(step, || text("inbox.is_back"), window, cx);
    }

    /// Keeps the row of an item out of sight until a time.
    pub fn put_off(
        &mut self,
        id: InboxId,
        until: Moment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.workspace.read(cx).now();
        if until <= now {
            return;
        }
        let ids = self.items_with(id);
        let step = self.take_away(&ids, cx, |workspace| {
            Step::Moved(workspace.snooze(&ids, until))
        });
        let when = plan_label(until, now);
        let words = move || text_with("inbox.put_off", "at", &when);
        self.offer_undo(step, words, window, cx);
    }

    /// The notification undoes only what it announces, even if it is pressed
    /// again while it fades.
    fn offer_undo(
        &mut self,
        step: Step,
        words: impl Fn() -> SharedString + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.undo.push(step.clone());
        let view = cx.weak_entity();
        let note = notice(words)
            .id::<Undone>()
            .action(undo_button("undo-clear", move |window, cx| {
                let (view, step) = (view.clone(), step.clone());
                // Undoing removes this notification, which must finish its own
                // update first.
                window.defer(cx, move |window, cx| {
                    // An error means the window closed.
                    _ = view.update(cx, |view, cx| view.restore(&step, window, cx));
                });
            }))
            .autohide(true);
        window.push_notification(note, cx);
    }

    /// Takes back what happened last.
    pub(crate) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(step) = self.undo.last().cloned() {
            self.restore(&step, window, cx);
        }
    }

    /// Takes back one step, unless that already happened.
    fn restore(&mut self, step: &Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.undo.iter().rposition(|other| other == step) else {
            return;
        };
        self.undo.remove(ix);
        let ids: Vec<_> = match step {
            Step::Cleared(ids) => ids.clone(),
            Step::Moved(before) => before.iter().map(|item| item.id).collect(),
        };
        self.update(cx, |workspace| match step {
            Step::Cleared(ids) => workspace.set_inbox_cleared(ids, false),
            Step::Moved(before) => workspace.restore_news(before),
        });
        window.remove_notification::<Undone>(cx);
        let row = self.rows.iter().position(|row| ids.contains(&row.lead.id));
        if let Some(ix) = row {
            let id = self.rows[ix].lead.id;
            self.selected = Some(id);
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.emit(InboxEvent::Restored(id));
        }
    }
}
