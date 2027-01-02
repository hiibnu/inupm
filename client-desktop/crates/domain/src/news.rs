//! How things reach the inbox of the current member, and what they do with
//! them there.

use std::{cmp::Reverse, collections::HashMap};

use inupm_protocol::InboxSubject as Subject;

use crate::{
    Arrival, Attention, CommentId, ConversationId, DocCommentId, DocId, Due, Goal, GoalId,
    InboxGroup, InboxId, InboxItem, InboxReason, InboxSource, InboxSubject, MemberId, Message,
    MessageId, MessagePath, Moment, RuleId, Task, TaskId, TaskStatus, Workspace,
};

/// When the day begins, and with it the work that is due.
const DAY_BEGINS: u32 = 8;

impl Workspace {
    // Arriving

    /// Tells the current member about something. News of the same kind about the
    /// same thing are one item, which the newest of them brings to the top.
    pub(crate) fn note_news(
        &mut self,
        reason: InboxReason,
        source: InboxSource,
        from: MemberId,
        at: Moment,
    ) {
        // A server decides itself what concerns whom.
        if self.is_on_server() || from == self.me && !reason.is_date() {
            return;
        }
        let is_known = |item: &InboxItem| (item.reason, item.source) == (reason, source);
        let known = self.inbox.iter().position(is_known);
        let id = if let Some(ix) = known {
            self.inbox.remove(ix).id
        } else {
            let last = self.inbox.iter().map(|item| item.id.0).max();
            InboxId(last.unwrap_or_default() + 1)
        };
        let item = InboxItem {
            id,
            reason,
            source,
            from,
            at,
            is_read: at.day() < self.now().day(),
            is_cleared: false,
            later: None,
            shown: None,
        };
        let is_loud = !item.is_read && !self.is_muted(&item);
        self.put_news(item);
        if is_loud {
            self.arrive(Arrival {
                reason: Some(reason),
                source,
                from,
            });
        }
    }

    /// Puts an item where its time belongs. Of two at once, the later one comes
    /// first.
    pub(crate) fn put_news(&mut self, item: InboxItem) {
        let is_newer = |other: &InboxItem| (other.at, other.id.0) > (item.at, item.id.0);
        let ix = self.inbox.partition_point(is_newer);
        self.inbox.insert(ix, item);
    }

    /// Adds what is due today, and what became late since. Call when a day
    /// begins. Nothing is said twice about the same day. A server says it to
    /// everyone itself.
    pub fn note_due(&mut self) -> bool {
        if self.is_on_server() {
            return false;
        }
        let now = self.now();
        let mut found: Vec<_> = self
            .tasks()
            .filter_map(|task| {
                let reason = self.due_reason(task)?;
                let due = task.due?.day();
                let day = if reason == InboxReason::Due {
                    due
                } else {
                    due + 1
                };
                Some((reason, task.id, Moment::new(day, DAY_BEGINS, 0)))
            })
            .collect();
        let is_said = |(reason, id, at): &(InboxReason, TaskId, Moment)| {
            let mut items = self.inbox.iter();
            items.any(|item| {
                (item.reason, item.source, item.at) == (*reason, InboxSource::Task(*id), *at)
            })
        };
        found.retain(|news| news.2 <= now && !is_said(news));
        found.sort_by_key(|(_, id, at)| (*at, *id));
        for (reason, id, at) in &found {
            self.note_news(*reason, InboxSource::Task(*id), self.me, *at);
        }
        !found.is_empty()
    }

    /// Whether the date of an open task of the current member asks for
    /// attention.
    fn due_reason(&self, task: &Task) -> Option<InboxReason> {
        if task.owner != self.me || task.status == TaskStatus::Done || !self.can_comment_on(task.id)
        {
            return None;
        }
        let (day, today) = (task.due.map(Due::day)?, self.now().day());
        match day.cmp(&today) {
            std::cmp::Ordering::Less => Some(InboxReason::Overdue),
            std::cmp::Ordering::Equal => Some(InboxReason::Due),
            std::cmp::Ordering::Greater => None,
        }
    }

    /// Tells about a message or a reply of someone else.
    pub(crate) fn note_message(&mut self, path: MessagePath) {
        let Some(message) = self.message_at(path) else {
            return;
        };
        let (from, at) = (message.author, message.at);
        let source = InboxSource::Message {
            chat: path.chat,
            message: path.id,
            parent: path.parent,
        };
        let reason = if self.calls_me(&message.body) {
            Some(InboxReason::Mention)
        } else {
            let follows = path.parent.is_some_and(|it| self.follows(path.chat, it));
            follows.then_some(InboxReason::Reply)
        };
        let is_loud = self
            .conversation(path.chat)
            .is_some_and(|chat| chat.attention() == Attention::All);
        match reason {
            Some(reason) => self.note_news(reason, source, from, at),
            None if path.parent.is_none() && is_loud => self.arrive(Arrival {
                reason: None,
                source,
                from,
            }),
            None => {}
        }
    }

    /// Tells about a comment of someone else, if the task concerns the current
    /// member.
    pub(crate) fn note_comment(&mut self, task: TaskId, id: CommentId) {
        let Some(item) = self.tasks.get(&task) else {
            return;
        };
        let Some(comment) = item.comment(id) else {
            return;
        };
        let answered = comment.answers.and_then(|id| item.comment(id));
        let reason = if self.calls_me(&comment.body) {
            InboxReason::Mention
        } else if answered.is_some_and(|it| it.author == self.me) {
            InboxReason::Reply
        } else if self.takes_part_in(item) {
            InboxReason::Comment
        } else {
            return;
        };
        let (from, at) = (comment.author, comment.at);
        self.note_news(reason, InboxSource::Comment(task, id), from, at);
    }

    /// Whether the current member works on a task, made it, or wrote about it.
    fn takes_part_in(&self, task: &Task) -> bool {
        let is_maker = task.history.first().is_some_and(|it| it.by == self.me);
        let mut comments = task.comments.iter();
        is_maker || task.is_worked_on_by(self.me) || comments.any(|it| it.author == self.me)
    }

    /// Tells about the newest words in a comment on a document, if they concern
    /// the current member.
    pub(crate) fn note_doc_comment(&mut self, id: DocId, comment: DocCommentId) {
        let Some(doc) = self.doc(id) else { return };
        let Some(said) = doc.comment(comment) else {
            return;
        };
        let last = said.answers.last();
        let (from, at, body) = last.map_or((said.author, said.at, &said.body), |it| {
            (it.author, it.at, &it.body)
        });
        let mut answers = said.answers.iter();
        let is_mine = said.author == self.me || answers.any(|it| it.author == self.me);
        let reason = if self.calls_me(body) {
            InboxReason::Mention
        } else if last.is_some() && is_mine {
            InboxReason::Reply
        } else if doc.author == self.me {
            InboxReason::DocComment
        } else {
            return;
        };
        self.note_news(reason, InboxSource::DocComment(id, comment), from, at);
    }

    /// Whether a goal concerns the current member: it is theirs, they said how
    /// it goes, or one of their tasks counts towards it.
    pub(crate) fn has_part_in(&self, goal: &Goal) -> bool {
        goal.plan.owner == self.me
            || goal.check_ins().any(|news| news.by == self.me)
            || self.goal_tasks(goal).iter().any(|it| it.owner == self.me)
    }

    // Reading

    /// Whether an item stays quiet: its conversation is muted, or it only tells
    /// of a reaction. Mentions count unless the conversation may say nothing.
    pub fn is_muted(&self, item: &InboxItem) -> bool {
        self.is_silent(item.reason, item.source)
    }

    /// What still waits in the inbox, newest first.
    pub fn inbox(&self) -> impl Iterator<Item = &InboxItem> {
        let now = self.now();
        self.inbox.iter().filter(move |item| {
            !item.is_cleared && !item.is_snoozed(now) && self.can_see_source(item)
        })
    }

    /// The rows of the inbox: what waits and is `wanted`, everything about one
    /// thing together, the newest first.
    pub fn inbox_rows(&self, wanted: impl Fn(&InboxItem) -> bool) -> Vec<InboxGroup> {
        let mut items: Vec<_> = self.inbox().filter(|item| wanted(item)).collect();
        items.sort_by_key(|item| Reverse(item.shown_at()));
        Self::together(items)
    }

    /// The same for what was put off, the next to return first.
    pub fn snoozed_rows(&self) -> Vec<InboxGroup> {
        let now = self.now();
        let items = self.inbox.iter();
        let items = items.filter(|item| item.is_snoozed(now) && self.can_see_source(item));
        let mut items: Vec<_> = items.collect();
        if self.is_on_server() {
            items.sort_by_key(|item| (item.later, Reverse(item.id.0)));
        } else {
            items.sort_by_key(|item| (item.later, Reverse(item.at)));
        }
        Self::together(items)
    }

    /// Something that someone said speaks for a reaction, and otherwise the
    /// first speaks for the others.
    fn together(items: Vec<&InboxItem>) -> Vec<InboxGroup> {
        let mut groups: Vec<InboxGroup> = Vec::new();
        let mut places: HashMap<InboxSubject, usize> = HashMap::new();
        for item in items {
            let subject = item.source.subject();
            let Some(&ix) = places.get(&subject) else {
                places.insert(subject, groups.len());
                groups.push(InboxGroup {
                    lead: *item,
                    items: vec![item.id],
                    is_unread: item.is_unread(),
                });
                continue;
            };
            let group = &mut groups[ix];
            group.items.push(item.id);
            group.is_unread |= item.is_unread();
            let is_reaction = |item: &InboxItem| item.reason == InboxReason::Reaction;
            if is_reaction(&group.lead) && !is_reaction(item) {
                group.lead = *item;
            }
        }
        groups
    }

    /// Whether an item is about something the current member may still read.
    fn can_see_source(&self, item: &InboxItem) -> bool {
        // A server sends nothing else, and what was deleted here is left out.
        if self.is_on_server() {
            return true;
        }
        let is_reaction = item.reason == InboxReason::Reaction;
        match item.source {
            InboxSource::Message { chat, .. } => {
                // Reactions can all be taken back.
                let has_words = !is_reaction
                    || (item.source.path()).is_some_and(|it| !self.reactors(it).is_empty());
                self.is_visible(chat) && has_words
            }
            // The date or the owner may have changed since.
            InboxSource::Task(id) => {
                let task = self.task(id);
                task.is_some_and(|task| {
                    !item.reason.is_date() || self.due_reason(task) == Some(item.reason)
                })
            }
            InboxSource::Comment(task, id) => {
                let comment = self.task(task).and_then(|it| it.comment(id));
                let is_felt = |it: &crate::Comment| {
                    let mut by = it.reactions.iter().flat_map(|it| &it.by);
                    by.any(|by| *by != self.me)
                };
                comment.is_some_and(|comment| !is_reaction || is_felt(comment))
            }
            InboxSource::Approval(id) => self.approval(id).is_some(),
            InboxSource::CheckIn(goal, id) => self
                .goal(goal)
                .is_some_and(|goal| goal.check_ins().any(|news| news.id == id)),
            InboxSource::DocComment(doc, id) => {
                self.doc(doc).is_some_and(|doc| doc.comment(id).is_some())
            }
            InboxSource::Run(rule, id) => self.may_know_rule(rule) && self.rule_run(id).is_some(),
        }
    }

    pub fn inbox_item(&self, id: InboxId) -> Option<&InboxItem> {
        self.inbox.iter().find(|item| item.id == id)
    }

    /// The message an item is about, which may be a reply in a thread.
    pub fn inbox_message(&self, item: &InboxItem) -> Option<&Message> {
        self.message_at(item.source.path()?)
    }

    /// Unread mentions in a conversation itself, and missed calls. Those in its threads are not
    /// visible there, so they do not count.
    pub fn unread_mentions(&self, chat: ConversationId) -> usize {
        if self.is_on_server() {
            return self.told_mentions(chat).unwrap_or_default();
        }
        let items = self.inbox.iter();
        let is_new = |item: &&InboxItem| item.is_unread() && !item.is_snoozed(self.now());
        items
            .filter(is_new)
            .filter(|item| is_mention_in(item, chat) && !self.is_muted(item))
            .count()
    }

    /// The unread items about calls in a conversation that the current member missed.
    pub(crate) fn missed_calls(&self, chat: ConversationId) -> impl Iterator<Item = &InboxItem> {
        let items = self.inbox.iter();
        items.filter(move |item| {
            item.reason == InboxReason::MissedCall
                && item.source.path().is_some_and(|it| it.chat == chat)
                && item.is_unread()
                && !item.is_snoozed(self.now())
        })
    }

    /// Whether words call the current member in a conversation, and not only someone whose
    /// call they missed.
    pub fn is_mentioned_in(&self, chat: ConversationId) -> bool {
        let calls = self.missed_calls(chat).filter(|it| !self.is_muted(it));
        self.unread_mentions(chat) > calls.count()
    }

    pub fn set_inbox_read(&mut self, id: InboxId, is_read: bool) -> bool {
        let is_changed = self.read_inbox(is_read, |item| item.id == id);
        if is_changed {
            self.wish_read(&[id], is_read);
        }
        is_changed
    }

    /// Marks everything about a task as read.
    pub fn read_task(&mut self, id: TaskId) -> bool {
        let more = self.opens_task(id);
        let is_changed = self.read_inbox(true, |item| item.source.task() == Some(id));
        self.read_whole(
            is_changed,
            more,
            id.on_wire().map(|task| Subject::Task { task }),
        )
    }

    /// Marks everything about a goal as read.
    pub fn read_goal(&mut self, id: GoalId) -> bool {
        let more = self.opens_goal(id);
        let is_changed =
            self.read_inbox(true, |item| item.source.subject() == InboxSubject::Goal(id));
        let about = id.on_wire().map(|goal| Subject::Goal { goal });
        self.read_whole(is_changed, more, about)
    }

    /// Marks everything that a rule told as read.
    pub fn read_rule(&mut self, id: RuleId) -> bool {
        let more = self.opens_rule(id);
        let is_changed =
            self.read_inbox(true, |item| item.source.subject() == InboxSubject::Rule(id));
        let about = id.on_wire().map(|rule| Subject::Rule { rule });
        self.read_whole(is_changed, more, about)
    }

    /// Marks everything about a document as read.
    pub fn read_doc(&mut self, id: DocId) -> bool {
        let more = self.opens_doc(id);
        let is_changed =
            self.read_inbox(true, |item| item.source.subject() == InboxSubject::Doc(id));
        let about = id.on_wire().map(|doc| Subject::Doc { doc });
        self.read_whole(is_changed, more, about)
    }

    /// Marks everything in a thread as read, including its first message.
    pub fn read_thread(&mut self, chat: ConversationId, parent: MessageId) -> bool {
        let had_news = self.see_replies(chat, parent);
        let more = self.opens_thread(parent);
        let is_in = |item: &InboxItem| item.source.thread() == Some((chat, parent));
        let is_changed = self.read_inbox(true, is_in);
        let about = parent.on_wire().map(|message| Subject::Thread { message });
        self.read_whole(is_changed, more, about) || had_news
    }

    /// Tells a server, also about what is not here.
    pub(crate) fn read_whole(
        &mut self,
        is_changed: bool,
        more: Option<Subject>,
        about: Option<Subject>,
    ) -> bool {
        let about = about.filter(|_| is_changed && self.has_shared_inbox());
        if let Some(about) = about.or(more) {
            self.wish_opened(about);
        }
        is_changed || more.is_some()
    }

    pub(crate) fn read_mentions(&mut self, chat: ConversationId) {
        self.read_inbox(true, |item| is_mention_in(item, chat));
        self.wish_mentions_read(chat);
    }

    pub(crate) fn read_inbox(
        &mut self,
        is_read: bool,
        matches: impl Fn(&InboxItem) -> bool,
    ) -> bool {
        let mut is_changed = false;
        for item in self.inbox.iter_mut().filter(|item| matches(item)) {
            is_changed |= std::mem::replace(&mut item.is_read, is_read) != is_read;
        }
        is_changed
    }

    /// Takes items out of the inbox, or puts them back as they were.
    pub fn set_inbox_cleared(&mut self, ids: &[InboxId], is_cleared: bool) -> bool {
        let mut changed = Vec::new();
        for item in self.inbox.iter_mut().filter(|item| ids.contains(&item.id)) {
            if std::mem::replace(&mut item.is_cleared, is_cleared) != is_cleared {
                changed.push(item.id);
            }
        }
        self.wish_cleared(&changed, is_cleared);
        !changed.is_empty()
    }

    /// Puts items off until a time that is still to come, when they return as
    /// something new. Returns them as they were.
    pub fn snooze(&mut self, ids: &[InboxId], until: Moment) -> Vec<InboxItem> {
        if until <= self.now() {
            return Vec::new();
        }
        let mut before = Vec::new();
        for item in self.inbox.iter_mut().filter(|item| ids.contains(&item.id)) {
            before.push(*item);
            (item.later, item.is_read) = (Some(until), false);
        }
        self.wish_put_off(ids, Some(until));
        before
    }

    /// Brings items back before their time. Returns them as they were.
    pub fn wake_up(&mut self, ids: &[InboxId]) -> Vec<InboxItem> {
        let mut before = Vec::new();
        for item in self.inbox.iter_mut().filter(|item| ids.contains(&item.id)) {
            before.push(*item);
            (item.later, item.shown) = (None, None);
        }
        self.wish_put_off(ids, None);
        before
    }

    /// Takes back [`Self::snooze`] or [`Self::wake_up`]. What was cleared since
    /// stays cleared.
    pub fn restore_news(&mut self, before: &[InboxItem]) -> bool {
        let mut is_changed = false;
        self.wish_restored(before);
        for old in before {
            if let Some(item) = self.inbox.iter_mut().find(|item| item.id == old.id) {
                let next = InboxItem {
                    is_cleared: item.is_cleared,
                    ..*old
                };
                is_changed |= std::mem::replace(item, next) != next;
            }
        }
        is_changed
    }

    /// Items that came back since the last moment someone looked.
    pub(crate) fn returned_since(&self, last: Moment) -> Vec<Arrival> {
        let now = self.now();
        let is_back = |later: Moment| later > last && later <= now;
        let items = self.inbox().filter(|item| item.later.is_some_and(is_back));
        items
            .map(|item| Arrival {
                reason: Some(item.reason),
                source: item.source,
                from: item.from,
            })
            .collect()
    }

    /// When the next day of work begins.
    pub(crate) fn next_morning(&self) -> Moment {
        let now = self.now();
        let today = Moment::new(now.day(), DAY_BEGINS, 0);
        if today > now {
            today
        } else {
            Moment::new(now.day() + 1, DAY_BEGINS, 0)
        }
    }
}

/// Whether an item is a mention in the conversation itself, not in a thread.
fn is_mention_in(item: &InboxItem, id: ConversationId) -> bool {
    matches!(item.reason, InboxReason::Mention | InboxReason::MissedCall)
        && matches!(item.source, InboxSource::Message { chat, parent: None, .. } if chat == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DocHome, ProjectId, TaskDraft, WorkClock, mock};

    const RANI: MemberId = MemberId(2);
    const DEWI: MemberId = MemberId(3);
    const LAUNCH: ConversationId = ConversationId(1);

    fn fresh() -> Workspace {
        let mut data = mock::workspace();
        data.inbox.clear();
        data
    }

    fn reasons(data: &Workspace) -> Vec<InboxReason> {
        data.inbox().map(|item| item.reason).collect()
    }

    fn at(data: &mut Workspace, day: u32, hour: u32) {
        data.clock = WorkClock::starting_at(Moment::new(day, hour, 0));
        data.follow_clock();
    }

    #[test]
    fn what_others_say_arrives_as_it_happens() {
        let mut data = fresh();
        let mine = data
            .post(LAUNCH, "Kapan truknya datang?")
            .expect("a message");
        assert_eq!(data.take_arrivals(), []);
        data.say_by(LAUNCH, Some(mine), RANI, "Besok pagi.");
        data.say_by(LAUNCH, Some(mine), DEWI, "@Bima, jam 8.");
        assert_eq!(reasons(&data), [InboxReason::Mention, InboxReason::Reply]);
        assert_eq!(data.unread_replies(LAUNCH, mine), 2);
        assert_eq!(data.take_arrivals().len(), 2);
        assert_eq!(data.take_arrivals(), []);

        // An ordinary message is news of its conversation, not of the inbox.
        data.mark_read(LAUNCH);
        data.say_by(LAUNCH, None, RANI, "Label sudah siap.");
        assert_eq!(data.inbox().count(), 2);
        let news = data.take_arrivals();
        assert_eq!((news.len(), news[0].reason), (1, None));
        assert!(
            data.conversation(LAUNCH)
                .is_some_and(Conversation::is_unread)
        );
    }

    use crate::Conversation;

    #[test]
    fn everything_about_one_thing_is_one_row() {
        let mut data = fresh();
        let mine = data.post(LAUNCH, "Laporan mingguan").expect("a message");
        data.say_by(LAUNCH, Some(mine), RANI, "Terima kasih.");
        data.say_by(LAUNCH, Some(mine), DEWI, "Sudah saya baca.");
        let path = MessagePath::in_chat(LAUNCH, mine);
        data.react_by(path, &crate::ReactionKind::Agree, RANI);
        let rows = data.inbox_rows(|_| true);
        assert_eq!((rows.len(), rows[0].items.len()), (1, 3));
        // Words speak louder than a reaction, even an older one.
        assert_eq!(
            (rows[0].lead.reason, rows[0].lead.from),
            (InboxReason::Reply, DEWI)
        );
        assert!(data.set_inbox_cleared(&rows[0].items, true));
        assert_eq!(data.inbox_rows(|_| true), []);
        data.say_by(LAUNCH, Some(mine), RANI, "Satu lagi.");
        assert_eq!(data.inbox_rows(|_| true)[0].items.len(), 1);
    }

    #[test]
    fn comments_check_ins_and_documents_reach_whoever_they_concern() {
        let mut data = fresh();
        let me = data.me();
        let draft = |owner| TaskDraft {
            title: "Hitung rak".into(),
            ..TaskDraft::blank(ProjectId(1), owner)
        };
        let task = data.create_task(&draft(RANI)).expect("a task");
        data.comment_by(task, None, RANI, "Saya mulai", Vec::new());
        assert_eq!(reasons(&data), [InboxReason::Comment]);
        data.comment(task, "Baik");
        let mine = data
            .task(task)
            .and_then(|it| it.comments.last())
            .expect("mine")
            .id;
        data.comment_by(task, Some(mine), RANI, "Selesai", Vec::new());
        assert_eq!(reasons(&data)[0], InboxReason::Reply);
        data.react_comment_by(task, mine, crate::ReactionKind::Agree, RANI);
        assert_eq!(reasons(&data)[0], InboxReason::Reaction);
        data.react_comment_by(task, mine, crate::ReactionKind::Agree, RANI);
        assert_eq!(reasons(&data).len(), 2);
        assert!(data.read_task(task));

        let doc = data.create_doc(DocHome::Channel(LAUNCH), "Rencana", "Isi");
        let doc = doc.expect("a document");
        let now = data.now();
        let asked = data
            .comment_doc_by(doc, None, "Kapan?", (RANI, now))
            .expect("said");
        assert_eq!(reasons(&data)[0], InboxReason::DocComment);
        data.answer_doc_comment(doc, asked, "Senin");
        data.answer_doc_comment_by(doc, asked, "Oke", (RANI, now));
        assert_eq!(reasons(&data)[0], InboxReason::Reply);
        assert!(data.read_doc(doc));
        assert!(data.inbox().all(|item| item.is_read));
        data.delete_doc(doc);
        assert_eq!(data.inbox().count(), 2);

        let quarter = crate::Quarter::of(now);
        let goal = data.goals(quarter).find(|it| it.plan.owner == me);
        let goal = goal.expect("a goal of mine").id;
        data.check_in_by(goal, (RANI, now), crate::GoalStatus::AtRisk, "", &[]);
        assert_eq!(reasons(&data)[0], InboxReason::CheckIn);
        assert!(data.read_goal(goal));
    }

    #[test]
    fn work_that_is_due_is_said_once_a_day_while_it_is_open() {
        let mut data = fresh();
        let me = data.me();
        let open: Vec<_> = data
            .tasks()
            .filter(|it| it.owner == me)
            .map(|it| it.id)
            .collect();
        for id in open {
            data.set_task_due(id, None);
        }
        let draft = TaskDraft {
            title: "Kirim laporan".into(),
            due: Some(Due::on(mock::TODAY)),
            ..TaskDraft::blank(ProjectId(1), me)
        };
        let id = data.create_task(&draft).expect("a task");
        assert!(data.note_due() && !data.note_due());
        assert_eq!(reasons(&data), [InboxReason::Due]);
        let item = data.inbox().next().expect("it").id;
        data.set_inbox_cleared(&[item], true);
        assert!(!data.note_due());

        at(&mut data, mock::TODAY + 1, 7);
        assert_eq!(reasons(&data), []);
        at(&mut data, mock::TODAY + 1, 9);
        assert_eq!(reasons(&data), [InboxReason::Overdue]);
        data.set_task_due(id, Some(Due::on(mock::TODAY + 5)));
        assert_eq!(reasons(&data), []);
        assert_eq!(data.take_arrivals(), []);
    }

    #[test]
    fn what_was_put_off_returns_at_the_top_and_can_be_brought_back() {
        let mut data = mock::workspace();
        let rows = data.inbox_rows(|_| true);
        let last = rows.last().expect("a row").clone();
        let until = Moment::new(mock::TODAY, 14, 0);
        assert_eq!(data.snooze(&last.items, data.now()), []);
        let before = data.snooze(&last.items, until);
        assert_eq!(data.inbox_rows(|_| true).len(), rows.len() - 1);
        assert_eq!(data.snoozed_rows()[0].items, last.items);
        assert!(data.next_wake() <= 4 * 60);

        assert!(data.restore_news(&before));
        assert_eq!(data.inbox_rows(|_| true), rows);
        data.snooze(&last.items, until);
        data.wake_up(&last.items);
        assert_eq!(data.snoozed_rows(), []);

        data.snooze(&last.items, until);
        at(&mut data, mock::TODAY, 14);
        let first = &data.inbox_rows(|_| true)[0];
        assert_eq!((&first.items, first.is_unread), (&last.items, true));
        assert_eq!(data.take_arrivals().len(), last.items.len());
        // Cleared while it was away, it stays away.
        data.snooze(&last.items, Moment::new(mock::TODAY, 15, 0));
        data.set_inbox_cleared(&last.items, true);
        at(&mut data, mock::TODAY, 16);
        assert_eq!(data.take_arrivals(), []);
    }
}
