use crate::codec::stored;
use std::{collections::HashMap, sync::Arc};

use inupm_protocol::{Command, ProfileField};

use crate::{
    Arrival, Attachment, AuditEntry, Call, Change, ChangeKind, Connection, Contact, Conversation,
    ConversationId, ConversationKind, Cue, CustomEmoji, Dates, DeletedComment, DeletedStep,
    DeletedTask, Doc, Draft, Emoji, Floor, Group, InboxItem, Invite, InviteLink, Look, Meeting,
    Member, MemberId, Message, MessageId, MessagePath, Moment, Placement, Presence, Priority,
    Project, ProjectId, Relation, Saved, Scheduled, Section, SharedTask, Status, Tag, Task,
    TaskDraft, TaskId, TaskStatus, Team, WorkClock, WorkspaceId,
    chat_changes::ChatLog,
    colleagues::Company,
    ledger::Ledger,
    links::Claim,
    quiet::Quiet,
    relations::{Bond, Pair},
    robots::Robots,
    setup::Setup,
    shelves::Arrangement,
    staff::Standing,
    step_order::StepLog,
    sync::{Link, Wishes},
    tags::TagLog,
    threads::ThreadMark,
    transfer::Spot,
    workspaces::Account,
};

/// What the clock in the west of Indonesia shows more than UTC, in minutes.
pub(crate) const WIB: i64 = 7 * 60;

/// The single record of everything the interface shows. Every view reads tasks
/// and people from here, so two views can never disagree.
#[derive(Clone, Debug)]
pub struct Workspace {
    pub(crate) id: WorkspaceId,
    pub(crate) name: Arc<str>,
    pub(crate) me: MemberId,
    pub(crate) clock: WorkClock,
    pub(crate) members: Vec<Member>,
    pub(crate) member_ix: HashMap<MemberId, usize>,
    /// People who no longer work here.
    pub(crate) former_members: Vec<Member>,
    /// What people can take back about members. Whether someone works here
    /// stays apart from what they may do.
    pub(crate) staff_log: Ledger<(MemberId, bool), Standing>,
    /// In the order they were made, also withdrawn ones.
    pub(crate) invites: Vec<Invite>,
    pub(crate) invite_link: InviteLink,
    /// The oldest first.
    pub(crate) audit: Vec<AuditEntry>,
    pub(crate) conversations: Vec<Conversation>,
    pub(crate) projects: Vec<Project>,
    pub(crate) tasks: HashMap<TaskId, Task>,
    /// Every task once, in the order people arranged them. A deleted task keeps
    /// its place, so it returns there whatever else moved.
    pub(crate) task_order: Vec<TaskId>,
    pub(crate) next_task: u64,
    /// The ID of the next step or comment. The higher one is the newer one.
    pub(crate) next_entry: u64,
    /// Every tag there ever was. See [`Workspace::used_tags`].
    pub(crate) tags: Vec<Tag>,
    pub(crate) tag_log: TagLog,
    /// Also of deleted tasks.
    pub(crate) step_log: HashMap<TaskId, StepLog>,
    /// The highest number per project that a deleted or moved task had. A key
    /// that people have seen never means another task.
    pub(crate) spent_numbers: HashMap<ProjectId, u32>,
    /// The tasks a message was made about, the newest last, while the message or
    /// one of them may be deleted. See `Workspace::settle`.
    pub(crate) task_claims: Vec<Claim>,
    /// What deleted tasks were called.
    pub(crate) last_names: HashMap<TaskId, Arc<SharedTask>>,
    /// What should return to a task that is itself deleted. It waits for the
    /// task.
    pub(crate) late_steps: Vec<DeletedStep>,
    pub(crate) late_comments: Vec<DeletedComment>,
    /// Which tasks have to do with each other, also while one is deleted.
    pub(crate) bonds: Vec<Bond>,
    /// What people can take back about relations, projects, and wholes.
    pub(crate) bond_log: Ledger<Pair, Option<Relation>>,
    pub(crate) spot_log: Ledger<TaskId, Spot>,
    pub(crate) parent_log: Ledger<TaskId, Option<TaskId>>,
    /// Newest first, including what was cleared.
    pub(crate) inbox: Vec<InboxItem>,
    pub(crate) floor: Arc<Floor>,
    pub(crate) next_message: u64,
    pub(crate) sections: Vec<Section>,
    pub(crate) next_section: u64,
    pub(crate) arrangement: Arrangement,
    /// What people can take back about conversations.
    pub(crate) chat_log: ChatLog,
    pub(crate) connection: Connection,
    /// Whether a call ended with the connection, until someone was told.
    pub(crate) has_lost_call: bool,
    /// Messages on their way, the oldest first. Also holds deleted ones, which
    /// may return.
    pub(crate) outbox: Vec<MessagePath>,
    /// The oldest first. Also holds messages that are out of reach for now.
    pub(crate) saved: Vec<Saved>,
    /// The one changed last at the end. Also holds drafts that are out of reach
    /// for now.
    pub(crate) drafts: Vec<Draft>,
    /// In the order they were written.
    pub(crate) scheduled: Vec<Scheduled>,
    /// Also deleted ones, so they can come back.
    pub(crate) docs: Vec<Doc>,
    pub(crate) thread_marks: Vec<ThreadMark>,
    /// Also deleted ones, because old messages name them.
    pub(crate) teams: Vec<Team>,
    pub(crate) emoji: Vec<CustomEmoji>,
    /// The one used last at the start.
    pub(crate) recent_emoji: Vec<Emoji>,
    /// Counts what was pinned, saved, drafted, scheduled, attached, named, or
    /// written in a document.
    pub(crate) next_keep: u64,
    pub(crate) setup: Setup,
    /// What keeps notices away, and what they would have said.
    pub(crate) quiet: Quiet,
    /// News that nobody was told about yet.
    pub(crate) arrivals: Vec<Arrival>,
    pub(crate) company: Company,
    /// In the order they began, also those that are over.
    pub(crate) calls: Vec<Call>,
    /// Also cancelled ones, so they can come back.
    pub(crate) meetings: Vec<Meeting>,
    /// The words searched for before, the newest first.
    pub(crate) recent_searches: Vec<Arc<str>>,
    pub(crate) robots: Robots,
    /// The other workspaces on this computer, also those of other accounts.
    /// Only the open one has any.
    pub(crate) parked: Vec<Workspace>,
    /// Whoever is in, or was in last. Only that of the open workspace counts.
    pub(crate) account: Account,
    /// The address of the account that this workspace belongs to. It is blank
    /// in a file from before there were several.
    pub(crate) owner: Arc<str>,
    /// The workspace on this computer that this one was joined from.
    pub(crate) origin: Option<WorkspaceId>,
    /// The higher one was opened later.
    pub(crate) opened: u64,
    /// How many minutes the clock on the wall shows more than UTC. Counts only
    /// for a workspace on a server.
    pub(crate) utc_offset: i64,
    /// What ties a workspace on a server to its copy. Whatever takes the place
    /// of this one has none, so it sends nothing.
    pub(crate) link: Option<Link>,
    /// What only a server decides, on its way there.
    pub(crate) wishes: Wishes,
}

impl Workspace {
    /// The company's name.
    pub fn name(&self) -> &Arc<str> {
        &self.name
    }

    pub fn me(&self) -> MemberId {
        self.me
    }

    pub fn now(&self) -> Moment {
        self.clock.now()
    }

    /// Everyone who works here now.
    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// Also finds someone who left, because their work stays.
    pub fn member(&self, id: MemberId) -> Option<&Member> {
        let member = self.member_ix.get(&id).map(|&ix| &self.members[ix]);
        member.or_else(|| self.former_members.iter().find(|it| it.id == id))
    }

    pub(crate) fn member_mut(&mut self, id: MemberId) -> Option<&mut Member> {
        let mut members = self.members.iter_mut().chain(&mut self.former_members);
        members.find(|it| it.id == id)
    }

    /// Every conversation, including those the current member may not see.
    /// Channels come before chats.
    pub fn conversations(&self) -> &[Conversation] {
        &self.conversations
    }

    pub fn conversation(&self, id: ConversationId) -> Option<&Conversation> {
        self.conversations.iter().find(|chat| chat.id == id)
    }

    pub(crate) fn conversation_mut(&mut self, id: ConversationId) -> Option<&mut Conversation> {
        self.conversations.iter_mut().find(|chat| chat.id == id)
    }

    pub fn direct_with(&self, member: MemberId) -> Option<ConversationId> {
        self.conversations
            .iter()
            .find(|chat| chat.kind == ConversationKind::Direct(member))
            .map(|chat| chat.id)
    }

    /// All tasks that the current member may see, in the order people arranged
    /// them.
    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.task_order.iter().filter_map(|id| self.task(*id))
    }

    pub fn task(&self, id: TaskId) -> Option<&Task> {
        let task = self.tasks.get(&id)?;
        self.project(task.project).is_some().then_some(task)
    }

    /// Blank text is ignored, and a title is always one line.
    pub fn rename_task(&mut self, id: TaskId, title: &str) -> bool {
        let title: Arc<str> = title_line(title).into();
        !title.is_empty()
            && self.change_task(id, |task| {
                let from = swap(&mut task.title, title.clone())?;
                Some(ChangeKind::Title { from, to: title })
            })
            && {
                self.settle_task(id);
                true
            }
    }

    /// Blank text removes the description.
    pub fn describe_task(&mut self, id: TaskId, description: &str) -> bool {
        let description = description.trim();
        self.change_task(id, |task| {
            let to: Arc<str> = description.into();
            swap(&mut task.description, to.clone()).map(|from| ChangeKind::Description { from, to })
        })
    }

    pub fn set_task_priority(&mut self, id: TaskId, to: Priority) -> bool {
        self.change_task(id, |task| {
            swap(&mut task.priority, to).map(|from| ChangeKind::Priority { from, to })
        })
    }

    /// Gives a task to someone else, which is a handoff. A private task stays
    /// where it is.
    pub fn set_task_owner(&mut self, id: TaskId, to: MemberId) -> bool {
        let is_given = self.can_work_on(id, to)
            && self.change_task(id, |task| {
                swap(&mut task.owner, to).map(|from| ChangeKind::Owner { from, to })
            });
        if is_given && to != self.me {
            self.hope_for(Cue::Gave(id));
        }
        is_given
    }

    /// Puts a task into a group and gives it a place. Next to itself means it
    /// stays where it is.
    pub fn move_task(&mut self, id: TaskId, group: Group, to: Placement) -> bool {
        if !self.can_change_task(id) {
            return false;
        }
        if matches!(to, Placement::Before(other) | Placement::After(other) if other == id) {
            return self.put_in_group(id, group);
        }
        let Some(from) = self.task_order.iter().position(|other| *other == id) else {
            return false;
        };
        self.task_order.remove(from);
        let find = |id| self.task_order.iter().position(|other| *other == id);
        let to = match to {
            Placement::Before(other) => find(other),
            Placement::After(other) => find(other).map(|ix| ix + 1),
            Placement::Last => None,
        };
        let to = to.unwrap_or(self.task_order.len());
        self.task_order.insert(to, id);
        // A task that a status makes comes after this one.
        let is_changed = self.put_in_group(id, group);
        is_changed || from != to
    }

    /// Adds a task at the top of the list. A blank title or an unknown project
    /// creates nothing. A private one always belongs to its keeper.
    pub fn create_task(&mut self, draft: &TaskDraft) -> Option<TaskId> {
        let title = title_line(&draft.title);
        if title.is_empty() {
            return None;
        }
        let project = self.project(draft.project);
        let project = project.filter(|project| !project.is_archived)?;
        let (prefix, keeper) = (project.prefix.clone(), project.keeper);
        let dates = Dates {
            start: draft.start,
            due: None,
        }
        .due_on(draft.due);
        // Nobody gets new work after they left.
        let owner = Some(draft.owner).filter(|owner| self.is_active(*owner));
        let number = self.next_number(draft.project);
        let id = self.next_task_id();
        let wanted = draft.stage.filter(|stage| {
            let stage = self.stage(*stage);
            stage
                .is_some_and(|stage| stage.project == draft.project && self.is_stage_live(stage.id))
        });
        let stage = wanted.unwrap_or_else(|| self.stage_for(draft.project, draft.status));
        let status = self.stage(stage).map_or(draft.status, |stage| stage.kind);
        let task = Task {
            id,
            number,
            key: format!("{prefix}-{number}").into(),
            former: Vec::new(),
            title: title.into(),
            description: draft.description.trim().into(),
            project: draft.project,
            status,
            stage,
            priority: draft.priority,
            owner: keeper.or(owner).unwrap_or(self.me),
            helpers: Vec::new(),
            start: dates.start,
            due: dates.due,
            tags: draft.tags.clone(),
            history: vec![Change {
                by: self.actor(),
                at: self.now(),
                what: ChangeKind::Created,
            }],
            steps: Vec::new(),
            comments: Vec::new(),
            files: Vec::new(),
            parent: None,
            subtasks: Vec::new(),
            fields: Vec::new(),
            repeat: draft.repeat.filter(|_| status != TaskStatus::Done),
            follow_up: None,
        };
        self.tasks.insert(id, task);
        self.task_order.insert(0, id);
        self.fill_in(id, draft);
        if self
            .tasks
            .get(&id)
            .is_some_and(|task| task.owner != self.me)
        {
            self.hope_for(Cue::Gave(id));
        }
        self.hear_task(
            id,
            &ChangeKind::Status {
                from: stage,
                to: stage,
            },
        );
        for tag in &draft.tags {
            self.hear_task(id, &ChangeKind::Tagged(*tag));
        }
        Some(id)
    }

    /// Adds what depends on where a new task belongs.
    fn fill_in(&mut self, id: TaskId, draft: &TaskDraft) {
        for (field, value) in &draft.fields {
            self.set_task_field(id, *field, Some(value.clone()));
        }
        if let Some(task) = self.tasks.get_mut(&id) {
            // Everything so far belongs to its first entry.
            task.history.truncate(1);
        }
        if let Some(template) = draft.template {
            self.fill_from_template(id, template);
        }
    }

    /// Creates a task from a message and links the two. A message that already
    /// has a task keeps it, and one that others read tells nothing about a
    /// private task.
    pub fn create_task_from(
        &mut self,
        chat: ConversationId,
        message: MessageId,
        draft: &TaskDraft,
    ) -> Option<TaskId> {
        let path = self.locate(chat, message)?;
        if !self.message_at(path)?.is_free_for_task() {
            return None;
        }
        let id = self.create_task(draft)?;
        self.link_task(chat, message, id);
        Some(id)
    }

    /// Deletes a task, the links from its messages, and what the inbox says
    /// about it.
    pub fn delete_task(&mut self, id: TaskId) -> Option<DeletedTask> {
        if !self.can_change_task(id) {
            return None;
        }
        let task = self.tasks.remove(&id)?;
        self.spend_number(task.project, task.number);
        let is_about = |item: &mut InboxItem| item.source.task() == Some(id);
        let inbox = self.inbox.extract_if(.., is_about).collect();
        self.last_names.insert(id, SharedTask::of(&task));
        self.settle_task(id);
        Some(DeletedTask { task, inbox })
    }

    /// Puts a deleted task back where it was. Fails if it is already back.
    pub fn restore_task(&mut self, deleted: &DeletedTask) -> bool {
        let id = deleted.task.id;
        if self.tasks.contains_key(&id) {
            return false;
        }
        self.tasks.insert(id, deleted.task.clone());
        // A server may have taken its place away.
        if !self.task_order.contains(&id) {
            self.task_order.insert(0, id);
        }
        self.settle_place(id);
        self.settle_setup(id);
        self.settle_series(id);
        self.arrange_steps(id);
        self.break_circles(id);
        self.settle_task(id);
        for item in &deleted.inbox {
            self.put_news(*item);
        }
        for step in std::mem::take(&mut self.late_steps) {
            self.restore_step(&step);
        }
        for comment in std::mem::take(&mut self.late_comments) {
            self.restore_comment(&comment);
        }
        true
    }

    /// The project a conversation works on, or that of the latest task made in
    /// it.
    pub fn recent_project(&self, chat: ConversationId) -> Option<ProjectId> {
        if let Some(project) = self.channel_project(chat) {
            return Some(project);
        }
        let messages = &self.conversation(chat)?.messages;
        let messages = messages.iter().rev();
        // A shared task comes from somewhere else.
        let mut own = messages.filter(|message| message.shared.is_none());
        let task = own.find_map(|message| message.task)?;
        let project = self.task(task)?.project;
        self.is_project_open(project).then_some(project)
    }

    pub(crate) fn next_entry(&mut self) -> u64 {
        self.next_entry += 1;
        self.next_entry - 1
    }

    /// Changes a task and adds what the change was to its history. One in an
    /// archived project stays as it is.
    pub(crate) fn change_task(
        &mut self,
        id: TaskId,
        change: impl FnOnce(&mut Task) -> Option<ChangeKind>,
    ) -> bool {
        self.can_change_task(id) && self.settle_change(id, change)
    }

    /// The same in any project, for what follows from bringing something back.
    pub(crate) fn settle_change(
        &mut self,
        id: TaskId,
        change: impl FnOnce(&mut Task) -> Option<ChangeKind>,
    ) -> bool {
        let (by, at) = (self.actor(), self.now());
        let Some(task) = self.tasks.get_mut(&id) else {
            return false;
        };
        let Some(what) = change(task) else {
            return false;
        };
        task.record(by, at, what.clone());
        // A status also changes when a project changes its statuses, which is
        // no progress. See `set_task_stage`.
        if !matches!(what, ChangeKind::Status { .. }) {
            self.hear_task(id, &what);
        }
        true
    }

    pub fn floor(&self) -> &Arc<Floor> {
        &self.floor
    }

    pub(crate) fn edit_me(&mut self, edit: impl FnOnce(&mut Member)) {
        if let Some(&ix) = self.member_ix.get(&self.me) {
            edit(&mut self.members[ix]);
        }
    }

    pub fn set_my_presence(&mut self, presence: Presence) {
        self.edit_me(|me| me.presence = presence);
    }

    pub fn set_my_look(&mut self, look: Look) {
        self.edit_me(|me| me.look = look);
    }

    /// Everyone needs a name, so an empty one changes nothing, and neither does
    /// one that is too long.
    pub fn set_my_name(&mut self, name: &str) -> bool {
        let Ok(name) = Member::check_name(name) else {
            return false;
        };
        let is_other = self.member(self.me).is_some_and(|it| *it.name != name);
        let to = ProfileField::Name {
            value: name.clone(),
        };
        if is_other && self.decides(|| Command::ChangeProfile { to }) {
            self.edit_me(|me| me.name = name.into());
        }
        true
    }

    pub fn set_my_role(&mut self, role: &str) {
        let role = role.trim();
        let is_other = self.member(self.me).is_some_and(|it| *it.role != *role);
        let to = ProfileField::Job { value: role.into() };
        if is_other && self.decides(|| Command::ChangeProfile { to }) {
            self.edit_me(|me| me.role = role.into());
        }
    }

    /// Changes how others reach the current member.
    pub fn set_my_contact(&mut self, edit: impl FnOnce(&mut Contact)) {
        self.edit_me(|me| edit(&mut me.contact));
    }

    /// Tells others what the current member is doing. Without a text the status
    /// goes away.
    pub fn set_my_status(&mut self, text: &str, until: Option<Moment>) {
        let text = text.trim();
        let status = (!text.is_empty()).then(|| Status {
            text: text.into(),
            until,
        });
        self.edit_me(|me| me.status = status);
    }

    /// What someone says they are doing, unless its time has passed.
    pub fn status(&self, id: MemberId) -> Option<&Status> {
        let status = self.member(id)?.status.as_ref()?;
        (!status.is_over(self.now())).then_some(status)
    }

    pub fn message(&self, chat: ConversationId, id: MessageId) -> Option<&Message> {
        // Most lookups are for something recent.
        let mut messages = self.conversation(chat)?.messages.iter().rev();
        messages.find(|message| message.id == id)
    }

    /// Adds a message from the current member. Blank text is ignored.
    pub fn post(&mut self, chat: ConversationId, body: &str) -> Option<MessageId> {
        self.post_with(chat, body, Vec::new())
    }

    /// The same with files, which need no words.
    pub fn post_with(
        &mut self,
        chat: ConversationId,
        body: &str,
        files: Vec<Attachment>,
    ) -> Option<MessageId> {
        let mut message = self.compose(chat, body, files.is_empty())?;
        message.files = files;
        let id = self.send(chat, message)?;
        // Whoever writes in a conversation has it on screen.
        self.conversation_mut(chat)?.mine.is_kept_unread = false;
        self.hope_for(Cue::Said(MessagePath::in_chat(chat, id)));
        Some(id)
    }

    pub(crate) fn send(&mut self, chat: ConversationId, message: Message) -> Option<MessageId> {
        if !self.can_post(chat) {
            return None;
        }
        let path = MessagePath::in_chat(chat, message.id);
        self.conversation_mut(chat)?.messages.push(message);
        self.queue(path);
        self.hear_message(path);
        Some(path.id)
    }

    pub fn reply(
        &mut self,
        chat: ConversationId,
        parent: MessageId,
        body: &str,
    ) -> Option<MessageId> {
        self.reply_with(chat, parent, body, Vec::new(), false)
    }

    /// Replies with files, which need no words, and shows the reply in the
    /// conversation as well if `is_also_in_chat`.
    pub fn reply_with(
        &mut self,
        chat: ConversationId,
        parent: MessageId,
        body: &str,
        files: Vec<Attachment>,
        is_also_in_chat: bool,
    ) -> Option<MessageId> {
        // What a thread shows in the conversation is answered in the thread.
        let said_in = self.message(chat, parent)?.said_in;
        let parent = said_in.and_then(|path| path.parent).unwrap_or(parent);
        let mut message = self.compose(chat, body, files.is_empty())?;
        message.files.clone_from(&files);
        let id = message.id;
        self.conversation_mut(chat)?
            .messages
            .iter_mut()
            .find(|message| message.id == parent)?
            .replies
            .push(message);
        let path = MessagePath {
            chat,
            parent: Some(parent),
            id,
        };
        self.queue(path);
        self.hear_message(path);
        self.seen_until(path);
        if is_also_in_chat && self.can_post(chat) {
            let said_in = self.locate(chat, id);
            let mut echo = self.compose(chat, body, files.is_empty())?;
            (echo.said_in, echo.files) = (said_in, files);
            self.send(chat, echo)?;
        }
        self.hope_for(Cue::Said(path));
        Some(id)
    }

    /// Replies in a thread and shows the reply in the conversation as well.
    pub fn reply_also_in_chat(
        &mut self,
        chat: ConversationId,
        parent: MessageId,
        body: &str,
    ) -> Option<MessageId> {
        self.reply_with(chat, parent, body, Vec::new(), true)
    }

    pub fn mark_read(&mut self, id: ConversationId) {
        if let Some(chat) = self.conversation_mut(id) {
            chat.first_unread = None;
            chat.mine.is_kept_unread = false;
        }
        self.read_mentions(id);
    }

    /// A new message of the current member. It needs words unless it will bring
    /// something else along.
    pub(crate) fn compose(
        &mut self,
        chat: ConversationId,
        body: &str,
        needs_words: bool,
    ) -> Option<Message> {
        let body = body.trim();
        if body.is_empty() && needs_words || !self.can_write(chat) {
            return None;
        }
        let id = self.next_message_id();
        let mut message = Message::new(id, self.me, self.now(), body);
        message.delivery = self.first_delivery();
        Some(message)
    }
}

fn title_line(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Sets a value and returns the old one if it was different.
fn swap<T: PartialEq>(slot: &mut T, value: T) -> Option<T> {
    (*slot != value).then(|| std::mem::replace(slot, value))
}

stored! {
    struct Workspace {
        id, name, me, members, former_members, staff_log, invites, invite_link, audit,
        conversations, projects, tasks, task_order, next_task, next_entry, tags, tag_log, step_log,
        spent_numbers, task_claims, last_names, late_steps, late_comments, bonds, bond_log,
        spot_log, parent_log, inbox, floor, next_message, sections, next_section, arrangement,
        chat_log, connection, outbox, saved, drafts, scheduled, docs, thread_marks, teams, emoji,
        recent_emoji, next_keep, setup, quiet, arrivals, company, calls, meetings, recent_searches,
        robots, parked, account, owner, origin, opened, utc_offset = WIB,
    } except {
        clock = WorkClock::starting_at(Moment::new(0, 0, 0)), member_ix = HashMap::new(),
        has_lost_call = false, link = None, wishes = Wishes::default(),
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        ConversationId, Delivery, Group, InboxReason, InboxSource, MemberId, Message, MessageId,
        MessagePath, Placement, ProjectId, TaskDraft, TaskId, TaskStatus, Workspace, mock,
    };

    const OPERATIONS: ConversationId = ConversationId(2);

    fn draft(title: &str) -> TaskDraft {
        TaskDraft {
            title: title.into(),
            ..TaskDraft::blank(ProjectId(1), MemberId(1))
        }
    }

    fn source_of(workspace: &Workspace, id: TaskId) -> Option<(MessagePath, &Message)> {
        workspace.messages_about(id).into_iter().next()
    }

    fn order(workspace: &Workspace) -> Vec<TaskId> {
        workspace.tasks().map(|task| task.id).collect()
    }

    #[test]
    fn moving_a_task_places_it_before_another() {
        let mut workspace = mock::workspace();
        let ids = order(&workspace);

        assert!(workspace.move_task(
            ids[3],
            Group::Status(TaskStatus::Blocked),
            Placement::Before(ids[1])
        ));
        assert_eq!(order(&workspace)[..4], [ids[0], ids[3], ids[1], ids[2]]);
        assert_eq!(
            workspace.task(ids[3]).map(|task| task.status),
            Some(TaskStatus::Blocked)
        );

        assert!(!workspace.move_task(
            ids[3],
            Group::Status(TaskStatus::Blocked),
            Placement::Before(ids[1])
        ));
        assert!(workspace.move_task(
            ids[3],
            Group::Status(TaskStatus::Done),
            Placement::After(ids[3])
        ));
        assert_eq!(order(&workspace)[..4], [ids[0], ids[3], ids[1], ids[2]]);
        assert!(workspace.move_task(
            ids[0],
            Group::Status(TaskStatus::Done),
            Placement::After(ids[3])
        ));
        assert_eq!(order(&workspace)[..4], [ids[3], ids[0], ids[1], ids[2]]);
        assert!(workspace.move_task(ids[0], Group::Status(TaskStatus::Done), Placement::Last));
        assert_eq!(order(&workspace).last(), Some(&ids[0]));
        assert_eq!(order(&workspace).len(), ids.len());
    }

    #[test]
    fn a_task_from_a_message_is_linked_until_it_is_removed() {
        let mut workspace = mock::workspace();
        let chat = &workspace.conversations()[0];
        let (chat, message) = (chat.id, chat.messages[0].id);
        let linked = |workspace: &Workspace, message: MessageId| {
            workspace.message(chat, message).and_then(|item| item.task)
        };

        let id = workspace
            .create_task_from(chat, message, &draft("  Siapkan \n gudang "))
            .expect("the message has no task yet");
        assert_eq!(linked(&workspace, message), Some(id));
        assert_eq!(
            source_of(&workspace, id).map(|(path, _)| path.chat),
            Some(chat)
        );
        assert_eq!(
            workspace.task(id).map(|task| &*task.title),
            Some("Siapkan gudang")
        );
        assert!(
            workspace
                .create_task_from(chat, message, &draft("Lagi"))
                .is_none()
        );

        assert!(workspace.delete_task(id).is_some());
        assert_eq!(linked(&workspace, message), None);
        assert!(workspace.tasks().all(|task| task.id != id));
    }

    #[test]
    fn a_task_takes_another_title_and_a_description() {
        let mut workspace = mock::workspace();
        let id = workspace.create_task(&draft("Baru")).expect("a title");

        assert!(!workspace.rename_task(id, " \n "));
        assert!(!workspace.rename_task(id, " Baru "));
        assert!(workspace.rename_task(id, "Lebih\n  jelas"));
        assert!(workspace.describe_task(id, " *Tujuan*\n- satu\n"));
        let task = workspace.task(id).expect("the task");
        assert_eq!(&*task.title, "Lebih jelas");
        assert_eq!(&*task.description, "*Tujuan*\n- satu");

        assert!(workspace.describe_task(id, "  "));
        assert!(!workspace.describe_task(id, ""));
    }

    #[test]
    fn a_deleted_task_returns_to_every_place_it_was() {
        let mut workspace = mock::workspace();
        let task = workspace
            .inbox()
            .find_map(|item| match item.source {
                InboxSource::Task(id) => Some(id),
                _ => None,
            })
            .expect("a task in the inbox");
        let (linked, message) = workspace
            .conversations()
            .iter()
            .flat_map(|chat| &chat.messages)
            .find_map(|message| Some((message.task?, message.id)))
            .expect("a task from a message");
        let about = |workspace: &Workspace| -> Vec<MessageId> {
            let messages = workspace.messages_about(linked).into_iter();
            messages.map(|(_, item)| item.id).collect()
        };
        let messages = about(&workspace);
        assert!(messages.contains(&message));
        let inbox: Vec<_> = workspace.inbox().map(|item| item.id).collect();
        let before = order(&workspace);

        for id in [task, linked] {
            let deleted = workspace.delete_task(id).expect("deleted");
            assert!(workspace.delete_task(id).is_none());
            assert!(workspace.task(id).is_none() && source_of(&workspace, id).is_none());
            assert!(workspace.restore_task(&deleted));
            assert!(!workspace.restore_task(&deleted));
        }

        assert_eq!(order(&workspace), before);
        let now: Vec<_> = workspace.inbox().map(|item| item.id).collect();
        assert_eq!(now, inbox);
        assert_eq!(about(&workspace), messages);
    }

    #[test]
    fn a_message_and_its_task_find_each_other_in_any_order() {
        for message_goes_first in [true, false] {
            for message_returns_first in [true, false] {
                let mut workspace = mock::workspace();
                let chat = workspace.conversations()[0].id;
                let message = workspace.post(chat, "Pesan rak").expect("a message");
                let task = workspace
                    .create_task_from(chat, message, &draft("Pesan rak"))
                    .expect("a task");
                let path = MessagePath {
                    chat,
                    parent: None,
                    id: message,
                };

                let gone = message_goes_first.then(|| workspace.delete_message(path));
                let deleted_task = workspace.delete_task(task).expect("deleted");
                let deleted = gone.unwrap_or_else(|| workspace.delete_message(path));
                let deleted_message = deleted.expect("deleted");
                if message_returns_first {
                    assert!(workspace.restore_message(&deleted_message));
                    assert!(workspace.restore_task(&deleted_task));
                } else {
                    assert!(workspace.restore_task(&deleted_task));
                    assert!(workspace.restore_message(&deleted_message));
                }

                let source = source_of(&workspace, task).map(|(_, item)| item.id);
                assert_eq!(source, Some(message));
            }
        }
    }

    #[test]
    fn a_message_returns_to_the_newest_of_its_tasks() {
        let mut workspace = mock::workspace();
        let chat = workspace.conversations()[0].id;
        let message = workspace.post(chat, "Pesan rak").expect("a message");
        let make = |workspace: &mut Workspace| {
            let task = workspace.create_task_from(chat, message, &draft("Pesan rak"));
            task.expect("a task")
        };
        let old = make(&mut workspace);
        let deleted_old = workspace.delete_task(old).expect("deleted");
        let new = make(&mut workspace);
        workspace.restore_task(&deleted_old);

        let deleted_new = workspace.delete_task(new).expect("deleted");
        workspace.restore_task(&deleted_new);

        assert!(source_of(&workspace, old).is_none());
        assert_eq!(
            source_of(&workspace, new).map(|(_, item)| item.id),
            Some(message)
        );
    }

    #[test]
    fn tasks_deleted_one_after_another_return_in_any_order() {
        let mut workspace = mock::workspace();
        let before = order(&workspace);
        let deleted: Vec<_> = before[1..4]
            .iter()
            .filter_map(|id| workspace.delete_task(*id))
            .collect();
        for ix in [1, 0, 2] {
            workspace.restore_task(&deleted[ix]);
        }
        assert_eq!(order(&workspace), before);
    }

    #[test]
    fn the_key_of_a_deleted_task_is_not_used_again() {
        let mut workspace = mock::workspace();
        let id = workspace.create_task(&draft("Baru")).expect("a title");
        let deleted = workspace.delete_task(id).expect("deleted");
        let next = workspace.create_task(&draft("Lain")).expect("a title");

        let task = workspace.task(next).expect("the task");
        assert_ne!(&task.key, deleted.key());
    }

    #[test]
    fn new_tasks_get_the_next_key_of_their_project() {
        let mut workspace = mock::workspace();
        let highest = workspace
            .tasks()
            .filter(|task| task.project == ProjectId(1))
            .map(|task| task.number)
            .max()
            .expect("the project has tasks");

        assert!(workspace.create_task(&draft("  ")).is_none());
        let id = workspace.create_task(&draft("Baru")).expect("a title");

        let key = workspace.task(id).map(|task| task.key.to_string());
        assert_eq!(key, Some(format!("PG-{}", highest + 1)));
        assert_eq!(order(&workspace)[0], id);
    }

    #[test]
    fn giving_a_task_away_records_the_handoff() {
        let mut workspace = mock::workspace();
        let id = workspace.create_task(&draft("Baru")).expect("a title");

        assert!(!workspace.set_task_owner(id, MemberId(1)));
        assert!(workspace.set_task_owner(id, MemberId(4)));

        let handoffs = workspace.task(id).expect("the task exists").handoffs();
        let people: Vec<_> = handoffs.map(|step| (step.from, step.to)).collect();
        assert_eq!(people, [(MemberId(1), MemberId(4))]);
    }

    #[test]
    fn posting_appends_trimmed_text_and_ignores_blank() {
        let mut workspace = mock::workspace();
        let chat = workspace.conversations()[0].id;
        let before = workspace.conversations()[0].messages.len();

        assert!(workspace.post(chat, "  \n ").is_none());
        let id = workspace.post(chat, "  halo ").expect("text is not blank");

        let messages = &workspace.conversations()[0].messages;
        assert_eq!(messages.len(), before + 1);
        assert_eq!(workspace.message(chat, id).map(|m| &*m.body), Some("halo"));
    }

    #[test]
    fn a_task_has_one_status_everywhere() {
        let mut workspace = mock::workspace();
        let task = workspace.tasks().next().expect("mock tasks").id;

        assert!(workspace.set_task_status(task, TaskStatus::Done));
        assert!(!workspace.set_task_status(task, TaskStatus::Done));

        assert_eq!(
            workspace.task(task).map(|task| task.status),
            Some(TaskStatus::Done)
        );
    }

    #[test]
    fn reading_a_conversation_reads_its_mentions_but_not_its_threads() {
        let mut workspace = mock::workspace();
        let unread = |workspace: &Workspace| {
            let items = workspace.inbox().filter(|item| item.is_unread());
            items.count()
        };
        let before = unread(&workspace);
        assert_eq!(workspace.unread_mentions(OPERATIONS), 2);

        workspace.mark_read(OPERATIONS);
        assert_eq!(workspace.unread_mentions(OPERATIONS), 0);
        assert_eq!(unread(&workspace), before - 2);

        let (chat, parent) = workspace
            .inbox()
            .find_map(|item| match item.source {
                InboxSource::Message { chat, parent, .. } if item.is_unread() => {
                    Some((chat, parent?))
                }
                _ => None,
            })
            .expect("an unread mention in a thread");
        workspace.mark_read(chat);
        assert_eq!(unread(&workspace), before - 2);
        assert!(workspace.read_thread(chat, parent));
        assert_eq!(unread(&workspace), before - 3);
    }

    #[test]
    fn clearing_can_be_undone_without_changing_what_was_read() {
        let mut workspace = mock::workspace();
        let before: Vec<_> = workspace.inbox().copied().collect();
        let ids: Vec<_> = before.iter().take(3).map(|item| item.id).collect();

        assert!(workspace.set_inbox_cleared(&ids, true));
        assert!(!workspace.set_inbox_cleared(&ids, true));
        assert_eq!(workspace.inbox().count(), before.len() - 3);

        assert!(workspace.set_inbox_cleared(&ids, false));
        assert_eq!(workspace.inbox().copied().collect::<Vec<_>>(), before);
    }

    #[test]
    fn every_inbox_item_has_a_source_and_the_newest_comes_first() {
        let mut workspace = mock::workspace();
        let items: Vec<_> = workspace.inbox().copied().collect();
        assert!(items.is_sorted_by(|a, b| a.at >= b.at));
        for item in &items {
            assert_eq!(item.from == workspace.me(), item.reason.is_date());
            match item.source {
                InboxSource::Task(id) if item.reason.is_date() => {
                    let task = workspace.task(id).expect("the task exists");
                    let due = task.due.expect("a date").day();
                    assert_eq!(due < mock::TODAY, item.reason == InboxReason::Overdue);
                }
                InboxSource::Task(id) => {
                    let task = workspace.task(id).expect("the task exists");
                    assert_eq!(task.owner, workspace.me());
                    let last = task.handoffs().last().map(|step| (step.from, step.at));
                    assert_eq!(last, Some((item.from, item.at)));
                }
                InboxSource::Comment(task, id) => {
                    let task = workspace.task(task).expect("the task exists");
                    let comment = task.comment(id).expect("the comment exists");
                    assert_eq!((comment.author, comment.at), (item.from, item.at));
                }
                InboxSource::Approval(id) => assert!(workspace.approval(id).is_some()),
                InboxSource::Run(_, id) => assert!(workspace.rule_run(id).is_some()),
                InboxSource::CheckIn(id, _) => assert!(workspace.goal(id).is_some()),
                InboxSource::DocComment(doc, id) => {
                    assert!(workspace.doc_words(doc, id, item.at).is_some());
                }
                InboxSource::Message { .. } if item.reason == InboxReason::Reaction => {
                    let path = item.source.path().expect("a message");
                    assert!(workspace.reactors(path).contains(&item.from));
                }
                InboxSource::Message { .. } => {
                    let message = workspace.inbox_message(item).expect("the message exists");
                    assert_eq!((message.author, message.at), (item.from, item.at));
                }
            }
        }

        let task = items.iter().find_map(|item| match item.source {
            InboxSource::Task(id) => Some(id),
            _ => None,
        });
        let task = task.expect("an assigned task");
        let about = items.iter().filter(|it| it.source.task() == Some(task));
        workspace.delete_task(task);
        assert_eq!(workspace.inbox().count(), items.len() - about.count());
    }

    #[test]
    fn resending_clears_the_failure_once() {
        let mut workspace = mock::workspace();
        let (chat, message) = workspace
            .conversations()
            .iter()
            .find_map(|chat| {
                let failed = chat
                    .messages
                    .iter()
                    .find(|message| message.delivery == Delivery::Failed)?;
                Some((chat.id, failed.id))
            })
            .expect("mock data contains a failed message");

        assert!(workspace.resend(chat, message));
        assert!(!workspace.resend(chat, message));
    }

    #[test]
    fn a_status_ends_by_itself() {
        let mut workspace = mock::workspace();
        let (me, now) = (workspace.me(), workspace.now());
        workspace.set_my_status("  Rapat  ", Some(now.plus_minutes(30)));
        assert_eq!(
            workspace.status(me).map(|status| &*status.text),
            Some("Rapat")
        );
        assert!(workspace.next_wake() <= 30);

        workspace.set_my_status("Rapat", Some(now));
        assert_eq!(workspace.status(me), None);
        workspace.set_my_status("Rapat", None);
        assert!(workspace.status(me).is_some());
        workspace.set_my_status("  ", None);
        assert_eq!(workspace.status(me), None);
    }

    #[test]
    fn a_name_cannot_be_emptied() {
        let mut workspace = mock::workspace();
        assert!(workspace.set_my_name(" Bima S. "));
        assert!(!workspace.set_my_name("  "));
        let me = workspace.member(workspace.me()).expect("me");
        assert_eq!(&*me.name, "Bima S.");
    }
}
