use crate::codec::stored;
use std::sync::Arc;

use crate::{
    Change, Comment, Due, FieldId, FieldValue, InboxItem, MemberId, Moment, ProjectFacts,
    ProjectId, Repeat, StageId, Step, TagId, TaskFile, TaskId, TemplateId, repeat::FollowUp,
};

/// No project gets here, so a number in a file from here on is damage.
pub(crate) const MOST_NUMBER: u32 = u32::MAX / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TaskStatus {
    NotStarted,
    InProgress,
    InReview,
    Blocked,
    Done,
}

impl TaskStatus {
    pub const ALL: [Self; 5] = [
        Self::NotStarted,
        Self::InProgress,
        Self::InReview,
        Self::Blocked,
        Self::Done,
    ];
}

/// Most work is normal, so only the other two are ever pointed out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Priority {
    #[default]
    Normal,
    High,
    Urgent,
}

impl Priority {
    pub const ALL: [Self; 3] = [Self::Urgent, Self::High, Self::Normal];
}

#[derive(Clone, Debug)]
pub struct Project {
    pub id: ProjectId,
    pub name: Arc<str>,
    /// Starts the key of every task, as in "PG-214".
    pub prefix: Arc<str>,
    /// The only person who sees it.
    pub(crate) keeper: Option<MemberId>,
    /// Nobody works in it any more, until it is restored.
    pub is_archived: bool,
    /// Only its members see it, with owners and admins.
    pub is_restricted: bool,
    /// Who works on it, also those who left the workspace.
    pub members: Vec<MemberId>,
    pub facts: ProjectFacts,
}

impl Project {
    /// One that everyone but guests sees.
    pub(crate) fn new(
        id: ProjectId,
        name: impl Into<Arc<str>>,
        prefix: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            prefix: prefix.into(),
            keeper: None,
            is_archived: false,
            is_restricted: false,
            members: Vec::new(),
            facts: ProjectFacts::default(),
        }
    }
}

/// What a server says about a task by itself, so that nobody has to load the
/// comments or the history for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// How many comments there are, also those that are not here.
    pub(crate) comments: usize,
    /// Nothing before the first page came.
    pub(crate) window: Option<crate::Window>,
    /// Earlier comments that somebody answered to.
    pub(crate) answered: Vec<Comment>,
    pub(crate) finished_at: Option<Moment>,
    pub(crate) handoff: Option<Handoff>,
    /// The current member, if nobody else had to do with it. Also counts what
    /// is not here, or what they may not see.
    pub(crate) is_only_mine: bool,
}

/// One transfer of a task from one person to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handoff {
    pub from: MemberId,
    pub to: MemberId,
    pub at: Moment,
}

#[derive(Clone, Debug)]
pub struct Task {
    pub id: TaskId,
    /// Unique within the project.
    pub number: u32,
    pub key: Arc<str>,
    /// What it was called in other projects. These keys still find it.
    pub(crate) former: Vec<FormerKey>,
    pub title: Arc<str>,
    /// With the same marks as a message. Often empty.
    pub description: Arc<str>,
    pub project: ProjectId,
    /// The kind of its status. [`Task::stage`] is the one of its project.
    pub status: TaskStatus,
    pub(crate) stage: StageId,
    pub priority: Priority,
    /// The one person who answers for it.
    pub owner: MemberId,
    /// Ask [`Task::helpers`], because one of them may be the owner by now.
    pub(crate) helpers: Vec<MemberId>,
    /// The beginning of a day. Never after the due date.
    pub start: Option<Moment>,
    pub due: Option<Due>,
    /// Ask [`Workspace::tags_on`](crate::Workspace::tags_on), because some may
    /// be deleted or merged.
    pub(crate) tags: Vec<TagId>,
    /// The oldest first.
    pub history: Vec<Change>,
    pub steps: Vec<Step>,
    pub comments: Vec<Comment>,
    /// Those on the task itself, in the order they came.
    pub files: Vec<TaskFile>,
    /// Ask [`Workspace::parent_of`](crate::Workspace::parent_of), because it may
    /// be deleted.
    pub(crate) parent: Option<TaskId>,
    /// Also holds parts that are deleted or belong elsewhere by now.
    pub(crate) subtasks: Vec<TaskId>,
    /// Ask [`Workspace::field_value`](crate::Workspace::field_value), because
    /// some fields may be deleted or belong to another project.
    pub(crate) fields: Vec<(FieldId, FieldValue)>,
    pub(crate) repeat: Option<Repeat>,
    pub(crate) follow_up: Option<FollowUp>,
    /// Only on a server.
    pub(crate) told: Option<Box<Told>>,
}

/// A key that a task left behind when it moved.
#[derive(Clone, Debug)]
pub(crate) struct FormerKey {
    pub project: ProjectId,
    pub number: u32,
    pub key: Arc<str>,
    /// Its status there.
    pub stage: Option<StageId>,
    /// The status it got instead when it left.
    pub landed: Option<StageId>,
}

impl Task {
    /// Every earlier key and, at the end, the one it has now.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &Arc<str>> {
        let former = self.former.iter().map(|former| &former.key);
        former.chain([&self.key])
    }

    /// The key and every earlier one, each also without its dash, for a search.
    pub fn searchable_keys(&self) -> String {
        self.keys()
            .flat_map(|key| [key.to_string(), key.replace('-', "")])
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn steps_done(&self) -> usize {
        self.steps.iter().filter(|step| step.is_done).count()
    }
}

/// What someone decides about a task before it exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskDraft {
    pub title: String,
    pub description: String,
    pub project: ProjectId,
    pub status: TaskStatus,
    pub priority: Priority,
    pub owner: MemberId,
    pub start: Option<Moment>,
    pub due: Option<Due>,
    pub tags: Vec<TagId>,
    /// One status of the project, if its kind does not say enough.
    pub stage: Option<StageId>,
    pub fields: Vec<(FieldId, FieldValue)>,
    pub repeat: Option<Repeat>,
    /// Where the steps, the helpers, and the parts come from.
    pub template: Option<TemplateId>,
}

impl TaskDraft {
    /// Nothing decided but where the task belongs and who has it.
    pub fn blank(project: ProjectId, owner: MemberId) -> Self {
        Self {
            title: String::new(),
            description: String::new(),
            project,
            status: TaskStatus::NotStarted,
            priority: Priority::Normal,
            owner,
            start: None,
            due: None,
            tags: Vec::new(),
            stage: None,
            fields: Vec::new(),
            repeat: None,
            template: None,
        }
    }
}

/// Everything needed to put a task back.
#[derive(Clone, Debug)]
pub struct DeletedTask {
    pub(crate) task: Task,
    pub(crate) inbox: Vec<InboxItem>,
}

impl DeletedTask {
    pub fn id(&self) -> TaskId {
        self.task.id
    }

    pub fn key(&self) -> &Arc<str> {
        &self.task.key
    }
}

/// Where a moved task goes, relative to the others in manual order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Before(TaskId),
    After(TaskId),
    Last,
}

stored! {
    struct Project {
        id, name, prefix, keeper, is_archived, facts = ProjectFacts::default(),
        is_restricted = false, members = Vec::new(),
    }
    struct Task {
        id, number, key, former, title, description, project, status, stage, priority, owner,
        helpers, start, due, tags, history, steps, comments, files, parent, subtasks, fields,
        repeat, follow_up,
    } except { told = None } if (|it| it.number < MOST_NUMBER)
    struct FormerKey {
        project, number, key, stage, landed,
    } if (|it| it.number < MOST_NUMBER)
}

stored! {
    enum TaskStatus { NotStarted, InProgress, InReview, Blocked, Done }
    enum Priority { Normal, High, Urgent }
}
