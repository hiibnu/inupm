//! Sections 49 to 54: who gets which item, what a member does with them, and
//! the clock. Written from the contract alone.

use inupm_protocol::{
    ApprovalId, CheckInId, CommentId, DocCommentId, InboxCount, InboxCounts, InboxFilter,
    InboxItem, InboxItemId, InboxPlace, InboxReason, InboxSource, InboxStretch, InboxSubject, Load,
    Page, RunId, Timestamp,
};

use super::*;
use crate::called;

const DAY: i64 = 86_400_000;
const ZONE: i64 = 420 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Class {
    Words,
    Reaction,
    Assigned,
    Date,
    Asked,
    Answered,
    CheckIn,
    Told,
    Missed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum About {
    Message(MessageId),
    Task(TaskId),
    Comment(CommentId),
    Approval(ApprovalId),
    DocComment(DocCommentId),
    CheckIn(CheckInId),
    Run(RunId),
}

#[derive(Clone, Debug)]
pub(super) struct Row {
    of: MemberId,
    about: About,
    class: Class,
    for_day: Option<i32>,
    pub it: InboxItem,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Post {
    pub is_on: bool,
    rows: Vec<Row>,
    /// Whenever something was new to someone.
    raises: Vec<(MemberId, About)>,
    told_on: i32,
}

/// What decides about the date item of a task.
type DateOf = (MemberId, Option<i32>, bool);

fn morning(day: i32) -> Timestamp {
    Timestamp::from_unix_millis(i64::from(day) * DAY + 8 * 3_600_000 - ZONE)
}

fn last_morning(now: Timestamp) -> i32 {
    let hours = now.unix_millis() + ZONE - 8 * 3_600_000;
    i32::try_from(hours.div_euclid(DAY)).expect("soon")
}

fn subject(source: InboxSource) -> InboxSubject {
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
        InboxSource::Unknown => unreachable!("the server makes none"),
    }
}

/// By name, or for a call that they missed.
fn calls_them(it: &InboxItem) -> bool {
    matches!(it.reason, InboxReason::Mention | InboxReason::MissedCall)
}

fn is_in(filter: InboxFilter, it: &InboxItem) -> bool {
    let fits = match filter {
        InboxFilter::All => it.later.is_none(),
        InboxFilter::Mentions => it.later.is_none() && it.reason == InboxReason::Mention,
        InboxFilter::Tasks => {
            it.later.is_none() && matches!(subject(it.source), InboxSubject::Task { .. })
        }
        InboxFilter::Later => it.later.is_some(),
        InboxFilter::Unknown => false,
    };
    fits && !it.is_cleared
}

/// Rows with their place, the first one first.
fn rows_of(filter: InboxFilter, items: &[InboxItem]) -> Vec<(InboxPlace, Vec<InboxItem>)> {
    let is_later = filter == InboxFilter::Later;
    let mut items: Vec<_> = items.iter().filter(|it| is_in(filter, it)).collect();
    items.sort_by(|a, b| {
        let by_time = if is_later {
            a.later.cmp(&b.later)
        } else {
            b.shown_at.cmp(&a.shown_at)
        };
        by_time.then(b.id.cmp(&a.id))
    });
    let mut rows: Vec<(InboxPlace, Vec<InboxItem>)> = Vec::new();
    for item in items {
        let same =
            |row: &&mut (_, Vec<InboxItem>)| subject(row.1[0].source) == subject(item.source);
        if let Some(row) = rows.iter_mut().find(same) {
            row.1.push(item.clone());
            continue;
        }
        let at = item.later.unwrap_or(item.shown_at);
        rows.push((InboxPlace { at, item: item.id }, vec![item.clone()]));
    }
    rows
}

impl Server {
    /// One that knows everything of step 5.
    pub fn with_inbox() -> Self {
        let mut server = Self::with_own();
        server.learn_inbox();
        server.epoch = Epoch::from_bytes([1; 16]);
        server
    }

    /// The server gets a new version while everyone goes on.
    pub fn learn_inbox(&mut self) {
        self.capabilities.extend([
            Capability::Inbox,
            Capability::Threads,
            Capability::Reactions,
            Capability::Approvals,
        ]);
        self.data.post.is_on = true;
        self.data.post.told_on = last_morning(real_time()) - 1;
        self.epoch = Epoch::from_bytes([3; 16]);
    }

    /// Everything of the worker: messages that wait, the mornings, what comes
    /// back, and pauses that are over.
    pub fn tick(&mut self) {
        self.work_off();
        let data = &mut self.data;
        let before = data.events.len();
        data.seq += 1;
        data.tell_dates();
        data.wake();
        data.end_pauses();
        if data.events.len() == before {
            data.seq -= 1;
        }
    }

    pub fn items(&self, of: u64) -> Vec<InboxItem> {
        self.data.items(member(of))
    }

    /// Reasons and who caused them, for what one person can see.
    pub fn reasons(&self, of: u64) -> Vec<(InboxReason, u64)> {
        let mut items = self.items(of);
        items.sort_by_key(|it| it.id);
        items.iter().map(|it| (it.reason, it.from.get())).collect()
    }

    /// Whether someone was told anything at all, also what is gone by now.
    pub fn ever_told(&self, of: u64) -> usize {
        let rows = self.data.post.rows.iter();
        rows.filter(|it| it.of == member(of)).count()
    }

    /// How often something about this message, task, or comment was new.
    pub fn raises(&self, of: u64, about: u64) -> usize {
        let all = self.data.post.raises.iter();
        let id = |it: About| match it {
            About::Message(id) => id.get(),
            About::Task(id) => id.get(),
            About::Comment(id) => id.get(),
            About::Approval(id) => id.get(),
            About::DocComment(id) => id.get(),
            About::CheckIn(id) => id.get(),
            About::Run(id) => id.get(),
        };
        all.filter(|it| (it.0, id(it.1)) == (member(of), about))
            .count()
    }

    /// Adds what this delivery says about items and their numbers.
    pub(super) fn tell_items(&self, me: MemberId, news: &[&Event], delivery: &mut Delivery) {
        let data = &self.data;
        let mut wanted = BTreeSet::new();
        let mut has_counts = false;
        for event in news {
            let mut scopes = [event.before, event.after].into_iter().flatten();
            let is_mine = event.member.is_none_or(|it| it == me);
            let What::Record(key) = event.what else {
                has_counts |= is_mine;
                continue;
            };
            if !is_mine || !scopes.any(|it| data.sees(me, it)) {
                continue;
            }
            let own = data.post.rows.iter().filter(|it| it.of == me);
            let about = |row: &&Row| match key {
                RecordKey::Message { id } => row.about == About::Message(id),
                RecordKey::Comment { id } => row.about == About::Comment(id),
                RecordKey::Task { id } => match row.about {
                    About::Task(task) => task == id,
                    About::Comment(it) => data.comment_task(it) == id,
                    _ => false,
                },
                RecordKey::Approval { id } => row.about == About::Approval(id),
                RecordKey::DocComment { id } => row.about == About::DocComment(id),
                RecordKey::Doc { id } => {
                    let about = |it| data.doc_comment(it).doc == id;
                    matches!(row.about, About::DocComment(it) if about(it))
                }
                RecordKey::CheckIn { id } => row.about == About::CheckIn(id),
                RecordKey::Goal { id } => {
                    matches!(row.about, About::CheckIn(it) if data.check_in(it).goal == id)
                }
                RecordKey::InboxItem { id } => row.it.id == id,
                _ => false,
            };
            wanted.extend(own.clone().filter(about).map(|it| it.it.id));
            if let RecordKey::Project { id } = key {
                let is_date = |row: &&Row| {
                    row.class == Class::Date && data.source_of(row).scope() == Scope::Project { id }
                };
                has_counts |= own.clone().any(|it| is_date(&it));
            }
        }
        let living = data.items(me);
        let told = living.iter().filter(|it| wanted.contains(&it.id));
        let subjects: Vec<_> = told.map(|it| subject(it.source)).collect();
        for item in &living {
            if subjects.contains(&subject(item.source)) {
                delivery.records.push(Record::InboxItem(item.clone()));
            }
        }
        let gone = wanted
            .iter()
            .filter(|id| !living.iter().any(|it| it.id == **id));
        let gone = gone.map(|id| RecordKey::InboxItem { id: *id });
        delivery.removed.extend(gone);
        let rows = data
            .post
            .rows
            .iter()
            .filter(|it| wanted.contains(&it.it.id));
        let mut chats: BTreeSet<_> = rows
            .filter_map(|row| match data.source_of(row) {
                InboxSource::Message { conversation, .. } => Some(conversation),
                _ => None,
            })
            .collect();
        for record in &delivery.records {
            if let Record::ReadMark(mark) = record {
                chats.remove(&mark.conversation);
            }
        }
        for conversation in chats {
            let mark = data.load(me, RecordKey::ReadMark { conversation });
            let mark = mark.filter(|it| data.sees(me, it.scope()));
            delivery.records.extend(mark);
        }
        if has_counts || !wanted.is_empty() {
            delivery.records.push(Record::InboxCounts(data.counts(me)));
        }
    }

    pub(super) fn inbox_page(&self, me: MemberId, load: &Load, page: &mut Page) {
        let data = &self.data;
        let mut keys = Vec::new();
        match load {
            Load::Inbox { filter, before } => {
                let mut rows = rows_of(*filter, &data.items(me));
                if let Some(before) = before {
                    rows.retain(|(place, _)| {
                        if *filter == InboxFilter::Later {
                            place.at > before.at
                                || place.at == before.at && place.item < before.item
                        } else {
                            place < before
                        }
                    });
                }
                let has_more = rows.len() > self.rows_in_page;
                rows.truncate(self.rows_in_page);
                let next = rows.last().filter(|_| has_more).map(|it| it.0);
                let filter = *filter;
                page.inbox = Some(InboxStretch { filter, next });
                for (_, items) in &rows {
                    let is_loud = |it: &&InboxItem| it.reason != InboxReason::Reaction;
                    let face = items.iter().find(is_loud).unwrap_or(&items[0]);
                    match face.source {
                        InboxSource::Message {
                            message, thread, ..
                        } => keys.extend(
                            [Some(message), thread]
                                .into_iter()
                                .flatten()
                                .map(|id| RecordKey::Message { id }),
                        ),
                        InboxSource::Comment { comment, .. } => {
                            keys.push(RecordKey::Comment { id: comment });
                        }
                        _ => {}
                    }
                    let items = items.iter().cloned().map(Record::InboxItem);
                    page.records.extend(items);
                }
            }
            Load::Messages { messages } => {
                for id in messages {
                    let kept = data.messages.get(id);
                    let root = kept.and_then(|it| it.it.reply).map(|it| it.thread);
                    keys.extend(root.map(|id| RecordKey::Message { id }));
                    keys.push(RecordKey::Message { id: *id });
                }
            }
            Load::Latest { lane } => {
                let scope = Scope::Conversation {
                    id: lane.conversation,
                };
                if let Some(thread) = lane.thread.filter(|_| data.sees(me, scope)) {
                    page.stretches.push(wire::Stretch {
                        lane: *lane,
                        from: Position(1),
                        to: None,
                    });
                    keys.push(RecordKey::Message { id: thread });
                    let replies = data.replies_to(thread);
                    keys.extend(replies.map(|it| RecordKey::Message { id: it.id }));
                }
            }
            _ => return,
        }
        let mut seen = BTreeSet::new();
        keys.retain(|it| seen.insert(*it));
        let records = keys.into_iter().filter_map(|key| data.load(me, key));
        let records = records.filter(|it| data.sees(me, it.scope()));
        page.records.extend(records);
    }
}

impl Data {
    // What is there

    fn comment_task(&self, id: CommentId) -> TaskId {
        self.comment_row(id).it.task
    }

    fn named(&self, row: &Row) -> InboxItem {
        let mut item = row.it.clone();
        match row.about {
            About::Run(run) => {
                let (_, rule, text) = self.told_in(row.of, run);
                (item.rule, item.text) = (Some(rule), text);
            }
            About::Message(id) => {
                let rule = self.messages[&id].it.rule.as_ref();
                item.rule = rule.map(|it| self.by_rule(it.id));
            }
            _ => {}
        }
        item
    }

    fn source_of(&self, row: &Row) -> InboxSource {
        let project = |task: TaskId| self.tasks[&task].it.project;
        match row.about {
            About::Message(message) => {
                let it = &self.messages[&message].it;
                InboxSource::Message {
                    conversation: it.conversation,
                    message,
                    thread: it.reply.map(|it| it.thread),
                }
            }
            About::Approval(approval) => InboxSource::Approval { approval },
            About::DocComment(comment) => {
                let it = self.doc_comment(comment);
                InboxSource::DocComment {
                    doc: it.doc,
                    home: it.home,
                    comment,
                }
            }
            About::CheckIn(check_in) => InboxSource::CheckIn {
                goal: self.check_in(check_in).goal,
                check_in,
            },
            About::Run(run) => self.told_in(row.of, run).0,
            About::Task(task) => InboxSource::Task {
                task,
                project: project(task),
            },
            About::Comment(comment) => {
                let task = self.comment_task(comment);
                InboxSource::Comment {
                    task,
                    project: project(task),
                    comment,
                }
            }
        }
    }

    fn date_of(&self, id: TaskId) -> DateOf {
        let kept = &self.tasks[&id];
        let is_done = self.work.kind(kept.it.stage) == StageKind::Done;
        let is_archived = self.projects[&kept.it.project].0.is_archived;
        let is_open = !kept.is_deleted && !is_done && !is_archived;
        let due = kept.it.dates.due.map(|it| it.day.get());
        (kept.it.owner, due, is_open)
    }

    fn is_living(&self, row: &Row) -> bool {
        let is_there = match row.about {
            About::Message(id) => !self.messages[&id].is_deleted,
            About::Task(id) => !self.tasks[&id].is_deleted,
            About::Approval(id) => self.asked.all.contains_key(&id),
            About::DocComment(id) => self.has_doc_comment(id),
            About::CheckIn(id) => self.has_check_in(id),
            About::Run(_) => true,
            About::Comment(id) => {
                !self.comment_row(id).is_deleted && !self.tasks[&self.comment_task(id)].is_deleted
            }
        };
        let is_so = match (row.class, row.about) {
            (Class::Reaction, about) => self.reacted(about).iter().any(|it| *it != row.of),
            (Class::Date, About::Task(id)) => self.date_of(id) == (row.of, row.for_day, true),
            (Class::Asked, About::Approval(id)) if is_there => {
                was_turn(&self.asked.all[&id], row.of)
            }
            (Class::Answered, About::Approval(id)) if is_there => {
                let mut people = self.asked.all[&id].approvers.iter();
                people.any(|it| it.answer.is_some())
            }
            _ => true,
        };
        is_there && is_so
    }

    fn reacted(&self, about: About) -> Vec<MemberId> {
        let reactions = match about {
            About::Message(id) => &self.messages[&id].it.reactions,
            About::Comment(id) => &self.comment_row(id).it.reactions,
            _ => return Vec::new(),
        };
        reactions.iter().flat_map(|it| it.by.clone()).collect()
    }

    /// Everything that is a record for someone.
    fn items(&self, me: MemberId) -> Vec<InboxItem> {
        if !self.post.is_on {
            return Vec::new();
        }
        let own = self.post.rows.iter();
        let own = own.filter(|it| it.of == me && self.is_living(it));
        let own = own.map(|row| InboxItem {
            source: self.source_of(row),
            ..self.named(row)
        });
        own.filter(|it| self.sees(me, it.source.scope())).collect()
    }

    pub(super) fn counts(&self, me: MemberId) -> InboxCounts {
        let items = self.items(me);
        let count = |filter| {
            let rows = rows_of(filter, &items);
            let unread = rows.iter().filter(|it| it.1.iter().any(|it| !it.is_read));
            InboxCount {
                rows: u32::try_from(rows.len()).expect("few"),
                unread: u32::try_from(unread.count()).expect("few"),
            }
        };
        InboxCounts {
            all: count(InboxFilter::All),
            mentions: count(InboxFilter::Mentions),
            tasks: count(InboxFilter::Tasks),
            later: count(InboxFilter::Later),
        }
    }

    pub(super) fn mentions_in(&self, me: MemberId, chat: ConversationId) -> u32 {
        let items = self.items(me).into_iter().filter(|it| {
            let is_there = matches!(it.source, InboxSource::Message {
                conversation, thread: None, ..
            } if conversation == chat);
            is_there && calls_them(it) && it.later.is_none() && !it.is_read
        });
        u32::try_from(items.count()).expect("few")
    }

    // Making

    fn note_item(&mut self, ix: usize) {
        let row = &self.post.rows[ix];
        let (of, id) = (row.of, row.it.id);
        let scope = Some(self.source_of(row).scope());
        let key = RecordKey::InboxItem { id };
        self.note_for(Some(of), What::Record(key), scope, scope);
    }

    pub(super) fn raise(
        &mut self,
        of: MemberId,
        (about, class): (About, Class),
        reason: InboxReason,
        from: MemberId,
        at: Timestamp,
    ) -> usize {
        let raised = Seq(self.seq);
        let known = self.post.rows.iter();
        let known = known
            .enumerate()
            .find(|(_, it)| (it.of, it.about, it.class) == (of, about, class));
        let ix = known.map_or(self.post.rows.len(), |it| it.0);
        let id = known.map_or_else(
            || InboxItemId::new(ix as u64 + 1).expect("an ID"),
            |it| it.1.it.id,
        );
        let row = Row {
            of,
            about,
            class,
            for_day: None,
            it: InboxItem {
                id,
                reason,
                source: InboxSource::Unknown,
                from,
                at,
                raised,
                shown_at: at,
                later: None,
                is_read: false,
                is_cleared: false,
                rule: None,
                text: String::new(),
            },
        };
        if ix == self.post.rows.len() {
            self.post.rows.push(row);
        } else {
            self.post.rows[ix] = row;
        }
        self.post.raises.push((of, about));
        self.note_item(ix);
        ix
    }

    pub(super) fn miss_call(&mut self, by: MemberId, of: MemberId, chat: ConversationId) {
        let id = MessageId::new((1 << 53) + self.messages.len() as u64).expect("below the limit");
        let now = real_time();
        let call = wire::Call {
            id,
            conversation: chat,
            by,
            meeting: None,
            state: wire::CallState::Unanswered,
            started: now,
            ended: Some(now),
            people: Vec::new(),
            guests: vec![by],
        };
        let line = wire::ChatLine::Call { call };
        self.say(by, id, chat, MessageContent::Line { line });
        let about = (About::Message(id), Class::Missed);
        self.raise(of, about, InboxReason::MissedCall, by, now);
    }

    /// Whom words call among some people.
    pub(super) fn called(
        &self,
        by: MemberId,
        text: &str,
        among: &[MemberId],
    ) -> BTreeSet<MemberId> {
        let mut names: Vec<_> = self.members.values().filter(|it| it.is_active).collect();
        names.sort_by_key(|it| it.id);
        let mut people: Vec<_> = names
            .iter()
            .map(|it| ((0, it.id.get()), &*it.name))
            .collect();
        let teams = self.living_teams();
        people.extend(teams.iter().map(|it| ((1, it.id.get()), &*it.name)));
        people.extend([((2, 0), "sini"), ((2, 0), "here")]);
        let (found, is_everyone) = called(text, &people);
        let folded = text.to_lowercase();
        let is_called = |id: &MemberId| {
            let is_away = self.members[id].profile.availability == wire::Availability::Away;
            let is_named = found.iter().any(|it| match it {
                (0, member) => *member == id.get(),
                (1, team) => teams
                    .iter()
                    .any(|it| it.id.get() == *team && it.members.contains(id)),
                _ => !is_away,
            });
            let settings = self.own.settings.get(id);
            let mut words = settings.iter().flat_map(|it| &it.keywords);
            is_everyone || is_named || words.any(|it| has(&folded, &it.to_lowercase()))
        };
        let active = among.iter().filter(|id| self.members[id].is_active);
        let others = active.filter(|id| **id != by);
        others.filter(|id| is_called(id)).copied().collect()
    }

    pub(super) fn row_of(&self, of: MemberId, about: About) -> Option<&Row> {
        let mut rows = self.post.rows.iter();
        rows.find(|it| (it.of, it.about, it.class) == (of, about, Class::Words))
    }

    pub(super) fn tell_message(&mut self, by: MemberId, id: MessageId, is_edit: bool) {
        let message = self.messages[&id].it.clone();
        let MessageContent::Text { body, .. } = &message.content else {
            return;
        };
        let people = self.chats[&message.conversation].members.clone();
        let called = self.called(by, body, &people);
        let about = About::Message(id);
        for who in &called {
            let known = self.row_of(*who, about).map(|it| it.it.reason);
            if known != Some(InboxReason::Mention) {
                let key = (about, Class::Words);
                self.raise(*who, key, InboxReason::Mention, by, real_time());
            }
        }
        let Some(reply) = message.reply.filter(|_| !is_edit) else {
            return;
        };
        for who in people {
            let mark = self.follows.get(&(reply.thread, who));
            let follows = mark.is_some_and(|it| it.choice.unwrap_or(it.is_involved));
            if follows && who != by && !called.contains(&who) && self.members[&who].is_active {
                let key = (about, Class::Words);
                self.raise(who, key, InboxReason::Reply, by, real_time());
            }
        }
    }

    pub(super) fn tell_comment(&mut self, by: MemberId, id: CommentId, is_edit: bool) {
        let comment = self.comment_row(id).it.clone();
        let task = self.tasks[&comment.task].it.clone();
        let scope = Scope::Project { id: task.project };
        let people = self.members.values().filter(|it| it.is_active);
        let people: Vec<_> = people.map(|it| it.id).collect();
        let people: Vec<_> = people
            .into_iter()
            .filter(|it| self.sees(*it, scope))
            .collect();
        let called = self.called(by, &comment.body, &people);
        let answered = comment.answers.map(|it| self.comment_row(it).it.author);
        let helpers = self.work.helpers.get(&task.id).cloned().unwrap_or_default();
        let mut part: Vec<_> = self.commenters(task.id);
        part.extend([task.owner, task.created_by]);
        part.extend(helpers);
        for who in people.into_iter().filter(|it| *it != by) {
            let known = self.row_of(who, About::Comment(id)).map(|it| it.it.reason);
            let reason = if called.contains(&who) {
                InboxReason::Mention
            } else if is_edit {
                continue;
            } else if answered == Some(who) {
                InboxReason::Reply
            } else if part.contains(&who) {
                InboxReason::Comment
            } else {
                continue;
            };
            if known != Some(InboxReason::Mention) {
                let key = (About::Comment(id), Class::Words);
                self.raise(who, key, reason, by, real_time());
            }
        }
    }

    pub(super) fn tell_reaction(&mut self, by: MemberId, about: About, is_on: bool) {
        let (author, scope) = match about {
            About::Message(id) => {
                let it = &self.messages[&id].it;
                let id = it.conversation;
                (it.author, Scope::Conversation { id })
            }
            About::Comment(id) => {
                let id2 = self.tasks[&self.comment_task(id)].it.project;
                (self.comment_row(id).it.author, Scope::Project { id: id2 })
            }
            _ => return,
        };
        if author == by || !self.members[&author].is_active {
            return;
        }
        if is_on {
            if self.sees(author, scope) {
                let key = (about, Class::Reaction);
                self.raise(author, key, InboxReason::Reaction, by, real_time());
            }
            return;
        }
        let others = self.reacted(about);
        let last = others.iter().rev().find(|it| **it != author).copied();
        let rows = self.post.rows.iter_mut();
        let mut rows =
            rows.filter(|it| (it.of, it.about, it.class) == (author, about, Class::Reaction));
        if let (Some(last), Some(row)) = (last, rows.next())
            && !others.contains(&by)
        {
            row.it.from = last;
        }
    }

    /// After one was taken back it is another one.
    pub(super) fn name_last_answer(&mut self, id: ApprovalId) {
        let people = self.asked.all.get(&id).into_iter();
        let people = people.flat_map(|it| &it.approvers);
        let answered = people.filter_map(|it| Some((it.answer.as_ref()?.at, it.member)));
        let mut rows = self.post.rows.iter_mut();
        let row = rows.find(|it| (it.about, it.class) == (About::Approval(id), Class::Answered));
        if let Some(((_, last), row)) = answered.max_by_key(|it| it.0).zip(row) {
            row.it.from = last;
        }
    }

    /// What a command did to tasks: a new owner, and dates.
    pub(super) fn tell_tasks(
        &mut self,
        by: MemberId,
        command: &Command,
        before: &BTreeMap<TaskId, DateOf>,
    ) {
        let ids: Vec<_> = self.tasks.keys().copied().collect();
        for id in ids {
            let now = self.date_of(id);
            let old = before.get(&id);
            let is_given = match command {
                Command::CreateTask(_) | Command::CreateTasks { .. } => old.is_none(),
                Command::ChangeTask {
                    to: TaskField::Owner { .. },
                    only_if: None,
                    ..
                } => old.is_some_and(|it| it.0 != now.0),
                _ => false,
            };
            if is_given && now.0 != by && self.members[&now.0].is_active {
                let key = (About::Task(id), Class::Assigned);
                self.raise(now.0, key, InboxReason::Assigned, by, real_time());
            }
            if old != Some(&now) {
                self.settle(id, i32::MIN);
            }
        }
    }

    pub(super) fn dates(&self) -> BTreeMap<TaskId, DateOf> {
        let all = self.tasks.keys();
        all.map(|id| (*id, self.date_of(*id))).collect()
    }

    /// What is due on the last morning, or was from a day on.
    fn settle(&mut self, id: TaskId, from: i32) {
        let (owner, Some(due), true) = self.date_of(id) else {
            return;
        };
        let last = self.post.told_on;
        if due > last || due < from || !self.members[&owner].is_active {
            return;
        }
        let (reason, at) = if due == last {
            (InboxReason::Due, morning(due))
        } else {
            (InboxReason::Overdue, morning(due + 1))
        };
        let known = self
            .post
            .rows
            .iter()
            .find(|it| (it.of, it.about, it.class) == (owner, About::Task(id), Class::Date));
        if known.is_some_and(|it| (it.it.reason, it.for_day) == (reason, Some(due))) {
            return;
        }
        let ix = self.raise(owner, (About::Task(id), Class::Date), reason, owner, at);
        self.post.rows[ix].for_day = Some(due);
    }

    // The clock

    fn tell_dates(&mut self) {
        let day = last_morning(real_time());
        let from = self.post.told_on;
        if day <= from {
            return;
        }
        self.post.told_on = day;
        let ids: Vec<_> = self.tasks.keys().copied().collect();
        for id in ids {
            self.settle(id, from);
        }
    }

    fn wake(&mut self) {
        let raised = Seq(self.seq);
        for ix in 0..self.post.rows.len() {
            let row = &mut self.post.rows[ix].it;
            if let Some(later) = row.later.filter(|it| *it <= real_time()) {
                (row.shown_at, row.later) = (later, None);
                (row.is_read, row.raised) = (false, raised);
                let row = &self.post.rows[ix];
                self.post.raises.push((row.of, row.about));
                self.note_item(ix);
            }
        }
    }

    fn end_pauses(&mut self) {
        let over = self
            .own
            .settings
            .iter()
            .filter(|(_, it)| it.quiet_until.is_some_and(|until| until <= real_time()));
        let over: Vec<_> = over.map(|it| *it.0).collect();
        for who in over {
            self.set_pause(who, None);
        }
    }

    // What a member does

    fn change_items(
        &mut self,
        by: MemberId,
        up_to: Option<Seq>,
        is_meant: impl Fn(&InboxItem) -> bool,
        change: impl Fn(&mut InboxItem),
    ) {
        let seen = self
            .items(by)
            .into_iter()
            .filter(|it| up_to.is_none_or(|up_to| it.raised <= up_to) && is_meant(it));
        let ids: Vec<_> = seen.map(|it| it.id).collect();
        for ix in 0..self.post.rows.len() {
            let row = &mut self.post.rows[ix].it;
            let old = row.clone();
            if ids.contains(&row.id) {
                change(row);
                if *row != old {
                    self.note_item(ix);
                }
            }
        }
    }

    pub(super) fn read_mentions(&mut self, by: MemberId, chat: ConversationId) {
        let seen = self.seen[&(chat, by)];
        let positions = self.messages.clone();
        let is_meant = |it: &InboxItem| match it.source {
            InboxSource::Message {
                conversation,
                message,
                thread: None,
            } => {
                conversation == chat && calls_them(it) && positions[&message].it.position.0 <= seen
            }
            _ => false,
        };
        self.change_items(by, None, is_meant, |it| it.is_read = true);
    }

    pub(super) fn read_thread_items(&mut self, by: MemberId, thread: MessageId, seen: u64) {
        let positions = self.messages.clone();
        let is_meant = |it: &InboxItem| match it.source {
            InboxSource::Message { message, .. } => {
                subject(it.source) == InboxSubject::Thread { message: thread }
                    && positions[&message].it.position.0 <= seen
            }
            _ => false,
        };
        self.change_items(by, None, is_meant, |it| it.is_read = true);
    }

    pub(super) fn sort_inbox(&mut self, by: MemberId, command: &Command) -> Outcomes {
        let count = match command {
            Command::MarkInbox { items, .. }
            | Command::ClearInbox { items, .. }
            | Command::PutOff { items, .. } => items.len(),
            _ => 1,
        };
        if !(1..=limits::INBOX_ITEMS).contains(&count) {
            return Err(Invalid);
        }
        match command {
            _ if !self.post.is_on => return Err(Unsupported),
            Command::ReadInbox { about, up_to } => {
                let is_meant = |it: &InboxItem| subject(it.source) == *about;
                self.change_items(by, Some(*up_to), is_meant, |it| it.is_read = true);
            }
            Command::MarkInbox {
                items,
                is_read,
                up_to,
            } => {
                let is_meant = |it: &InboxItem| items.contains(&it.id);
                self.change_items(by, Some(*up_to), is_meant, |it| it.is_read = *is_read);
            }
            Command::ClearInbox {
                items,
                is_cleared,
                up_to,
            } => {
                let is_meant = |it: &InboxItem| items.contains(&it.id);
                self.change_items(by, Some(*up_to), is_meant, |it| {
                    it.is_cleared = *is_cleared;
                });
            }
            Command::PutOff {
                items,
                until,
                up_to,
            } => {
                if until.is_some_and(is_too_far) {
                    return Err(Invalid);
                }
                let is_meant = |it: &InboxItem| items.contains(&it.id);
                self.change_items(by, Some(*up_to), is_meant, |it| match until {
                    Some(until) if *until > real_time() => {
                        (it.later, it.is_read) = (Some(*until), false);
                    }
                    Some(until) => {
                        (it.later, it.shown_at, it.is_read) = (None, *until, false);
                    }
                    None => (it.later, it.shown_at) = (None, it.at),
                });
            }
            _ => return self.be_quiet(by, command),
        }
        Ok(())
    }

    fn be_quiet(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::SetAttention {
                conversation,
                to,
                muted_until,
            } => {
                let chat = self.chats.get(conversation).ok_or(Unavailable)?;
                if !chat.members.contains(&by) {
                    return Err(Unavailable);
                }
                if muted_until.is_some_and(is_too_far) {
                    return Err(Invalid);
                }
                self.choose(by, *conversation, |it| {
                    (it.attention, it.muted_until) = (*to, *muted_until);
                })
            }
            Command::AddKeyword { word, place } => {
                if !word.contains(char::is_alphanumeric) || word.chars().count() > limits::KEYWORD {
                    return Err(Invalid);
                }
                let words = &mut self.own.settings.entry(by).or_default().keywords;
                if words
                    .iter()
                    .any(|it| it.to_lowercase() == word.to_lowercase())
                {
                    return Ok(());
                }
                if words.len() >= limits::KEYWORDS {
                    return Err(RefusalReason::Full);
                }
                let ix = place.map_or(words.len(), |it| (it as usize).min(words.len()));
                words.insert(ix, word.clone());
                self.note_own(by, RecordKey::Settings);
                Ok(())
            }
            Command::RemoveKeyword { word } => {
                let words = &mut self.own.settings.entry(by).or_default().keywords;
                let count = words.len();
                words.retain(|it| it.to_lowercase() != word.to_lowercase());
                if words.len() != count {
                    self.note_own(by, RecordKey::Settings);
                }
                Ok(())
            }
            Command::SetQuiet {
                until,
                skipped_until,
            } => {
                if [until, skipped_until]
                    .into_iter()
                    .flatten()
                    .any(|it| is_too_far(*it))
                {
                    return Err(Invalid);
                }
                if let Some(skipped) = skipped_until {
                    let settings = self.own.settings.entry(by).or_default();
                    settings.skipped_until = Some(*skipped);
                }
                self.set_pause(by, until.filter(|it| *it > real_time()));
                Ok(())
            }
            Command::SetQuietHours { hours } => {
                if hours.is_some_and(|it| !it.is_possible()) {
                    return Err(Invalid);
                }
                let settings = self.own.settings.entry(by).or_default();
                (settings.quiet_hours, settings.skipped_until) = (*hours, None);
                self.note_own(by, RecordKey::Settings);
                Ok(())
            }
            _ => Err(Unsupported),
        }
    }

    fn set_pause(&mut self, by: MemberId, until: Option<Timestamp>) {
        self.own.settings.entry(by).or_default().quiet_until = until;
        self.note_own(by, RecordKey::Settings);
        let profile = &mut self.members.get_mut(&by).expect("one").profile;
        if profile.is_quiet != until.is_some() {
            profile.is_quiet = until.is_some();
            let scope = Some(Scope::Workspace);
            self.note(RecordKey::Member { id: by }, scope, scope);
        }
    }
}

fn is_too_far(at: Timestamp) -> bool {
    at.unix_millis() > real_time().unix_millis() + limits::LATER_DAYS * DAY
}

/// Whether a word stands alone in a text.
fn has(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        [before, after]
            .into_iter()
            .flatten()
            .all(|it| !it.is_alphanumeric())
    })
}
