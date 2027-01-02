//! What the application and the server say to each other. Types only: no
//! network, no files, no clock. The few functions here are rules that both
//! sides must apply in the same way.
//!
//! The algorithms behind these types are in `backend/docs/ARCHITECTURE.md`.
//!
//! An older application must survive a newer server, so every enum the server
//! can extend has an `Unknown` variant, and unknown fields are skipped. The
//! server never sends `Unknown`, and refuses a command that holds one.

pub mod approvals;
pub mod attendance;
pub mod audit;
pub mod automation;
pub mod calls;
pub mod commands;
pub mod docs;
pub mod emoji;
pub mod files;
pub mod frames;
pub mod github;
pub mod goals;
pub mod http;
pub mod ids;
pub mod inbox;
pub mod later;
pub mod leave;
pub mod limits;
pub mod meetings;
pub mod messages;
pub mod own;
pub mod people;
pub mod projects;
pub mod records;
pub mod sales;
pub mod search;
pub mod sign_in;
pub mod tasks;
pub mod teams;
pub mod updates;
pub mod values;
pub mod windows;
pub mod work;
pub mod workspaces;

pub use approvals::{Approval, ApprovalAnswer, ApprovalCard, ApprovalKind, Approver, NewApproval};
pub use attendance::{
    Attend, Attendance, AttendanceToday, Attending, WorkDay, WorkMark, WorkState,
};
pub use audit::{AuditEntry, AuditPage, Audited};
pub use automation::{
    ByRule, Rule, RuleCondition, RuleDeed, RuleHome, RulePlan, RuleRun, RuleTrigger, RunFailure,
    RunOutcome, RunStep, RunSubject,
};
pub use calls::{
    Call, CallAnswer, CallPass, CallSeat, CallState, DeclineCall, JoinCall, LeaveCall, NotASeat,
    StartCall,
};
pub use commands::{
    Answer, Batch, ChannelField, Command, NewChannel, NewMessage, Outcome, ProfileField, Refusal,
    RefusalReason, Replaced, ReplacedSection, ReplacedTag,
};
pub use docs::{
    Doc, DocAnswer, DocComment, DocHome, DocLink, DocPlace, DocText, DocVersion, GuessedKey,
    Passage,
};
pub use emoji::{Drawn, Emoji, is_emoji};
pub use files::{File, FileKind, FilePurpose, FileState, NewFile, PictureSize};
pub use frames::{Capability, ClientFrame, Delivery, GoodbyeReason, Hello, Resume, ServerFrame};
pub use github::{GithubConnected, GithubHook, GithubHooks, HookSetup, NewGithubHook, Push};
pub use goals::{CheckIn, Goal, GoalChange, GoalStatus, KeyResult, Measure, Quarter, ResultValue};
pub use http::{
    AccountInfo, Device, Devices, EndDevice, ErrorBody, ErrorCode, Membership, SessionInfo,
    SignedInDevice, Snapshot, System,
};
pub use ids::{
    ApprovalId, AuditId, CheckInId, CommandId, CommentId, ContactId, ContentId, ConversationId,
    DealId, DocCommentId, DocId, EmojiId, Epoch, FieldId, FileId, GoalId, HookId, IdMint,
    InboxItemId, InviteId, MemberId, MessageId, NotAnId, OptionId, ProjectId, ProjectUpdateId,
    ResultId, ReturnTag, RoomId, RuleId, RunId, Secret, SectionId, StageId, StepId, TagId, TaskId,
    TeamId, TemplateId, ViewId, WorkspaceId,
};
pub use inbox::{
    InboxCount, InboxCounts, InboxFilter, InboxItem, InboxPlace, InboxReason, InboxSource,
    InboxStretch, InboxSubject,
};
pub use later::{NewScheduled, Scheduled, SendProblem};
pub use leave::{Away, Holiday, Leave, LeaveProblem, LeaveRules, LeaveType, annual_left};
pub use meetings::{Booking, Meeting, MeetingPlan, MeetingRoom, NewMeeting};
pub use messages::{
    ChatLine, CustomEmoji, Message, MessageContent, MessagePlace, Pin, Quote, Reaction, ReadMark,
    Replies, ReplyPlace, Saved, TaskLink, TaskName, ThreadMark, Unread,
};
pub use own::{
    Attention, ChatChoice, Draft, DraftPlace, Kept, KeptSection, OtherWords, QuietHours, RowOrder,
    SavedView, Section, Settings, Shelf, ShelfOrder, ViewPlace, arrange_rows,
};
pub use people::{Access, Availability, Contact, Hair, Look, Member, Profile, Status, Zone};
pub use projects::{
    Field, FieldKind, FieldOption, FieldValue, PlannedDue, PlannedStep, Project, ProjectFacts,
    Stage, StageKind, Tag, TagFate, TaskPlan, Template, ValueIn,
};
pub use records::{
    Conversation, ConversationKind, Posting, Record, RecordKey, Scope, ScopeContent, Workspace,
};
pub use sales::{
    ContactFacts, Deal, DealFacts, DealStage, DeleteContact, DeleteDeal, Sales, SalesContact,
    SalesContacts, SaveContact, SaveDeal, SetSalesPerson,
};
pub use search::{
    CommentFileSearch, CommentSearch, FileSearch, FoundCommentPlace, FoundComments, FoundFile,
    FoundFilePlace, FoundFiles, FoundMessages, FoundPlace, FoundTaskFile, FoundTaskFilePlace,
    FoundTaskFiles, Has, MessageSearch,
};
pub use sign_in::{
    CodeCheck, CodeOutcome, CodeRequest, CodeSent, GoogleFinish, GoogleOutcome,
    GoogleReturnProblem, GoogleStart, GoogleStarted, Language, SignedIn, Ways,
};
pub use tasks::{
    Comment, CommentStretch, Handoff, Happened, KeyIn, Priority, Relation, RelationKind, Repeat,
    SaidIn, StageMark, Step, Task, TaskChange, TaskDetails, TaskFile,
};
pub use teams::{NewTeam, Team};
pub use updates::{ProjectUpdate, ProjectUpdates, SayUpdate};
pub use values::{Dates, Day, Due, MinuteOfDay, NotAValue, Position, Rank, Seq, Timestamp};
pub use windows::{Lane, Load, Page, Stretch, ThreadPlace};
pub use work::{
    FieldTrait, LabelField, LinkIs, NewComment, NewDetails, NewField, NewOption, NewProject,
    NewStage, NewStep, NewTask, NewTemplate, Origin, ProjectField, RelationIs, StageField,
    StepField, TaskField,
};
pub use workspaces::{
    Decline, Done, Invitation, InvitationKey, Invitations, Invite, InviteLink, Invited, Join,
    LinkChange, LinkRequest, LookAt, NewWorkspace, WaitingInvitation,
};

/// Goes up only when an older counterpart can no longer take part. Everything
/// that an older one may skip is added without touching this.
///
/// 2: a copy holds only a part of the messages, and replies are among them. An
/// application that knows neither would show replies as messages, and take the
/// part for everything. Still 2 with steps 4 and 5, with calls,
/// meetings, approvals, documents, goals, rules, pushes, and rooms, whose records an older one can skip.
pub const PROTOCOL: u32 = 2;

/// Goes up whenever a record gains a kind or a field. An application that kept
/// records with a lower one has holes in them, so it loads everything again.
pub const RECORDS: u32 = 19;

/// Records from this version of [`RECORDS`] on can be shown until everything is
/// loaded again. Whatever they lack has a value that hides something, and never
/// one that would let someone do what the server refuses.
pub const SHOWN_FROM: u32 = 3;
