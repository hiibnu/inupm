//! Finds what this person changed on the screen, and says it in commands. Only
//! what is named here is ever sent. What people say is in `diff_talk.rs`.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{Capability, Command, ProjectField, RecordKey, TaskField, Timestamp, limits};

use super::{
    bin::Bin,
    convert, convert_tasks,
    facts::Fact,
    order,
    own::{self, Own, OwnFact, OwnSetting},
    queue::MOST_BYTES,
    uploads::Upload,
    view::View,
};
use crate::{Access, StageId, Task, TaskId, Workspace};

/// Collects commands, and does each one in the view at once.
pub(super) struct Diff<'a> {
    pub view: &'a mut View,
    pub bin: &'a mut Bin,
    pub own: &'a mut Vec<Own>,
    pub settings: &'a mut Vec<OwnSetting>,
    pub facts: &'a mut Vec<OwnFact>,
    /// What the server can do.
    pub offers: &'a [Capability],
    pub made: Timestamp,
    pub commands: Vec<Command>,
    /// The files that they name and that only this computer has.
    pub files: HashMap<wire::FileId, Upload>,
    /// Several new tasks were more than one batch can hold.
    pub is_too_much: bool,
    /// Tasks whose status the server decides, because they moved or returned.
    pub settled: HashSet<TaskId>,
    /// Statuses that returned. The server knows which tasks go along.
    pub stages_back: HashSet<StageId>,
    /// They go last.
    pub gone_steps: Vec<wire::StepId>,
}

impl Diff<'_> {
    /// Afterwards the view holds everything on the screen that can be sent.
    pub fn find(&mut self, screen: &Workspace) {
        self.projects(screen);
        self.tags(screen);
        let restored = self.new_tasks(screen);
        // What was decided about them meanwhile, the server knows best.
        self.settled.extend(&restored);
        let mut unlike = self.unlike(screen);
        if self.moved_tasks(screen, &unlike) {
            // Parts may have gone along that did not on the screen.
            unlike = self.unlike(screen);
        }
        self.changed_tasks(screen, &unlike);
        self.task_parts(screen, &unlike, &restored);
        self.task_files(screen, &unlike);
        self.comments(screen);
        self.relations(screen);
        self.placed_tasks(screen, &restored);
        self.templates(screen);
        self.talk(screen);
        self.rooms(screen);
        self.meetings(screen);
        self.approvals(screen);
        self.goals(screen);
        self.rules(screen);
        self.own_things(screen);
        for step in std::mem::take(&mut self.gone_steps) {
            self.push(Command::DeleteStep { step });
        }
        self.deleted_tasks(screen, &unlike);
        self.deleted_templates(screen);
        self.deleted_parts(screen);
    }

    pub(super) fn push(&mut self, command: Command) {
        if needs(&command).any(|it| !self.offers.contains(&it)) {
            return;
        }
        let deleted = match &command {
            Command::DeleteTask { task } => Some(RecordKey::Task { id: *task }),
            Command::DeleteMessage { message } => Some(RecordKey::Message { id: *message }),
            Command::DeleteComment { comment } => Some(RecordKey::Comment { id: *comment }),
            Command::DeleteTemplate { template } => Some(RecordKey::Template { id: *template }),
            Command::DeleteDoc { doc, .. } => Some(RecordKey::Doc { id: *doc }),
            Command::DeleteDocComment { comment } => Some(RecordKey::DocComment { id: *comment }),
            Command::DeleteGoal { goal } => Some(RecordKey::Goal { id: *goal }),
            Command::DeleteCheckIn { check_in } => Some(RecordKey::CheckIn { id: *check_in }),
            Command::DeleteRule { rule } => Some(RecordKey::Rule { id: *rule }),
            Command::DeleteTeam { team } => Some(RecordKey::Team { id: *team }),
            Command::DeleteRoom { room } => Some(RecordKey::MeetingRoom { id: *room }),
            Command::DeleteSection { section } => Some(RecordKey::Section { id: *section }),
            Command::DeleteView { view } => Some(RecordKey::SavedView { id: *view }),
            Command::DeleteScheduled { message } => {
                Some(RecordKey::Scheduled { message: *message })
            }
            Command::CancelMeeting { meeting } => Some(RecordKey::Meeting { id: *meeting }),
            _ => None,
        };
        if let Some(record) = deleted.and_then(|key| self.view.record(key)) {
            self.bin.put(record);
        }
        if let Some(part) = self.view.part_that_goes(&command) {
            self.bin.put_part(part);
        }
        self.view.apply(&command, self.made, self.bin);
        self.commands.push(command);
    }

    /// Sets one thing, by the same rule as [`Self::change`].
    pub(super) fn set_fact(&mut self, to: Fact) {
        let Some(before) = to.now(self.view) else {
            return;
        };
        let change = OwnFact {
            before: before.clone(),
            after: to,
            instead: None,
        };
        let Some((to, goes_back)) = own::note(self.facts, change) else {
            return;
        };
        // Two people can make a task of the same message, and one of them was
        // first.
        let is_checked = goes_back || matches!(to, Fact::Link { .. });
        self.push(to.into_command(is_checked.then_some(before)));
    }

    // Tasks

    /// Also what returned. Tells which ones did.
    fn new_tasks(&mut self, screen: &Workspace) -> HashSet<TaskId> {
        if screen.task_order == self.view.order {
            return HashSet::new();
        }
        let mut after = None;
        let mut new = Vec::new();
        let mut returned = Vec::new();
        for id in &screen.task_order {
            if self.view.tasks.contains_key(id) {
                after = id.on_wire();
                continue;
            }
            let (Some(task), Some(wire_id)) = (screen.tasks.get(id), id.on_wire()) else {
                continue;
            };
            if self.view.lost_task(*id) || self.bin.holds(RecordKey::Task { id: wire_id }) {
                self.keep_returned(task, wire_id);
                returned.push(wire_id);
            } else if let Some(mut made) = self.new_task(task, after) {
                if self.offers.contains(&Capability::TaskDetails) {
                    let earlier: Vec<_> = new.iter().map(|it: &wire::NewTask| it.id).collect();
                    made.details = self.new_details(screen, task, &earlier);
                }
                new.push(made);
                after = Some(wire_id);
            }
        }
        self.make(new);
        for task in &returned {
            self.push(Command::RestoreTask { task: *task });
        }
        returned.into_iter().map(Into::into).collect()
    }

    /// The words of a task go from the bin when somebody else takes it out of
    /// sight. An old notice can still know enough to show it until the server
    /// says whether it returns.
    fn keep_returned(&mut self, task: &Task, id: wire::TaskId) {
        if self.view.lost_task(task.id) || self.bin.task(id).is_some() {
            return;
        }
        let Some((new, me)) = self.new_task(task, None).zip(self.view.me.on_wire()) else {
            return;
        };
        self.bin.put(wire::Record::Task(wire::Task {
            id,
            project: new.project,
            number: task.number,
            title: new.title,
            description: new.description,
            stage: new.stage,
            priority: new.priority,
            owner: new.owner,
            dates: new.dates,
            rank: wire::Rank(0),
            created_by: me,
            created_at: self.made,
            details: wire::TaskDetails::default(),
        }));
    }

    /// Several at once were one decision, such as a copy with its parts, so
    /// they are made together or not at all.
    fn make(&mut self, new: Vec<wire::NewTask>) {
        if new.len() < 2 || !self.offers.contains(&Capability::TaskDetails) {
            for task in new {
                self.push(Command::CreateTask(task));
            }
            return;
        }
        let count = new.len();
        let command = Command::CreateTasks { tasks: new };
        // Nothing here can fail to become JSON, but then it would not go.
        let size = serde_json::to_vec(&command).map_or(usize::MAX, |it| it.len());
        if count > limits::TASKS_AT_ONCE || size > MOST_BYTES {
            self.is_too_much = true;
        } else {
            self.push(command);
        }
    }

    fn new_task(&self, task: &Task, after: Option<wire::TaskId>) -> Option<wire::NewTask> {
        let project = self.view.projects.get(&task.project)?;
        if project.is_archived || task.title.is_empty() {
            return None;
        }
        Some(wire::NewTask {
            id: task.id.on_wire()?,
            project: project.id,
            title: task.title.to_string(),
            description: task.description.to_string(),
            stage: task.stage.on_wire()?,
            priority: convert::wire_priority(task.priority),
            owner: task.owner.on_wire()?,
            dates: convert::wire_dates(task.dates())?,
            after,
            details: wire::NewDetails::default(),
        })
    }

    /// What the server has and what the screen shows of a task.
    pub(super) fn to_compare<'b>(
        &self,
        screen: &'b Workspace,
        id: TaskId,
    ) -> Option<(&Arc<wire::Task>, &'b Task)> {
        Some((self.view.tasks.get(&id)?, screen.tasks.get(&id)?))
    }

    /// The tasks that may differ or are gone, in their order. Most of the time
    /// that is one.
    fn unlike(&self, screen: &Workspace) -> Vec<TaskId> {
        let ids = self.view.order.iter().copied();
        let is_known = |id: &TaskId| {
            let known = self.view.tasks.get(id);
            known.is_some_and(|it| screen.tasks.is_known(*id, it))
        };
        ids.filter(|id| !is_known(id)).collect()
    }

    fn changed_tasks(&mut self, screen: &Workspace, unlike: &[TaskId]) {
        let mut found = Vec::new();
        for id in unlike {
            let Some((known, task)) = self.to_compare(screen, *id) else {
                continue;
            };
            if *task.title != *known.title && !task.title.is_empty() {
                let value = task.title.to_string();
                found.push((known.id, TaskField::Title { value }));
            }
            if *task.description != *known.description {
                let value = task.description.to_string();
                found.push((known.id, TaskField::Description { value }));
            }
            if task.stage.0 != known.stage.get()
                && !self.is_carried_over(screen, task, known)
                && let Some(value) = task.stage.on_wire()
            {
                found.push((known.id, TaskField::Stage { value }));
            }
            if task.priority != convert::priority(known.priority) {
                let value = convert::wire_priority(task.priority);
                found.push((known.id, TaskField::Priority { value }));
            }
            if task.owner.0 != known.owner.get()
                && let Some(value) = task.owner.on_wire()
            {
                found.push((known.id, TaskField::Owner { value }));
            }
            // Compared as the screen shows them, which may be less exact.
            if task.dates() != convert::dates(known.dates)
                && let Some(value) = convert::wire_dates(task.dates())
            {
                found.push((known.id, TaskField::Dates { value }));
            }
            // One that this version cannot read stays as it is.
            let repeat = known.details.repeat.and_then(convert_tasks::repeat);
            if task.repeat() != repeat {
                let value = task.repeat().map(convert_tasks::wire_repeat);
                found.push((known.id, TaskField::Repeat { value }));
            }
        }
        for (task, to) in found {
            self.change(task, to);
        }
    }

    /// Whether a task has another status only because its own was deleted or
    /// returned, or because it moved. The server does that by itself.
    fn is_carried_over(&self, screen: &Workspace, task: &Task, known: &wire::Task) -> bool {
        let before = known.stage.into();
        let is_deleted = screen.stage(before).is_some() && !screen.is_stage_live(before);
        self.settled.contains(&task.id)
            || self.stages_back.contains(&task.stage)
            || is_deleted && screen.living_stage(before) == task.stage
    }

    pub(super) fn change(&mut self, task: wire::TaskId, to: TaskField) {
        let Some(before) = self.view.field(task.into(), &to) else {
            return;
        };
        let change = Own {
            task,
            before: before.clone(),
            after: to,
            instead: None,
        };
        let Some((to, goes_back)) = own::note(self.own, change) else {
            return;
        };
        self.push(Command::ChangeTask {
            task,
            to,
            only_if: goes_back.then_some(before),
        });
    }

    /// What returned goes to where the server kept its place.
    fn placed_tasks(&mut self, screen: &Workspace, returned: &HashSet<TaskId>) {
        if screen.task_order == self.view.order {
            return;
        }
        let is_there = |id: &&TaskId| screen.tasks.contains_key(id) && !returned.contains(id);
        let is_in_both = |id: &&TaskId| self.view.tasks.contains_key(id) && is_there(id);
        let now: Vec<_> = self.view.order.iter().filter(is_there).copied().collect();
        let wanted = screen.task_order.iter().filter(is_in_both);
        let wanted: Vec<_> = wanted.copied().collect();
        let has_fixed = screen.access() == Access::Guest
            || screen.projects.iter().any(|project| project.is_archived);
        let is_fixed =
            |id| has_fixed && screen.tasks.contains_key(&id) && !screen.can_change_task(id);
        for ix in order::moves(&now, &wanted, is_fixed) {
            let after = ix.checked_sub(1).and_then(|ix| wanted[ix].on_wire());
            if let Some(task) = wanted[ix].on_wire() {
                self.push(Command::PlaceTask { task, after });
            }
        }
    }

    fn deleted_tasks(&mut self, screen: &Workspace, unlike: &[TaskId]) {
        let tasks = unlike.iter().filter(|id| self.view.tasks.contains_key(id));
        let gone = tasks.filter(|id| !screen.tasks.contains_key(id));
        let gone: Vec<_> = gone.filter_map(|id| id.on_wire()).collect();
        for task in gone {
            self.push(Command::DeleteTask { task });
        }
    }
}

/// What a server has to be able to do for a command. What it cannot do is put
/// back on the screen like any other mistake.
fn needs(command: &Command) -> impl Iterator<Item = Capability> + use<> {
    let has_files = match command {
        Command::SendMessage(message) => !message.files.is_empty(),
        Command::Schedule(new) => !new.message.files.is_empty(),
        Command::AddComment(comment) => !comment.files.is_empty(),
        Command::AskApproval(new) => !new.files.is_empty(),
        Command::RemoveFile { .. }
        | Command::RestoreFile { .. }
        | Command::AddTaskFiles { .. }
        | Command::RemoveTaskFile { .. }
        | Command::RestoreTaskFile { .. } => true,
        _ => false,
    };
    let (first, second) = match command {
        Command::SendMessage(message) => (
            message.thread.map(|_| Capability::Threads),
            message
                .forwards
                .map(|_| Capability::Forwarding)
                .or(message.shares.map(|_| Capability::TaskLinks))
                .or(message.shares_doc.map(|_| Capability::Documents)),
        ),
        Command::CreateChannel(_) | Command::ChangeChannel { .. } | Command::SetManager { .. } => {
            (Some(Capability::Channels), None)
        }
        Command::StartChat { .. } => (Some(Capability::DirectMessages), None),
        Command::React { .. } => (Some(Capability::Reactions), None),
        Command::PinMessage { .. }
        | Command::UnpinMessage { .. }
        | Command::SaveMessage { .. }
        | Command::UnsaveMessage { .. } => (Some(Capability::Pins), None),
        Command::MarkThreadRead { .. } | Command::FollowThread { .. } => {
            (Some(Capability::Threads), None)
        }
        Command::TakeOver(_) => (Some(Capability::OwnSidebar), Some(Capability::SavedViews)),
        Command::AskApproval(_) if has_files => {
            (Some(Capability::Approvals), Some(Capability::ApprovalFiles))
        }
        _ => (own_needs(command).or_else(|| work_needs(command)), None),
    };
    let third = has_files.then_some(Capability::Files);
    first.into_iter().chain(second).chain(third)
}

/// For teams, messages that wait, meetings and their rooms, requests for approval, documents,
/// goals, rules, and what a member sets up for themselves.
pub(super) fn own_needs(command: &Command) -> Option<Capability> {
    Some(match command {
        Command::Schedule(_)
        | Command::EditScheduled { .. }
        | Command::MoveScheduled { .. }
        | Command::SendScheduled { .. }
        | Command::DeleteScheduled { .. }
        | Command::RestoreScheduled { .. } => Capability::ScheduledMessages,
        Command::CreateTeam(_)
        | Command::RenameTeam { .. }
        | Command::SetTeamMember { .. }
        | Command::DeleteTeam { .. }
        | Command::RestoreTeam { .. } => Capability::Teams,
        Command::CreateRoom { .. }
        | Command::RenameRoom { .. }
        | Command::DeleteRoom { .. }
        | Command::RestoreRoom { .. } => Capability::MeetingRooms,
        Command::SetStar { .. }
        | Command::PutInSection { .. }
        | Command::CreateSection { .. }
        | Command::RenameSection { .. }
        | Command::PlaceSection { .. }
        | Command::DeleteSection { .. }
        | Command::RestoreSection { .. }
        | Command::OrderRows { .. }
        | Command::SortShelf { .. }
        | Command::TakeOver(_) => Capability::OwnSidebar,
        Command::SaveView(_)
        | Command::RenameView { .. }
        | Command::ChangeView { .. }
        | Command::DeleteView { .. }
        | Command::RestoreView { .. } => Capability::SavedViews,
        Command::SetAttention { .. }
        | Command::AddKeyword { .. }
        | Command::RemoveKeyword { .. }
        | Command::SetQuiet { .. }
        | Command::SetQuietHours { .. } => Capability::Quiet,
        Command::SetDraft { .. } | Command::DropWords { .. } => Capability::SharedDrafts,
        Command::ReadInbox { .. }
        | Command::MarkInbox { .. }
        | Command::ClearInbox { .. }
        | Command::PutOff { .. } => Capability::Inbox,
        Command::PlanMeeting(_)
        | Command::ChangeMeeting { .. }
        | Command::CancelMeeting { .. }
        | Command::RestoreMeeting { .. } => Capability::Meetings,
        Command::AskApproval(_)
        | Command::AnswerApproval { .. }
        | Command::TakeBackAnswer { .. }
        | Command::WithdrawApproval { .. }
        | Command::DeleteApproval { .. } => Capability::Approvals,
        Command::CreateDoc { .. }
        | Command::WriteDoc { .. }
        | Command::DeleteDoc { .. }
        | Command::RestoreDoc { .. }
        | Command::CommentDoc { .. }
        | Command::AnswerDocComment { .. }
        | Command::ResolveDocComment { .. }
        | Command::DeleteDocComment { .. }
        | Command::RestoreDocComment { .. } => Capability::Documents,
        Command::CreateGoal { .. }
        | Command::ChangeGoal { .. }
        | Command::LinkGoalTask { .. }
        | Command::DeleteGoal { .. }
        | Command::RestoreGoal { .. }
        | Command::CheckInGoal { .. }
        | Command::DeleteCheckIn { .. }
        | Command::RestoreCheckIn { .. } => Capability::Goals,
        Command::CreateRule { .. }
        | Command::ChangeRule { .. }
        | Command::SwitchRule { .. }
        | Command::DeleteRule { .. }
        | Command::RestoreRule { .. } => Capability::Automation,
        _ => return None,
    })
}

/// For everything about projects, tags, and the parts of tasks.
pub(super) fn work_needs(command: &Command) -> Option<Capability> {
    match command {
        Command::ChangeProject {
            to:
                ProjectField::Client { .. }
                | ProjectField::Deadline { .. }
                | ProjectField::Health { .. },
            ..
        } => Some(Capability::ProjectFacts),
        Command::ChangeProject {
            to: ProjectField::Category { .. },
            ..
        } => Some(Capability::ProjectCategories),
        Command::ChangeProject {
            to: ProjectField::Restricted { .. },
            ..
        }
        | Command::SetProjectMember { .. } => Some(Capability::ProjectMembers),
        Command::CreateProject(_)
        | Command::ChangeProject { .. }
        | Command::AddStage(_)
        | Command::ChangeStage { .. }
        | Command::PlaceStage { .. }
        | Command::DeleteStage { .. }
        | Command::RestoreStage { .. }
        | Command::AddField(_)
        | Command::ChangeField { .. }
        | Command::PlaceField { .. }
        | Command::DeleteField { .. }
        | Command::RestoreField { .. }
        | Command::AddOption { .. }
        | Command::ChangeOption { .. }
        | Command::DeleteOption { .. }
        | Command::RestoreOption { .. } => Some(Capability::Projects),
        Command::CreateTag { .. }
        | Command::ChangeTag { .. }
        | Command::MergeTag { .. }
        | Command::DeleteTag { .. }
        | Command::RestoreTag { .. }
        | Command::TagTask { .. }
        | Command::SetHelper { .. }
        | Command::CreateTasks { .. }
        | Command::MoveTask { .. }
        | Command::Relate { .. }
        | Command::AddStep { .. }
        | Command::ChangeStep { .. }
        | Command::PlaceStep { .. }
        | Command::DeleteStep { .. }
        | Command::RestoreStep { .. }
        | Command::ChangeTask {
            to: TaskField::Whole { .. } | TaskField::Value { .. },
            ..
        } => Some(Capability::TaskDetails),
        Command::CreateTask(new) if !new.details.is_empty() => Some(Capability::TaskDetails),
        Command::ChangeTask {
            to: TaskField::Repeat { .. },
            ..
        } => Some(Capability::Repeating),
        Command::AddComment(_)
        | Command::EditComment { .. }
        | Command::DeleteComment { .. }
        | Command::RestoreComment { .. }
        | Command::ReactToComment { .. } => Some(Capability::Comments),
        Command::AddTaskFiles { .. }
        | Command::RemoveTaskFile { .. }
        | Command::RestoreTaskFile { .. } => Some(Capability::TaskFiles),
        Command::LinkMessage { .. } => Some(Capability::TaskLinks),
        Command::SaveTemplate(_)
        | Command::RenameTemplate { .. }
        | Command::DeleteTemplate { .. }
        | Command::RestoreTemplate { .. } => Some(Capability::Templates),
        _ => None,
    }
}
