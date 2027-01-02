//! What a reader holds of a workspace. Every record is complete, and it is how
//! one reader may see it: the server leaves out what that person has no right
//! to. Records never hold the state of another person.

use serde::{Deserialize, Serialize};

use crate::{
    Approval, ApprovalId, Call, ChatChoice, CheckIn, CheckInId, Comment, CommentId, ConversationId,
    CustomEmoji, Doc, DocComment, DocCommentId, DocId, Draft, DraftPlace, EmojiId, Goal, GoalId,
    Holiday, InboxCounts, InboxItem, InboxItemId, Meeting, MeetingRoom, Member, MemberId, Message,
    MessageId, Pin, Position, Project, ProjectId, ReadMark, RoomId, Rule, RuleId, Saved, SavedView,
    Scheduled, Section, SectionId, Settings, Tag, TagId, Task, TaskId, Team, TeamId, Template,
    TemplateId, ThreadMark, ViewId, WorkspaceId,
};

/// A part of the workspace that someone sees as a whole or not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Scope {
    /// The workspace itself, its members, its emoji, its teams, its rooms for
    /// meetings, and the tags that are not private. Everyone in it sees this.
    Workspace,
    /// A conversation, its messages, pins, documents, and rules, and what the reader
    /// keeps about it: how far they read, threads, saved messages, what they chose.
    Conversation { id: ConversationId },
    /// A project with everything that is set up in it, its templates, its
    /// documents, its rules, and its tasks. For a private one also the tags that only its keeper has.
    Project { id: ProjectId },
    /// The goals with what is said about them. Everyone but guests sees this.
    Goals,
    /// What belongs to the reader alone and to no place, or outlives their sight
    /// of it: settings, sections, views, drafts, messages that wait, requests for
    /// approval, and the counts of the inbox. Everyone in the workspace sees their own.
    Own,
    #[serde(other)]
    Unknown,
}

/// Everything in one scope, in no particular order. It replaces whatever the
/// reader held of that scope. Only the messages can be a part, see `from`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeContent {
    #[serde(flatten)]
    pub scope: Scope,
    /// For a conversation: every message in its timeline from this position on
    /// is here, see [`Stretch`](crate::Stretch). Other messages in here are
    /// only pieces. Missing means that nothing was left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Position>,
    pub records: Vec<Record>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum Record {
    Workspace(Workspace),
    Member(Member),
    Conversation(Conversation),
    Message(Message),
    Project(Project),
    Task(Task),
    /// Personal: only its owner ever gets it.
    ReadMark(ReadMark),
    /// Personal.
    ThreadMark(ThreadMark),
    Pin(Pin),
    /// Personal.
    Saved(Saved),
    Emoji(CustomEmoji),
    Tag(Tag),
    /// Never part of a snapshot or of a gained scope: the reader asks for the
    /// comments of a task, and hears of every later one.
    Comment(Comment),
    Template(Template),
    Team(Team),
    /// Only while it lives. After that its line says how it was.
    Call(Call),
    /// Only while it is not cancelled. One that was over for longer than
    /// [`limits::MEETING_DAYS`](crate::limits::MEETING_DAYS) is not loaded any more.
    Meeting(Meeting),
    MeetingRoom(MeetingRoom),
    Doc(Doc),
    DocComment(DocComment),
    Goal(Goal),
    CheckIn(CheckIn),
    Rule(Rule),
    /// Personal, like all that follow.
    ChatChoice(ChatChoice),
    Settings(Settings),
    Section(Section),
    SavedView(SavedView),
    Draft(Draft),
    Scheduled(Scheduled),
    /// Every one that waits, and those asked for in the last
    /// [`limits::APPROVAL_DAYS`](crate::limits::APPROVAL_DAYS).
    Approval(Approval),
    InboxCounts(InboxCounts),
    /// Never part of a snapshot or of a gained scope, like a comment.
    InboxItem(InboxItem),
    #[serde(other)]
    Unknown,
}

/// Which record something is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum RecordKey {
    Workspace,
    Member {
        id: MemberId,
    },
    Conversation {
        id: ConversationId,
    },
    Message {
        id: MessageId,
    },
    Project {
        id: ProjectId,
    },
    Task {
        id: TaskId,
    },
    ReadMark {
        conversation: ConversationId,
    },
    ThreadMark {
        thread: MessageId,
    },
    Pin {
        message: MessageId,
    },
    Saved {
        message: MessageId,
    },
    Emoji {
        id: EmojiId,
    },
    Tag {
        id: TagId,
    },
    Comment {
        id: CommentId,
    },
    Template {
        id: TemplateId,
    },
    Team {
        id: TeamId,
    },
    Call {
        id: MessageId,
    },
    Meeting {
        id: MessageId,
    },
    MeetingRoom {
        id: RoomId,
    },
    Doc {
        id: DocId,
    },
    DocComment {
        id: DocCommentId,
    },
    Goal {
        id: GoalId,
    },
    CheckIn {
        id: CheckInId,
    },
    Rule {
        id: RuleId,
    },
    ChatChoice {
        conversation: ConversationId,
    },
    Settings,
    Section {
        id: SectionId,
    },
    SavedView {
        id: ViewId,
    },
    Draft {
        #[serde(flatten)]
        place: DraftPlace,
    },
    Scheduled {
        message: MessageId,
    },
    Approval {
        id: ApprovalId,
    },
    InboxCounts,
    InboxItem {
        id: InboxItemId,
    },
    #[serde(other)]
    Unknown,
}

impl Record {
    pub fn key(&self) -> RecordKey {
        match self {
            Self::Workspace(_) => RecordKey::Workspace,
            Self::Member(it) => RecordKey::Member { id: it.id },
            Self::Conversation(it) => RecordKey::Conversation { id: it.id },
            Self::Message(it) => RecordKey::Message { id: it.id },
            Self::Project(it) => RecordKey::Project { id: it.id },
            Self::Task(it) => RecordKey::Task { id: it.id },
            Self::ReadMark(it) => RecordKey::ReadMark {
                conversation: it.conversation,
            },
            Self::ThreadMark(it) => RecordKey::ThreadMark { thread: it.thread },
            Self::Pin(it) => RecordKey::Pin {
                message: it.message,
            },
            Self::Saved(it) => RecordKey::Saved {
                message: it.message,
            },
            Self::Emoji(it) => RecordKey::Emoji { id: it.id },
            Self::Tag(it) => RecordKey::Tag { id: it.id },
            Self::Comment(it) => RecordKey::Comment { id: it.id },
            Self::Template(it) => RecordKey::Template { id: it.id },
            Self::Team(it) => RecordKey::Team { id: it.id },
            Self::Call(it) => RecordKey::Call { id: it.id },
            Self::Meeting(it) => RecordKey::Meeting { id: it.id },
            Self::MeetingRoom(it) => RecordKey::MeetingRoom { id: it.id },
            Self::Doc(it) => RecordKey::Doc { id: it.id },
            Self::DocComment(it) => RecordKey::DocComment { id: it.id },
            Self::Goal(it) => RecordKey::Goal { id: it.id },
            Self::CheckIn(it) => RecordKey::CheckIn { id: it.id },
            Self::Rule(it) => RecordKey::Rule { id: it.id },
            Self::ChatChoice(it) => RecordKey::ChatChoice {
                conversation: it.conversation,
            },
            Self::Settings(_) => RecordKey::Settings,
            Self::Section(it) => RecordKey::Section { id: it.id },
            Self::SavedView(it) => RecordKey::SavedView { id: it.id },
            Self::Draft(it) => RecordKey::Draft { place: it.place },
            Self::Scheduled(it) => RecordKey::Scheduled {
                message: it.message,
            },
            Self::Approval(it) => RecordKey::Approval { id: it.id },
            Self::InboxCounts(_) => RecordKey::InboxCounts,
            Self::InboxItem(it) => RecordKey::InboxItem { id: it.id },
            Self::Unknown => RecordKey::Unknown,
        }
    }

    /// The scope whose loss takes this record away.
    pub fn scope(&self) -> Scope {
        let conversation = |id| Scope::Conversation { id };
        let project = |id| Scope::Project { id };
        match self {
            Self::Workspace(_)
            | Self::Member(_)
            | Self::Emoji(_)
            | Self::Team(_)
            | Self::MeetingRoom(_) => Scope::Workspace,
            Self::Conversation(it) => conversation(it.id),
            Self::Message(it) => conversation(it.conversation),
            Self::ReadMark(it) => conversation(it.conversation),
            Self::ThreadMark(it) => conversation(it.conversation),
            Self::Pin(it) => conversation(it.conversation),
            Self::Call(it) => conversation(it.conversation),
            Self::Meeting(it) => conversation(it.conversation),
            Self::Saved(it) => conversation(it.conversation),
            Self::Project(it) => project(it.id),
            Self::Task(it) => project(it.project),
            Self::Tag(it) => it.private_in.map_or(Scope::Workspace, project),
            Self::Comment(it) => project(it.project),
            Self::Template(it) => project(it.project),
            Self::Doc(it) => it.home.scope(),
            Self::DocComment(it) => it.home.scope(),
            Self::Goal(_) | Self::CheckIn(_) => Scope::Goals,
            Self::Rule(it) => it.plan.home.scope(),
            Self::ChatChoice(it) => conversation(it.conversation),
            Self::InboxItem(it) => it.source.scope(),
            Self::Settings(_)
            | Self::Section(_)
            | Self::SavedView(_)
            | Self::Draft(_)
            | Self::Scheduled(_)
            | Self::Approval(_)
            | Self::InboxCounts(_) => Scope::Own,
            Self::Unknown => Scope::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    /// What the clock on the wall shows more than UTC. 420 is WIB.
    pub utc_offset_minutes: i16,
    /// The earliest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holidays: Vec<Holiday>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKind {
    Channel,
    /// Between two people, who never change.
    Direct,
    /// Between several, without a name and without managers.
    Group,
    /// The application leaves out the whole conversation.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Posting {
    Everyone,
    Managers,
    /// Counts as managers only.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: ConversationId,
    pub kind: ConversationKind,
    /// Empty unless it is a channel: the others in it are the name.
    pub name: String,
    pub description: String,
    /// In the order they came.
    pub members: Vec<MemberId>,
    /// In the order they came to the channel. All of them are members.
    pub managers: Vec<MemberId>,
    pub posting: Posting,
    /// Left out if the reader does not see the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Always true unless it is a channel.
    pub is_private: bool,
    pub is_archived: bool,
}
