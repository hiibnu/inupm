//! Rules that people make without code, and what they did. The rules about them
//! are in `backend/docs/ARCHITECTURE.md`, sections 100 to 105.

use serde::{Deserialize, Serialize};

use crate::{
    ApprovalId, ConversationId, MemberId, MessageId, MinuteOfDay, Priority, ProjectId, RuleId,
    RunId, Scope, StageId, TagId, TaskId, Timestamp,
};

/// Everyone who sees its home sees all of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub id: RuleId,
    #[serde(flatten)]
    pub plan: RulePlan,
    /// Who made it, and when.
    pub by: MemberId,
    pub at: Timestamp,
    /// Who saved its plan last. It can do what they can, and rests while they
    /// could not make it themselves.
    pub runs_as: MemberId,
    pub is_on: bool,
    /// Changes with every run, which tells a reader to load them again, see
    /// [`Load::RuleRuns`](crate::Load::RuleRuns).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<RunId>,
}

/// Everything that people decide about a rule. The application leaves out a rule
/// that holds anything unknown to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulePlan {
    /// Also the name above what the rule says.
    pub name: String,
    pub home: RuleHome,
    pub trigger: RuleTrigger,
    /// All of them must hold. At most
    /// [`limits::RULE_CONDITIONS`](crate::limits::RULE_CONDITIONS).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<RuleCondition>,
    /// From 1 to [`limits::RULE_DEEDS`](crate::limits::RULE_DEEDS), in their order.
    pub deeds: Vec<RuleDeed>,
}

/// Where a rule listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "in", rename_all = "snake_case")]
pub enum RuleHome {
    /// Only ever a channel.
    Channel { conversation: ConversationId },
    /// Never a private one.
    Project { project: ProjectId },
    #[serde(other)]
    Unknown,
}

impl RuleHome {
    pub fn scope(self) -> Scope {
        match self {
            Self::Channel { conversation } => Scope::Conversation { id: conversation },
            Self::Project { project } => Scope::Project { id: project },
            Self::Unknown => Scope::Unknown,
        }
    }
}

/// What sets a rule off. The first four only in a project, `Words` and `Joined`
/// only in a channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "when", rename_all = "snake_case")]
pub enum RuleTrigger {
    /// A task of the project is new.
    Created,
    Stage {
        stage: StageId,
    },
    /// A task was not finished in time.
    Late,
    Tagged {
        tag: TagId,
    },
    /// A message has one of these words.
    Words {
        words: Vec<String>,
    },
    Joined,
    /// By the clock of the workspace.
    Time {
        /// Bit 0 is Monday. From 1 to 127.
        days: u8,
        minute: MinuteOfDay,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "if", rename_all = "snake_case")]
pub enum RuleCondition {
    Owner {
        member: MemberId,
    },
    Priority {
        priority: Priority,
    },
    Tag {
        tag: TagId,
    },
    /// Whoever wrote the message.
    Author {
        member: MemberId,
    },
    #[serde(other)]
    Unknown,
}

/// Texts can hold marks such as `{tugas}`, which the server fills in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum RuleDeed {
    Post {
        conversation: ConversationId,
        text: String,
    },
    MakeTask {
        project: ProjectId,
        title: String,
        owner: MemberId,
    },
    Assign {
        member: MemberId,
    },
    SetStage {
        stage: StageId,
    },
    AddTag {
        tag: TagId,
    },
    Ask {
        member: MemberId,
        title: String,
    },
    Tell {
        member: MemberId,
        text: String,
    },
    #[serde(other)]
    Unknown,
}

/// The rule that did something. The person beside it is the one it ran as, who
/// did not do it themselves. The name is that of now, also of a deleted one, and
/// also for someone who does not see the rule.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ByRule {
    pub id: RuleId,
    pub name: String,
}

/// What set a rule off. Only numbers, also if it is gone or out of sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub enum RunSubject {
    Task {
        task: TaskId,
    },
    Message {
        conversation: ConversationId,
        message: MessageId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<MessageId>,
    },
    Person {
        conversation: ConversationId,
        member: MemberId,
    },
    Clock {
        at: Timestamp,
    },
    #[serde(other)]
    Unknown,
}

/// One time that a rule was set off. No record: no delivery ever brings one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleRun {
    pub id: RunId,
    pub rule: RuleId,
    pub at: Timestamp,
    pub subject: RunSubject,
    pub outcome: RunOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RunOutcome {
    /// One for each deed.
    Did { steps: Vec<RunStep> },
    /// Rules set each other off in a circle, or too much happened at once.
    Stopped,
    #[serde(other)]
    Unknown,
}

/// What a deed did. IDs are only numbers, as in [`RunSubject`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "snake_case")]
pub enum RunStep {
    Posted {
        conversation: ConversationId,
        text: String,
        message: MessageId,
    },
    Made {
        project: ProjectId,
        title: String,
        owner: MemberId,
        task: TaskId,
    },
    Assigned {
        task: TaskId,
        to: MemberId,
    },
    Moved {
        task: TaskId,
        to: StageId,
    },
    Tagged {
        task: TaskId,
        tag: TagId,
    },
    Asked {
        member: MemberId,
        title: String,
        approval: ApprovalId,
    },
    Told {
        member: MemberId,
        text: String,
    },
    /// It was left out, and the next ones went on.
    Failed {
        why: RunFailure,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunFailure {
    /// The channel is gone, archived, or closed for the person it runs as.
    ClosedChat,
    NoProject,
    /// Someone left, or may not see the task.
    NoPerson,
    NoTask,
    NoStage,
    NoTag,
    /// Nothing had to change.
    AlreadySo,
    /// There was no room for another one.
    #[serde(other)]
    Other,
}
