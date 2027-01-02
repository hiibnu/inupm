//! What the screen should show: the copy of the server with everything on top
//! that this person changed since. What is said is in `talk.rs`.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{Command, ProfileField, RecordKey, TaskField, Timestamp};

use super::{
    base::Base,
    bin::Bin,
    convert,
    docs::ViewDoc,
    goals::{Goals, KnownGoal},
    inbox::Inbox,
    personal::Personal,
    rules::Rules,
    talk::{Chat, Line},
    view_comments::Talk,
    view_own::SectionAliases,
};
use crate::{ConversationId, MemberId, MessageId, ProjectId, TaskId};

/// Conversations that have another name on the server than the one that this
/// person made them with.
pub(super) type Aliases = HashMap<wire::ConversationId, wire::ConversationId>;

/// The same for tags whose name somebody else gave to one first.
pub(super) type TagAliases = HashMap<wire::TagId, wire::TagId>;

#[derive(Clone, Debug)]
pub(super) struct View {
    pub me: MemberId,
    pub workspace: Option<wire::Workspace>,
    pub members: Vec<wire::Member>,
    pub emoji: Vec<wire::CustomEmoji>,
    pub chats: BTreeMap<ConversationId, Chat>,
    /// The oldest first.
    pub saved: Vec<wire::Saved>,
    pub projects: BTreeMap<ProjectId, Arc<wire::Project>>,
    pub tasks: HashMap<TaskId, Arc<wire::Task>>,
    /// Every task once.
    pub order: Vec<TaskId>,
    pub tags: BTreeMap<wire::TagId, Arc<wire::Tag>>,
    pub templates: BTreeMap<wire::TemplateId, Arc<wire::Template>>,
    pub docs: BTreeMap<wire::DocId, ViewDoc>,
    pub goals: Arc<Goals>,
    pub rules: Arc<Rules>,
    /// Those that live.
    pub calls: BTreeMap<wire::MessageId, wire::Call>,
    /// Also cancelled ones, as far as a line here or the bin tells of them.
    pub meetings: BTreeMap<wire::MessageId, wire::Meeting>,
    /// Of tasks that somebody looked at or commented on.
    pub comments: HashMap<TaskId, Talk>,
    pub aliases: Aliases,
    pub tag_aliases: TagAliases,
    pub section_aliases: SectionAliases,
    pub personal: Personal,
    pub inbox: Arc<Inbox>,
    /// The same without the queue.
    pub inbox_there: Arc<Inbox>,
    /// Tasks that the server does not have yet. Their keys are a guess.
    pub(super) made_tasks: Vec<TaskId>,
    /// Tasks whose rank does not say where they stand, because the queue put
    /// them there.
    moved: HashSet<TaskId>,
    /// What the queue deleted.
    pub(super) gone_lines: HashMap<MessageId, Line>,
    pub(super) gone_tasks: HashMap<TaskId, Arc<wire::Task>>,
    pub(super) gone_comments: HashMap<wire::CommentId, Arc<wire::Comment>>,
    pub(super) gone_templates: HashMap<wire::TemplateId, Arc<wire::Template>>,
    pub(super) gone_approvals: HashSet<wire::ApprovalId>,
    pub(super) gone_docs: HashMap<wire::DocId, ViewDoc>,
    pub(super) gone_doc_comments: HashMap<wire::DocCommentId, Arc<wire::DocComment>>,
    pub(super) gone_goals: HashMap<wire::GoalId, Arc<KnownGoal>>,
    pub(super) gone_check_ins: HashMap<wire::CheckInId, Arc<wire::CheckIn>>,
    pub(super) gone_rules: HashMap<wire::RuleId, Arc<wire::Rule>>,
    /// When the versions were made that the queue brings back.
    pub(super) doc_times: HashMap<(wire::DocId, u32), Timestamp>,
    /// How many messages and comments the queue sent.
    pub(super) sent: u64,
}

impl View {
    pub fn of(base: &Base, me: MemberId, aliases: Aliases, tag_aliases: TagAliases) -> Self {
        let chats = base.chats.iter();
        let chats = chats.filter_map(|(id, chat)| Some(((*id).into(), Chat::of(chat)?)));
        let mut meetings = base.meetings.clone();
        for message in base.chats.values().flat_map(|it| it.messages.values()) {
            if let wire::MessageContent::Line { line } = &message.content
                && let wire::ChatLine::Meeting { meeting } = line
            {
                let known = meetings.entry(meeting.id);
                known.or_insert_with(|| meeting.clone());
            }
        }
        let is_known = |task: &&Arc<wire::Task>| base.projects.contains_key(&task.project);
        let mut order: Vec<_> = base.tasks.values().filter(is_known).collect();
        order.sort_unstable_by_key(|task| (task.rank, task.id));
        let mut saved: Vec<_> = base.saved.values().copied().collect();
        saved.sort_by_key(|it| (it.at, it.message));
        let projects = base.projects.iter();
        Self {
            me,
            workspace: base.workspace.clone(),
            members: base.members.values().cloned().collect(),
            emoji: base.emoji.values().cloned().collect(),
            chats: chats.collect(),
            saved,
            projects: projects
                .map(|(id, it)| ((*id).into(), it.clone()))
                .collect(),
            tasks: order
                .iter()
                .map(|it| (it.id.into(), Arc::clone(it)))
                .collect(),
            order: order.iter().map(|task| task.id.into()).collect(),
            tags: base.tags.clone(),
            templates: base.templates.clone(),
            docs: ViewDoc::all(base),
            goals: Arc::clone(&base.goals),
            rules: Arc::clone(&base.rules),
            calls: base.calls.clone(),
            meetings,
            comments: Talk::all(base),
            aliases,
            tag_aliases,
            section_aliases: SectionAliases::new(),
            personal: base.personal.clone(),
            inbox: Arc::clone(&base.inbox),
            inbox_there: Arc::clone(&base.inbox),
            made_tasks: Vec::new(),
            moved: HashSet::new(),
            gone_lines: HashMap::new(),
            gone_tasks: HashMap::new(),
            gone_comments: HashMap::new(),
            gone_templates: HashMap::new(),
            gone_approvals: HashSet::new(),
            gone_docs: HashMap::new(),
            gone_doc_comments: HashMap::new(),
            gone_goals: HashMap::new(),
            gone_check_ins: HashMap::new(),
            gone_rules: HashMap::new(),
            doc_times: HashMap::new(),
            sent: 0,
        }
    }

    pub fn lost_task(&self, id: TaskId) -> bool {
        self.gone_tasks.contains_key(&id)
    }

    /// The present value of the same field.
    pub fn field(&self, task: TaskId, like: &TaskField) -> Option<TaskField> {
        field_of(self.tasks.get(&task)?, like)
    }

    /// Does what the server will do, as far as that can be known here. What is
    /// about something that is not here does nothing.
    pub fn apply(&mut self, command: &Command, made: Timestamp, bin: &Bin) {
        self.read_along(command);
        match command {
            Command::CreateTask(task) => self.create(task, made, bin),
            Command::ChangeTask { task, to, only_if } => {
                let id = (*task).into();
                let is_meant = only_if
                    .as_ref()
                    .is_none_or(|it| self.field(id, it).as_ref() == Some(it));
                if !is_meant {
                    return;
                }
                if let TaskField::Whole { value } = to {
                    self.set_whole(id, *value);
                } else if let Some(task) = self.tasks.get_mut(&id) {
                    change(Arc::make_mut(task), to, made);
                    if matches!(to, TaskField::Stage { .. }) {
                        self.settle_end(id, made);
                    }
                }
            }
            Command::PlaceTask { task, after } => {
                self.place((*task).into(), after.map(Into::into));
            }
            Command::DeleteTask { task } => {
                let id = (*task).into();
                if let Some(task) = self.tasks.remove(&id) {
                    self.order.retain(|other| *other != id);
                    self.gone_tasks.insert(id, task);
                }
            }
            Command::RestoreTask { task } => self.restore_task(*task, bin),
            Command::RenameWorkspace { name } => {
                if let Some(workspace) = &mut self.workspace {
                    workspace.name.clone_from(name);
                }
            }
            Command::SetHoliday { day, name } => self.set_holiday(*day, name.as_ref()),
            Command::SetLeaveQuota { member, days } => {
                let mut members = self.members.iter_mut();
                if let Some(member) = members.find(|it| it.id == *member) {
                    member.profile.leave_quota = *days;
                }
            }
            Command::ChangeProfile { to } => self.change_me(to),
            Command::AddEmoji { id, name, file } => self.add_emoji(*id, name, *file),
            Command::DeleteEmoji { emoji } => self.set_deleted(*emoji, true),
            Command::RestoreEmoji { emoji } => self.set_deleted(*emoji, false),
            // Nobody may believe that someone is out before the server says so.
            Command::SetAccess { .. }
            | Command::DeactivateMember { .. }
            | Command::RestoreMember { .. } => {}
            _ if self.apply_inbox(command, made) => {}
            _ if self.apply_own(command, made, bin) => {}
            _ if self.apply_meeting(command, made) => {}
            _ if self.apply_approval(command, made, bin) => {}
            _ if self.apply_doc(command, made, bin) => {}
            _ if self.apply_goal(command, made, bin) => {}
            _ if self.apply_rule(command, made, bin) => {}
            _ if self.apply_work(command, made, bin) => {}
            _ if self.apply_comments(command, made, bin) => {}
            _ => self.apply_talk(command, made, bin),
        }
    }

    /// Notes since when a task is done.
    fn settle_end(&mut self, id: TaskId, made: Timestamp) {
        let Some(task) = self.tasks.get(&id) else {
            return;
        };
        let is_done = self.status(task) == crate::TaskStatus::Done;
        if is_done != task.details.finished_at.is_some()
            && let Some(task) = self.task_mut(id)
        {
            task.details.finished_at = is_done.then_some(made);
        }
    }

    fn set_holiday(&mut self, day: wire::Day, name: Option<&String>) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };
        let holidays = &mut workspace.holidays;
        holidays.retain(|it| it.day != day);
        if let Some(name) = name.cloned() {
            holidays.push(wire::Holiday { day, name });
            holidays.sort_by_key(|it| it.day);
        }
    }

    fn change_me(&mut self, to: &ProfileField) {
        let me = self.me.0;
        let Some(member) = self.members.iter_mut().find(|it| it.id.get() == me) else {
            return;
        };
        let profile = &mut member.profile;
        match to {
            ProfileField::Name { value } => member.name.clone_from(value),
            ProfileField::Job { value } => member.job.clone_from(value),
            ProfileField::Look { value } => profile.look = Some(*value),
            ProfileField::Photo { file } => profile.photo = *file,
            ProfileField::Contact { value } => profile.contact = Some(value.clone()),
            ProfileField::Availability { value } => profile.availability = *value,
            ProfileField::Status { value } => profile.status.clone_from(value),
            ProfileField::Unknown => {}
        }
    }

    fn add_emoji(&mut self, id: wire::EmojiId, name: &str, file: wire::FileId) {
        let is_known = self.emoji.iter().any(|it| it.id == id);
        if let Some(by) = self.me.on_wire().filter(|_| !is_known) {
            self.emoji.push(wire::CustomEmoji {
                id,
                name: name.to_owned(),
                file,
                by,
                is_deleted: false,
            });
        }
    }

    fn set_deleted(&mut self, id: wire::EmojiId, is_deleted: bool) {
        if let Some(emoji) = self.emoji.iter_mut().find(|it| it.id == id) {
            emoji.is_deleted = is_deleted;
        }
    }

    pub(super) fn create(&mut self, new: &wire::NewTask, made: Timestamp, bin: &Bin) {
        let id: TaskId = new.id.into();
        let is_known = self.tasks.contains_key(&id) || self.gone_tasks.contains_key(&id);
        if is_known || !self.projects.contains_key(&new.project.into()) {
            return;
        }
        let Some(created_by) = self.me.on_wire() else {
            return;
        };
        let task = wire::Task {
            id: new.id,
            project: new.project,
            number: self.next_number(new.project),
            title: new.title.clone(),
            description: new.description.clone(),
            stage: new.stage,
            priority: new.priority,
            owner: new.owner,
            dates: new.dates,
            rank: wire::Rank(0),
            created_by,
            created_at: made,
            details: self.details_of(new, made, bin),
        };
        self.tasks.insert(id, Arc::new(task));
        self.settle_end(id, made);
        if new.details.whole.is_some() {
            self.set_whole(id, new.details.whole);
        }
        self.moved.insert(id);
        self.made_tasks.push(id);
        let after = new.after.and_then(|after| self.place_of(after.into()));
        self.order.insert(after.map_or(0, |ix| ix + 1), id);
    }

    fn place_of(&self, id: TaskId) -> Option<usize> {
        self.order.iter().position(|other| *other == id)
    }

    fn place(&mut self, id: TaskId, after: Option<TaskId>) {
        let Some(from) = self.place_of(id) else {
            return;
        };
        if after.is_some_and(|after| after == id || !self.tasks.contains_key(&after)) {
            return;
        }
        self.order.remove(from);
        let after = after.and_then(|after| self.place_of(after));
        self.order.insert(after.map_or(0, |ix| ix + 1), id);
        self.moved.insert(id);
    }

    fn restore_task(&mut self, wanted: wire::TaskId, bin: &Bin) {
        let id: TaskId = wanted.into();
        if self.tasks.contains_key(&id) {
            return;
        }
        let gone = self.gone_tasks.remove(&id);
        let task = gone.or_else(|| Some(Arc::new(bin.task(wanted)?.clone())));
        let is_known = |it: &Arc<wire::Task>| self.projects.contains_key(&it.project.into());
        let Some(task) = task.filter(is_known) else {
            return;
        };
        let is_later = |other: &TaskId| {
            let other = self
                .tasks
                .get(other)
                .filter(|_| !self.moved.contains(other));
            other.is_some_and(|other| other.rank > task.rank)
        };
        let ix = self.order.iter().position(is_later);
        self.order.insert(ix.unwrap_or(self.order.len()), id);
        self.tasks.insert(id, task);
        self.settle_details(id);
    }

    /// The living status of a project, or what stands in for one that is not
    /// known here.
    pub fn status(&self, task: &wire::Task) -> crate::TaskStatus {
        let project = self.projects.get(&task.project.into());
        let mut stages = project.iter().flat_map(|it| &it.stages);
        let stage = stages.find(|stage| stage.id == task.stage);
        convert::status(stage.map_or(wire::StageKind::Unknown, |stage| stage.kind))
    }

    /// What stands at a key, to keep it when it is deleted.
    pub fn record(&self, key: RecordKey) -> Option<wire::Record> {
        match key {
            RecordKey::Message { id } => {
                let line = self.line(id.into())?;
                Some(wire::Record::Message(wire::Message::clone(&line.record)))
            }
            RecordKey::Task { id } => {
                let task = self.tasks.get(&id.into())?;
                Some(wire::Record::Task(wire::Task::clone(task)))
            }
            RecordKey::Comment { id } => {
                let comment = self.comment(id)?;
                Some(wire::Record::Comment(wire::Comment::clone(comment)))
            }
            RecordKey::Template { id } => {
                let template = self.templates.get(&id)?;
                Some(wire::Record::Template(wire::Template::clone(template)))
            }
            RecordKey::Doc { id } => {
                let known = self.docs.get(&id)?;
                Some(wire::Record::Doc(wire::Doc::clone(&known.doc)))
            }
            RecordKey::DocComment { id } => {
                let comment = self.doc_comment(id)?;
                Some(wire::Record::DocComment(comment))
            }
            RecordKey::Goal { id } => {
                let goal = self.goals.get(id)?.goal.clone()?;
                Some(wire::Record::Goal(goal))
            }
            RecordKey::CheckIn { id } => {
                let news = self.goals.check_in(id)?;
                Some(wire::Record::CheckIn(wire::CheckIn::clone(news)))
            }
            RecordKey::Rule { id } => {
                let rule = self.rules.get(&id)?;
                Some(wire::Record::Rule(wire::Rule::clone(rule)))
            }
            RecordKey::Team { id } => {
                let team = self.personal.teams.get(&id)?;
                Some(wire::Record::Team(team.clone()))
            }
            RecordKey::MeetingRoom { id } => {
                let room = self.personal.rooms.get(&id)?;
                Some(wire::Record::MeetingRoom(room.clone()))
            }
            RecordKey::Section { id } => {
                let section = self.section(id)?;
                Some(wire::Record::Section(section.clone()))
            }
            RecordKey::SavedView { id } => {
                let view = self.personal.views.get(&id)?;
                Some(wire::Record::SavedView(view.clone()))
            }
            RecordKey::Scheduled { message } => {
                let waiting = self.personal.scheduled.get(&message)?;
                Some(wire::Record::Scheduled(waiting.clone()))
            }
            RecordKey::Meeting { id } => {
                Some(wire::Record::Meeting(self.meetings.get(&id)?.clone()))
            }
            _ => None,
        }
    }
}

/// What the server knows by the same name, with the present value.
pub(super) fn field_of(task: &wire::Task, like: &TaskField) -> Option<TaskField> {
    Some(match like {
        TaskField::Title { .. } => TaskField::Title {
            value: task.title.clone(),
        },
        TaskField::Description { .. } => TaskField::Description {
            value: task.description.clone(),
        },
        TaskField::Stage { .. } => TaskField::Stage { value: task.stage },
        TaskField::Priority { .. } => TaskField::Priority {
            value: task.priority,
        },
        TaskField::Owner { .. } => TaskField::Owner { value: task.owner },
        TaskField::Dates { .. } => TaskField::Dates { value: task.dates },
        TaskField::Whole { .. } => TaskField::Whole {
            value: task.details.whole,
        },
        TaskField::Value { field, .. } => {
            let mut values = task.details.values.iter();
            TaskField::Value {
                field: *field,
                value: values
                    .find(|it| it.field == *field)
                    .map(|it| it.value.clone()),
            }
        }
        TaskField::Repeat { .. } => TaskField::Repeat {
            value: task.details.repeat,
        },
        TaskField::Unknown => return None,
    })
}

fn change(task: &mut wire::Task, to: &TaskField, made: Timestamp) {
    match to {
        TaskField::Title { value } => task.title.clone_from(value),
        TaskField::Description { value } => task.description.clone_from(value),
        TaskField::Stage { value } => task.stage = *value,
        TaskField::Priority { value } => task.priority = *value,
        TaskField::Owner { value } => {
            let from = std::mem::replace(&mut task.owner, *value);
            if from != *value {
                task.details.handoff = Some(wire::Handoff {
                    from,
                    to: *value,
                    at: made,
                });
            }
        }
        TaskField::Dates { value } => task.dates = *value,
        TaskField::Whole { value } => task.details.whole = *value,
        TaskField::Value { field, value } => {
            let values = &mut task.details.values;
            values.retain(|it| it.field != *field);
            values.extend(value.clone().map(|value| wire::ValueIn {
                field: *field,
                value,
            }));
        }
        TaskField::Repeat { value } => task.details.repeat = *value,
        TaskField::Unknown => {}
    }
}
