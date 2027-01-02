//! Rules that people make without code: when something happens, and it is about
//! what they chose, some things follow.

mod engine;
mod management;
mod steps;
#[cfg(test)]
mod tests;
mod undo;

pub(crate) use management::tidy;
pub use steps::{fill_in, has_rule_word};

use crate::codec::stored;
use std::sync::Arc;

use inupm_protocol::{self as wire, limits};

use crate::{
    ApprovalId, ConversationId, MemberId, MessageId, MessagePath, Moment, Priority, ProjectId,
    RuleId, RunId, StageId, TagId, TaskId, Weekdays, goals::Loaded, setup::Entry,
};

/// A sentence with more of them is hard to read.
pub const MOST_DEEDS: usize = limits::RULE_DEEDS;
pub const MOST_CONDITIONS: usize = limits::RULE_CONDITIONS;

/// Where a rule listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleHome {
    Channel(ConversationId),
    Project(ProjectId),
}

/// What sets a rule off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// A task of the project is new.
    Created,
    /// A task of the project gets a status.
    Status(StageId),
    /// A task of the project was not finished in time.
    Late,
    Tagged(TagId),
    /// A message in the channel has one of these words.
    Words(Vec<Arc<str>>),
    /// Someone came into the channel.
    Joined,
    /// The clock of the workspace, in minutes of the day.
    Time {
        days: Weekdays,
        minute: u32,
    },
}

impl Trigger {
    /// Whether a task sets it off.
    pub fn has_task(&self) -> bool {
        matches!(
            self,
            Self::Created | Self::Status(_) | Self::Late | Self::Tagged(_)
        )
    }

    /// Whether it can happen there.
    fn fits(&self, home: RuleHome) -> bool {
        match self {
            Self::Created | Self::Status(_) | Self::Late | Self::Tagged(_) => {
                matches!(home, RuleHome::Project(_))
            }
            Self::Words(_) | Self::Joined => matches!(home, RuleHome::Channel(_)),
            Self::Time { .. } => true,
        }
    }
}

/// What has to be so as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Owner(MemberId),
    Priority(Priority),
    Tag(TagId),
    /// Whoever wrote the message.
    Author(MemberId),
}

impl Condition {
    /// Whether it could ever hold for what the trigger is about.
    fn fits(self, trigger: &Trigger) -> bool {
        match self {
            Self::Owner(_) | Self::Priority(_) | Self::Tag(_) => trigger.has_task(),
            Self::Author(_) => matches!(trigger, Trigger::Words(_)),
        }
    }
}

/// One thing that a rule does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed {
    Post {
        chat: ConversationId,
        text: String,
    },
    MakeTask {
        project: ProjectId,
        title: String,
        owner: MemberId,
    },
    Assign(MemberId),
    Status(StageId),
    Tag(TagId),
    Ask {
        who: MemberId,
        title: String,
    },
    Tell {
        who: MemberId,
        text: String,
    },
}

impl Deed {
    /// Whether it changes the task that the rule is about.
    pub fn needs_task(&self) -> bool {
        matches!(self, Self::Assign(_) | Self::Status(_) | Self::Tag(_))
    }

    /// The words that someone wrote for it.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Post { text, .. } | Self::Tell { text, .. } => Some(text),
            Self::MakeTask { title, .. } | Self::Ask { title, .. } => Some(title),
            _ => None,
        }
    }
}

/// Everything that people decide about a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulePlan {
    pub name: Arc<str>,
    pub home: RuleHome,
    pub trigger: Trigger,
    pub conditions: Vec<Condition>,
    pub deeds: Vec<Deed>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: RuleId,
    pub plan: RulePlan,
    pub by: MemberId,
    pub at: Moment,
    /// Who saved the plan last. A server lets the rule do what they may. On this
    /// computer alone it says nothing.
    pub runs_as: MemberId,
    pub is_on: bool,
    /// The last time that a server ran it. Without one it never ran.
    pub last_run: Option<RunId>,
    pub(crate) is_gone: bool,
    /// Nothing that happened by the clock before then counts.
    pub(crate) since: Moment,
    pub(crate) loaded: Loaded<wire::Rule>,
}

/// Why a server lets a rule do nothing for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleRest {
    /// The channel or the project is archived, and nobody can save it there.
    Archived,
    /// Whoever it runs as left.
    Left,
    /// They are a guest by now.
    Guest,
    /// They are not in its channel, or do not see its project.
    Outside,
}

/// Which runs of a rule are here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunsHere {
    /// All that are kept. There may be none.
    All,
    /// They come by themselves while [`OnScreen::Rule`](crate::OnScreen::Rule)
    /// is among what is looked at.
    Loading,
    /// There is no connection, and none came before.
    Offline,
}

/// The first thing that a rule lacks. The number is that of a deed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleProblem {
    NoName,
    LongName,
    NoWords,
    /// More words than a rule can listen for.
    ManyWords,
    /// This one is too long.
    LongWord(usize),
    NoDeed,
    /// The deed needs words.
    Blank(usize),
    /// Its words are too many.
    LongText(usize),
    /// No task was made before it that it could change.
    NoTask(usize),
    /// The current member cannot do it where it should happen.
    OutOfReach(usize),
    /// The trigger does not fit the place, or a condition the trigger.
    Mismatch,
    /// There are as many rules as there can be.
    TooMany,
    NotAllowed,
}

/// What stands for something else in the words of a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleWord {
    Task,
    Owner,
    Message,
    Person,
    Place,
}

impl RuleWord {
    /// How it is written, in each language.
    pub const fn names(self) -> [&'static str; 2] {
        match self {
            Self::Task => ["tugas", "task"],
            Self::Owner => ["pemilik", "owner"],
            Self::Message => ["pesan", "message"],
            Self::Person => ["nama", "name"],
            Self::Place => ["tempat", "place"],
        }
    }

    /// Those that a trigger can fill in.
    pub fn of(trigger: &Trigger) -> &'static [Self] {
        match trigger {
            Trigger::Created | Trigger::Status(_) | Trigger::Late | Trigger::Tagged(_) => {
                &[Self::Task, Self::Owner, Self::Place]
            }
            Trigger::Words(_) => &[Self::Message, Self::Person, Self::Place],
            Trigger::Joined => &[Self::Person, Self::Place],
            Trigger::Time { .. } => &[Self::Place],
        }
    }
}

/// What set a rule off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleSubject {
    Task(TaskId),
    Message(MessagePath),
    Person(ConversationId, MemberId),
    Clock(Moment),
}

/// What a deed did, or would do. Without an ID, it did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Posted {
        chat: ConversationId,
        text: Arc<str>,
        message: Option<MessageId>,
    },
    Made {
        project: ProjectId,
        title: Arc<str>,
        owner: MemberId,
        task: Option<TaskId>,
    },
    Assigned {
        task: Option<TaskId>,
        to: MemberId,
    },
    Moved {
        task: Option<TaskId>,
        to: StageId,
    },
    Tagged {
        task: Option<TaskId>,
        tag: TagId,
    },
    Asked {
        who: MemberId,
        title: Arc<str>,
        id: Option<ApprovalId>,
    },
    Told {
        who: MemberId,
        text: Arc<str>,
    },
}

/// Why a deed was left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The channel is gone, archived, or closed for whoever made the rule.
    ClosedChat,
    NoProject,
    /// Someone left, or may not see the task.
    NoPerson,
    NoTask,
    NoStage,
    NoTag,
    /// Nothing had to change.
    AlreadySo,
    /// A server had no room for it, or says what is not known here.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// One for each deed.
    Did(Vec<Result<Effect, Failure>>),
    /// The rule would have set itself off, or too much happened at once.
    Stopped,
}

/// One time that a rule was set off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub id: RunId,
    pub rule: RuleId,
    pub at: Moment,
    pub subject: RuleSubject,
    pub outcome: Outcome,
}

/// What a rule would do now, without doing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rehearsal {
    pub subject: RuleSubject,
    /// Whether the subject really is what the rule waits for. Otherwise it only
    /// stands in, because there is nothing better.
    pub is_real: bool,
    /// Whether each condition holds.
    pub conditions: Vec<bool>,
    pub deeds: Vec<Result<Effect, Failure>>,
}

/// Something that a rule waits to answer.
#[derive(Clone, Debug)]
pub(crate) struct Heard {
    pub rule: RuleId,
    pub subject: RuleSubject,
    /// The rules that led to it.
    pub chain: Vec<RuleId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RuleTrait {
    Plan(RulePlan),
    IsOn(bool),
    IsGone(bool),
}

/// The aspect of [`RuleTrait::Plan`].
const PLAN: u64 = 0;
/// The aspect of [`RuleTrait::IsGone`].
const IS_GONE: u64 = 2;

impl Entry for Rule {
    type Id = RuleId;
    type Trait = RuleTrait;

    fn id(&self) -> RuleId {
        self.id
    }

    fn aspect(of: &RuleTrait) -> u64 {
        match of {
            RuleTrait::Plan(_) => PLAN,
            RuleTrait::IsOn(_) => 1,
            RuleTrait::IsGone(_) => IS_GONE,
        }
    }

    fn swap(&mut self, to: RuleTrait) -> Option<RuleTrait> {
        self.loaded = Loaded::default();
        Some(match to {
            RuleTrait::Plan(to) => RuleTrait::Plan(std::mem::replace(&mut self.plan, to)),
            RuleTrait::IsOn(to) => RuleTrait::IsOn(std::mem::replace(&mut self.is_on, to)),
            RuleTrait::IsGone(to) => RuleTrait::IsGone(std::mem::replace(&mut self.is_gone, to)),
        })
    }
}

impl Rule {
    /// Whether it answers to what happens.
    fn is_awake(&self) -> bool {
        self.is_on && !self.is_gone
    }
}

stored! {
    struct Rule {
        id, plan, by, at, is_on, is_gone, since, last_run, runs_as = MemberId(0),
    } except { loaded = Loaded::default() }
    struct RulePlan { name, home, trigger, conditions, deeds }
    struct Heard { rule, subject, chain }
    struct Run { id, rule, at, subject, outcome }
}

stored! {
    enum RuleHome { Channel(it), Project(it) }
    enum Trigger {
        Created, Status(it), Late, Tagged(it), Words(it), Joined, Time { days, minute },
    } if (|it| !matches!(it, Trigger::Time { minute, .. } if *minute >= 24 * 60))
    enum Condition { Owner(it), Priority(it), Tag(it), Author(it) }
    enum Deed {
        Post { chat, text }, MakeTask { project, title, owner }, Assign(it), Status(it), Tag(it),
        Ask { who, title }, Tell { who, text },
    }
    enum RuleSubject { Task(it), Message(it), Person(one, two), Clock(it) }
    enum Outcome { Did(it), Stopped }
    enum Effect {
        Posted { chat, text, message }, Made { project, title, owner, task }, Assigned { task, to },
        Moved { task, to }, Tagged { task, tag }, Asked { who, title, id }, Told { who, text },
    }
    enum Failure { ClosedChat, NoProject, NoPerson, NoTask, NoStage, NoTag, AlreadySo, Other }
    enum RuleTrait { Plan(it), IsOn(it), IsGone(it) }
}
