//! What people change about a conversation: every change leaves a line in it,
//! and can be taken back in any order together with that line.

use crate::codec::stored;
use std::sync::Arc;

use inupm_protocol as wire;

use crate::{
    CallId, Conversation, ConversationId, ConversationKind, Delivery, MeetingId, MemberId, Message,
    MessageId, Posting, ProjectId, SharedTask, TaskId, Workspace, ledger::Ledger,
};

/// What a line in a conversation tells. Its author did it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatLine {
    Renamed {
        from: Arc<str>,
        to: Arc<str>,
    },
    /// The new purpose, or nothing if it was removed.
    Described(Arc<str>),
    /// The purpose is another one now. A server does not tell which.
    PurposeChanged,
    /// Whether only members can find it from now on.
    Closed(bool),
    Posting(Posting),
    Project(Option<ProjectId>),
    /// It belongs to a project that the current member does not see.
    ProjectUnseen,
    Archived(bool),
    Joined,
    Left,
    Added(Vec<MemberId>),
    Removed(MemberId),
    /// Whether someone is a manager from now on.
    Manager(MemberId, bool),
    /// What became of the call is told by the call itself.
    Call(CallId),
    Meeting(MeetingId),
    /// A rule of the channel made a task, which looked like this.
    TaskMade(TaskId, Arc<SharedTask>),
    /// From GitHub. Not by the author of the line, who only connected it.
    Push(Arc<Push>),
}

/// New commits on a branch, in words that came from outside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Push {
    pub repository: Arc<str>,
    pub branch: Arc<str>,
    pub commits: u32,
    /// The whole hash of the last one.
    pub head: Arc<str>,
    /// What the last one says, in one line. May be empty.
    pub title: Arc<str>,
    /// What whoever pushed is called at GitHub.
    pub by: Arc<str>,
}

impl Push {
    pub(crate) fn of(it: &wire::Push) -> Self {
        Self {
            repository: it.repository.as_str().into(),
            branch: it.branch.as_str().into(),
            commits: it.commits,
            head: it.head.as_str().into(),
            title: it.title.as_str().into(),
            by: it.by.as_str().into(),
        }
    }

    /// As people write it.
    pub fn short_head(&self) -> &str {
        self.head.get(..7).unwrap_or(&self.head)
    }

    /// Where the last commit can be read, if that is beyond doubt.
    pub fn page(&self) -> Option<String> {
        wire::github::commit_page(&self.repository, &self.head)
    }
}

/// Something about a conversation that can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    Name,
    Purpose,
    IsPrivate,
    Posting,
    Project,
    IsArchived,
    Member(MemberId),
    Manager(MemberId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Text(Arc<str>),
    Is(bool),
    Posting(Posting),
    Project(Option<ProjectId>),
}

pub(crate) type ChatLog = Ledger<(ConversationId, Fact), Value>;

/// One change of a conversation, with all it takes to take it back.
#[derive(Clone, Debug)]
pub struct ChatChange {
    chat: ConversationId,
    tickets: Vec<usize>,
    lines: Vec<MessageId>,
    /// Where someone who went away stood among the others.
    place: usize,
}

impl ChatChange {
    pub fn chat(&self) -> ConversationId {
        self.chat
    }
}

impl Conversation {
    pub(crate) fn value(&self, fact: Fact) -> Value {
        match fact {
            Fact::Name => Value::Text(self.name.clone()),
            Fact::Purpose => Value::Text(self.description.clone()),
            Fact::IsPrivate => Value::Is(self.is_private),
            Fact::Posting => Value::Posting(self.posting),
            Fact::Project => Value::Project(self.project),
            Fact::IsArchived => Value::Is(self.is_archived),
            Fact::Member(id) => Value::Is(self.members.contains(&id)),
            Fact::Manager(id) => Value::Is(self.managers.contains(&id)),
        }
    }

    /// People who come back stand at `place` again.
    pub(crate) fn set_value(&mut self, fact: Fact, value: Value, place: usize) {
        match (fact, value) {
            (Fact::Name, Value::Text(name)) => self.name = name,
            (Fact::Purpose, Value::Text(purpose)) => self.description = purpose,
            (Fact::IsPrivate, Value::Is(is_private)) => self.is_private = is_private,
            (Fact::IsArchived, Value::Is(is_archived)) => self.is_archived = is_archived,
            (Fact::Posting, Value::Posting(posting)) => self.posting = posting,
            (Fact::Project, Value::Project(project)) => self.project = project,
            (Fact::Member(id), Value::Is(is_in)) => {
                set_in(&mut self.members, id, is_in, place);
            }
            (Fact::Manager(id), Value::Is(is_in)) => {
                set_in(&mut self.managers, id, is_in, usize::MAX);
            }
            _ => {}
        }
    }
}

fn set_in(list: &mut Vec<MemberId>, id: MemberId, is_in: bool, place: usize) {
    let known = list.iter().position(|other| *other == id);
    match (known, is_in) {
        (Some(ix), false) => {
            list.remove(ix);
        }
        (None, true) => list.insert(place.min(list.len()), id),
        _ => {}
    }
}

impl Workspace {
    /// Changes a conversation and lets lines in it tell about that. Facts that
    /// are so already stay out of it, and without any other nothing happens.
    pub(crate) fn change_chat(
        &mut self,
        id: ConversationId,
        facts: Vec<(Fact, Value)>,
        events: Vec<ChatLine>,
    ) -> Option<ChatChange> {
        let chat = self.conversation_mut(id)?;
        let mut place = chat.members.len();
        let mut changes = Vec::new();
        for (fact, value) in facts {
            let before = chat.value(fact);
            if before == value {
                continue;
            }
            if let (Fact::Member(member), Value::Is(false)) = (fact, &value) {
                let mut members = chat.members.iter();
                place = members.position(|it| *it == member).unwrap_or(place);
            }
            chat.set_value(fact, value.clone(), usize::MAX);
            changes.push((fact, before, value));
        }
        if changes.is_empty() {
            return None;
        }
        let tickets = changes.into_iter();
        let tickets =
            tickets.map(|(fact, before, after)| self.chat_log.note((id, fact), before, after));
        let tickets = tickets.collect();
        self.name_group(id);
        self.clear_calls_in(id);
        let mut lines = Vec::with_capacity(events.len());
        for event in events {
            let new = match &event {
                ChatLine::Joined => vec![self.me],
                ChatLine::Added(people) => people.clone(),
                _ => Vec::new(),
            };
            lines.extend(self.tell(id, event));
            for member in new {
                self.hear_arrival(id, member);
            }
        }
        Some(ChatChange {
            chat: id,
            tickets,
            lines,
            place,
        })
    }

    /// Takes back a change of a conversation and its lines. What was changed
    /// again since then stays as it is now.
    pub fn undo_chat_change(&mut self, change: &ChatChange) -> bool {
        let id = change.chat;
        let mut is_changed = false;
        for ticket in &change.tickets {
            let Some((_, fact)) = self.chat_log.undo(*ticket) else {
                continue;
            };
            let Some(value) = self.chat_log.outcome((id, fact)) else {
                continue;
            };
            if let (Fact::Name, Value::Text(name)) = (fact, &value)
                && self.check_channel_name(name, Some(id)).is_err()
            {
                // Another channel took the name in the meantime.
                continue;
            }
            if let (Fact::Member(who) | Fact::Manager(who), Value::Is(true)) = (fact, &value)
                && !self.is_active(who)
            {
                // Whoever stopped working here comes back to no channel.
                continue;
            }
            if let Some(chat) = self.conversation_mut(id) {
                is_changed |= chat.value(fact) != value;
                chat.set_value(fact, value, change.place);
            }
        }
        for line in &change.lines {
            self.remove_line(id, *line);
        }
        self.name_group(id);
        self.clear_calls_in(id);
        is_changed
    }

    fn name_group(&mut self, id: ConversationId) {
        let chat = self.conversation(id);
        let chat = chat.filter(|chat| chat.kind == ConversationKind::Group);
        let Some(name) = chat.map(|chat| self.group_name(&chat.members)) else {
            return;
        };
        if let Some(chat) = self.conversation_mut(id) {
            chat.name = name.into();
        }
    }

    /// Adds a line about what the current member did.
    pub(crate) fn tell(&mut self, id: ConversationId, event: ChatLine) -> Option<MessageId> {
        self.tell_by(id, self.me, event)
    }

    pub(crate) fn tell_by(
        &mut self,
        id: ConversationId,
        by: MemberId,
        event: ChatLine,
    ) -> Option<MessageId> {
        self.conversation(id)?;
        let line = self.next_message_id();
        self.tell_as(line, id, by, event)
    }

    pub(crate) fn tell_as(
        &mut self,
        line: MessageId,
        id: ConversationId,
        by: MemberId,
        event: ChatLine,
    ) -> Option<MessageId> {
        let mut message = Message::new(line, by, self.now(), "");
        message.event = Some(Arc::new(event));
        message.delivery = Delivery::Sent;
        self.conversation_mut(id)?.messages.push(message);
        Some(line)
    }
}

stored! {
    enum Fact {
        Name, Purpose, IsPrivate, Posting, Project, IsArchived, Member(it), Manager(it),
    }
    enum Value { Text(it), Is(it), Posting(it), Project(it) }
    enum ChatLine {
        Renamed { from, to }, Described(it), Closed(it), Posting(it), Project(it), Archived(it),
        Joined, Left, Added(it), Removed(it), Manager(one, two), Call(it), Meeting(it),
        TaskMade(one, two), PurposeChanged, ProjectUnseen, Push(it),
    }
}

stored! {
    struct Push { repository, branch, commits, head, title, by }
}
