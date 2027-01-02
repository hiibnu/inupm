//! The part of the inbox that a copy holds: the items that came, for each list
//! how far it is here, and the numbers of the server. See
//! `backend/docs/ARCHITECTURE.md`, sections 49 to 52.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    Comment, CommentId, ConversationId, InboxCount, InboxCounts, InboxFilter, InboxItem,
    InboxItemId, InboxPlace, InboxReason, InboxSource, InboxStretch, InboxSubject, MessageId,
    Record, Scope, Timestamp,
};

/// Every list, in the order that a file has them.
pub(super) const LISTS: [InboxFilter; 4] = [
    InboxFilter::All,
    InboxFilter::Mentions,
    InboxFilter::Tasks,
    InboxFilter::Later,
];

/// What a row of the inbox is about.
pub(super) fn subject_of(source: InboxSource) -> InboxSubject {
    match source {
        InboxSource::Message {
            message, thread, ..
        } => InboxSubject::Thread {
            message: thread.unwrap_or(message),
        },
        InboxSource::Task { task, .. } | InboxSource::Comment { task, .. } => {
            InboxSubject::Task { task }
        }
        InboxSource::Approval { approval } => InboxSubject::Approval { approval },
        InboxSource::DocComment { doc, .. } => InboxSubject::Doc { doc },
        InboxSource::CheckIn { goal, .. } => InboxSubject::Goal { goal },
        InboxSource::Rule { rule, .. } => InboxSubject::Rule { rule },
        InboxSource::Unknown => InboxSubject::Unknown,
    }
}

fn message_of(source: InboxSource) -> Option<(MessageId, Option<MessageId>)> {
    match source {
        InboxSource::Message {
            message, thread, ..
        } => Some((message, thread)),
        _ => None,
    }
}

fn comment_of(source: InboxSource) -> Option<CommentId> {
    match source {
        InboxSource::Comment { comment, .. } => Some(comment),
        _ => None,
    }
}

/// Whether this version can show it at all.
fn is_known(item: &InboxItem) -> bool {
    item.reason != InboxReason::Unknown && item.source != InboxSource::Unknown
}

pub(super) fn is_unread(item: &InboxItem) -> bool {
    !item.is_read && !item.is_cleared
}

/// Whether it is out of sight until a time. `now` is missing for what the
/// server says, which waits until the server brings it back.
pub(super) fn waits(item: &InboxItem, now: Option<Timestamp>) -> bool {
    item.later
        .is_some_and(|later| now.is_none_or(|now| later > now))
}

/// Something in the timeline of a conversation calls the reader: words, or someone
/// whose call they missed. Mentions in threads are read there.
pub(super) fn mention_in(item: &InboxItem) -> Option<ConversationId> {
    match item.source {
        InboxSource::Message {
            conversation,
            thread: None,
            ..
        } if matches!(item.reason, InboxReason::Mention | InboxReason::MissedCall) => {
            Some(conversation)
        }
        _ => None,
    }
}

/// A row of one list.
#[derive(Clone, Debug)]
pub(super) struct Row<'a> {
    pub place: InboxPlace,
    /// The first of its items that is no reaction, or else the first.
    pub lead: &'a InboxItem,
    pub is_unread: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Inbox {
    pub items: BTreeMap<InboxItemId, InboxItem>,
    pub counts: Option<InboxCounts>,
    /// Without one for a list, no page of it came yet.
    ends: Vec<InboxStretch>,
    /// Items from before a snapshot, which only count until the page comes that
    /// would have them.
    old: HashSet<InboxItemId>,
    /// The comments that the items are about.
    pub said: BTreeMap<CommentId, Arc<Comment>>,
}

/// What of it a file has besides the records.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Kept {
    #[serde(default)]
    ends: Vec<InboxStretch>,
    #[serde(default)]
    old: Vec<InboxItemId>,
}

impl Inbox {
    pub fn kept(&self) -> Kept {
        Kept {
            ends: self.ends.clone(),
            old: self.old.iter().copied().collect(),
        }
    }

    pub fn go_on(&mut self, kept: Kept) {
        self.ends = kept.ends;
        self.old = kept.old.into_iter().collect();
    }

    pub fn records(&self) -> impl Iterator<Item = Record> {
        let counts = self.counts.map(Record::InboxCounts);
        let items = self.items.values().cloned().map(Record::InboxItem);
        let said = self.said.values();
        let said = said.map(|it| Record::Comment(Comment::clone(it)));
        counts.into_iter().chain(items).chain(said)
    }

    // What the server says

    pub fn put(&mut self, item: InboxItem) {
        self.old.remove(&item.id);
        self.items.insert(item.id, item);
    }

    pub fn remove(&mut self, id: InboxItemId) {
        if self.items.remove(&id).is_some() {
            self.forget_words();
        }
    }

    pub fn lose(&mut self, scope: Scope) {
        if scope == Scope::Own {
            self.counts = None;
        }
        self.items.retain(|_, item| item.source.scope() != scope);
        self.forget_words();
    }

    /// Takes in a comment if an item is about it.
    pub fn hear(&mut self, comment: &Comment) {
        if self.is_about(comment.id) {
            self.said.insert(comment.id, Arc::new(comment.clone()));
        }
    }

    pub fn is_about(&self, id: CommentId) -> bool {
        self.items
            .values()
            .any(|it| comment_of(it.source) == Some(id))
    }

    fn forget_words(&mut self) {
        if self.said.is_empty() {
            return;
        }
        let items = self.items.values();
        let about: HashSet<_> = items.filter_map(|it| comment_of(it.source)).collect();
        self.said.retain(|id, _| about.contains(id));
    }

    /// Something came into sight whose items nobody told.
    pub fn forget_ends(&mut self) {
        self.ends.clear();
    }

    /// Shows what was here before a snapshot until the first page came.
    pub fn keep_from(&mut self, before: &Self, is_in_sight: impl Fn(Scope) -> bool) {
        let items = before.items.values();
        let items = items.filter(|it| is_in_sight(it.source.scope()));
        self.items = items.map(|it| (it.id, it.clone())).collect();
        self.said.clone_from(&before.said);
        self.forget_words();
        self.old = self.items.keys().copied().collect();
    }

    pub fn end(&self, list: InboxFilter) -> Option<&InboxStretch> {
        self.ends.iter().find(|it| it.filter == list)
    }

    /// Where the next page of a list begins.
    pub fn next(&self, list: InboxFilter) -> Option<InboxPlace> {
        self.end(list)?.next
    }

    /// Takes in what a page proves, whose items are in here already. One that
    /// goes on from `before` is of no use if something else is held by now.
    pub fn take(&mut self, stretch: InboxStretch, before: Option<InboxPlace>) {
        if before.is_some() && self.next(stretch.filter) != before {
            return;
        }
        let is_later = stretch.filter == InboxFilter::Later;
        if is_later || stretch.filter == InboxFilter::All {
            let old = &mut self.old;
            self.items.retain(|id, item| {
                let is_over = waits(item, None) == is_later && old.remove(id);
                !is_over
            });
            self.forget_words();
        }
        self.ends.retain(|it| it.filter != stretch.filter);
        self.ends.push(stretch);
        self.ends
            .sort_by_key(|it| LISTS.iter().position(|list| *list == it.filter));
    }

    // Rows

    /// Every row of a list that can be told from what is here, also of what is
    /// after the end of it. The first one first.
    pub fn rows(
        &self,
        list: InboxFilter,
        now: Option<Timestamp>,
        is_shown: impl Fn(&InboxItem) -> bool,
    ) -> Vec<Row<'_>> {
        let is_in = |item: &InboxItem| {
            let is_waiting = waits(item, now);
            let fits = match list {
                InboxFilter::All => !is_waiting,
                InboxFilter::Mentions => !is_waiting && item.reason == InboxReason::Mention,
                InboxFilter::Tasks => {
                    let is_work = matches!(subject_of(item.source), InboxSubject::Task { .. });
                    !is_waiting && is_work
                }
                InboxFilter::Later => is_waiting,
                InboxFilter::Unknown => false,
            };
            fits && !item.is_cleared && is_known(item) && is_shown(item)
        };
        let items = self.items.values().filter(|it| is_in(it));
        let mut items: Vec<_> = items.map(|it| (place_in(list, it), it)).collect();
        if list == InboxFilter::Later {
            items.sort_unstable_by_key(|(place, _)| (place.at, Reverse(place.item)));
        } else {
            items.sort_unstable_by_key(|(place, _)| Reverse(*place));
        }
        let mut rows: Vec<Row<'_>> = Vec::new();
        let mut known = HashMap::new();
        for (place, item) in items {
            let ix = *known
                .entry(subject_of(item.source))
                .or_insert_with(|| rows.len());
            let Some(row) = rows.get_mut(ix) else {
                rows.push(Row {
                    place,
                    lead: item,
                    is_unread: is_unread(item),
                });
                continue;
            };
            row.is_unread |= is_unread(item);
            if row.lead.reason == InboxReason::Reaction && item.reason != InboxReason::Reaction {
                row.lead = item;
            }
        }
        rows
    }

    /// Whether a row is in the part of its list that is here.
    pub fn is_here(&self, list: InboxFilter, place: InboxPlace) -> bool {
        self.next(list).is_none_or(|next| {
            if list == InboxFilter::Later {
                (place.at, Reverse(place.item)) <= (next.at, Reverse(next.item))
            } else {
                place >= next
            }
        })
    }

    /// Unread mentions by conversation, without those that wait.
    pub fn mentions(
        &self,
        now: Option<Timestamp>,
        is_shown: impl Fn(&InboxItem) -> bool,
    ) -> HashMap<ConversationId, u32> {
        let mut found = HashMap::new();
        for item in self.items.values() {
            if let Some(chat) = mention_in(item)
                && is_unread(item)
                && !waits(item, now)
                && is_shown(item)
            {
                *found.entry(chat).or_default() += 1;
            }
        }
        found
    }

    /// The messages that the items need, with the beginnings of their threads.
    pub fn messages(&self) -> HashSet<MessageId> {
        let items = self.items.values().filter(|it| !it.is_cleared);
        let messages = items.filter_map(|it| message_of(it.source));
        messages
            .flat_map(|(message, thread)| [Some(message), thread])
            .flatten()
            .collect()
    }

    /// What the rows of a list have to say and nobody here knows.
    pub fn gaps(
        &self,
        list: InboxFilter,
        has: impl Fn(MessageId) -> bool,
    ) -> (Vec<MessageId>, Vec<CommentId>) {
        let rows = self.rows(list, None, |_| true);
        let rows = rows.iter().filter(|it| self.is_here(list, it.place));
        self.unknown(rows.map(|it| it.lead.source), has)
    }

    /// The same for some sources.
    pub fn unknown(
        &self,
        sources: impl Iterator<Item = InboxSource>,
        has: impl Fn(MessageId) -> bool,
    ) -> (Vec<MessageId>, Vec<CommentId>) {
        let (mut messages, mut comments) = (Vec::new(), Vec::new());
        for source in sources {
            if let Some((message, _)) = message_of(source)
                && !has(message)
            {
                messages.push(message);
            }
            comments.extend(comment_of(source).filter(|id| !self.said.contains_key(id)));
        }
        (messages, comments)
    }
}

/// Where a list has an item. One whose time came before the server heard of it
/// stands where it will be put.
pub(super) fn place_in(list: InboxFilter, item: &InboxItem) -> InboxPlace {
    let at = match item.later {
        Some(later) if list == InboxFilter::Later => later,
        Some(later) => later.max(item.shown_at),
        None => item.shown_at,
    };
    InboxPlace { at, item: item.id }
}

pub(super) fn count_in(counts: InboxCounts, list: InboxFilter) -> InboxCount {
    match list {
        InboxFilter::All => counts.all,
        InboxFilter::Mentions => counts.mentions,
        InboxFilter::Tasks => counts.tasks,
        InboxFilter::Later => counts.later,
        InboxFilter::Unknown => InboxCount::default(),
    }
}
