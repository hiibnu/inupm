//! What commands do to the inbox in a view, also those that read something
//! elsewhere. The rules are in `backend/docs/ARCHITECTURE.md`, section 50.

use std::sync::Arc;

use inupm_protocol as wire;
use wire::{Command, InboxItem, InboxItemId, InboxReason, InboxSource, Seq, Timestamp};

use super::{
    inbox::{mention_in, subject_of},
    view::View,
};
use crate::TaskStatus;

impl View {
    /// Tells whether the command is about the inbox alone.
    pub(super) fn apply_inbox(&mut self, command: &Command, made: Timestamp) -> bool {
        match command {
            Command::ReadInbox { about, up_to } => {
                let is_meant =
                    |it: &InboxItem| subject_of(it.source) == *about && it.raised <= *up_to;
                self.change_items(is_meant, |it| it.is_read = true);
            }
            Command::MarkInbox {
                items,
                is_read,
                up_to,
            } => self.change_named(items, *up_to, |it| it.is_read = *is_read),
            Command::ClearInbox {
                items,
                is_cleared,
                up_to,
            } => self.change_named(items, *up_to, |it| it.is_cleared = *is_cleared),
            Command::PutOff {
                items,
                until,
                up_to,
            } => self.change_named(items, *up_to, |it| put_off(it, *until, made)),
            _ => return false,
        }
        true
    }

    /// Whoever reads a conversation or a thread has read what the inbox says
    /// about it.
    pub(super) fn read_along(&mut self, command: &Command) {
        // What is not here is older than everything that is.
        let is_seen = |view: &Self, message: wire::MessageId, seen: wire::Position| {
            let line = view.line(message.into());
            line.is_none_or(|it| it.position().is_some_and(|at| at <= seen.0))
        };
        let read: Vec<_> = match command {
            Command::MarkRead { conversation, seen } => {
                let chat = self.chat_id(*conversation);
                if let Some(chat) = self.chats.get_mut(&chat.into()) {
                    chat.has_read_mentions = true;
                }
                let items = self.inbox.items.values();
                let items = items.filter(|it| !it.is_read && mention_in(it) == Some(chat));
                let is_up_to = |it: &&InboxItem| match it.source {
                    InboxSource::Message { message, .. } => is_seen(self, message, *seen),
                    _ => false,
                };
                items.filter(is_up_to).map(|it| it.id).collect()
            }
            Command::MarkThreadRead { thread, seen } => {
                let about = wire::InboxSubject::Thread { message: *thread };
                let items = self.inbox.items.values();
                let items = items.filter(|it| !it.is_read && subject_of(it.source) == about);
                let is_up_to = |it: &&InboxItem| match it.source {
                    InboxSource::Message { message, .. } => is_seen(self, message, *seen),
                    _ => false,
                };
                items.filter(is_up_to).map(|it| it.id).collect()
            }
            _ => return,
        };
        if !read.is_empty() {
            self.change_named(&read, Seq(u64::MAX), |it| it.is_read = true);
        }
    }

    fn change_named(&mut self, items: &[InboxItemId], up_to: Seq, change: impl Fn(&mut InboxItem)) {
        self.change_items(|it| it.raised <= up_to && items.contains(&it.id), change);
    }

    fn change_items(
        &mut self,
        is_meant: impl Fn(&InboxItem) -> bool,
        change: impl Fn(&mut InboxItem),
    ) {
        if self.inbox.items.values().any(&is_meant) {
            let items = Arc::make_mut(&mut self.inbox).items.values_mut();
            items.filter(|it| is_meant(it)).for_each(change);
        }
    }

    /// Whether the queue did nothing that makes the server take an item back:
    /// what it is about was deleted, or its date says nothing any more.
    pub(super) fn has_source(&self, item: &InboxItem) -> bool {
        let has_task = |task: wire::TaskId| !self.gone_tasks.contains_key(&task.into());
        match item.source {
            InboxSource::Message { message, .. } => !self.gone_lines.contains_key(&message.into()),
            InboxSource::Comment { task, comment, .. } => {
                has_task(task) && !self.gone_comments.contains_key(&comment)
            }
            InboxSource::Task { task, .. } => {
                let is_date = matches!(item.reason, InboxReason::Due | InboxReason::Overdue);
                let is_open = |it: &Arc<wire::Task>| {
                    it.owner.get() == self.me.0 && self.status(it) != TaskStatus::Done
                };
                let known = self.tasks.get(&task.into());
                has_task(task) && (!is_date || known.is_none_or(is_open))
            }
            InboxSource::Approval { approval } => self.has_approval(approval, item.reason),
            InboxSource::DocComment { doc, comment, .. } => {
                !self.gone_docs.contains_key(&doc) && !self.gone_doc_comments.contains_key(&comment)
            }
            InboxSource::CheckIn { goal, check_in } => {
                !self.gone_goals.contains_key(&goal) && !self.gone_check_ins.contains_key(&check_in)
            }
            InboxSource::Rule { .. } => true,
            InboxSource::Unknown => false,
        }
    }
}

fn put_off(item: &mut InboxItem, until: Option<Timestamp>, made: Timestamp) {
    match until {
        Some(until) if until > made => {
            (item.later, item.is_read) = (Some(until), false);
        }
        Some(until) => {
            (item.later, item.shown_at, item.is_read) = (None, until, false);
        }
        None => (item.later, item.shown_at) = (None, item.at),
    }
}
