//! Product data and rules, independent of the UI framework.

mod access;
mod accounts;
mod approvals;
mod apps;
mod arrange;
mod audit;
mod automation;
mod calls;
mod channels;
mod chat_changes;
mod clock;
mod codec;
mod colleagues;
mod comments;
mod conversation;
mod copies;
mod dates;
mod delivery;
mod docs;
mod drafts;
mod emoji;
mod emoji_data;
mod fields;
mod files;
mod finds;
mod forward;
mod goal_undo;
mod goals;
mod held_tasks;
mod helpers;
mod history;
mod ids;
mod inbox;
mod inbox_window;
mod invites;
mod keep;
mod leave;
mod ledger;
mod links;
mod managing;
pub mod markup;
mod meetings;
mod member;
mod mentions;
pub mod merge;
mod messages;
pub mod mock;
mod news;
mod overview;
pub mod page;
mod past;
mod photo;
mod place;
mod private;
mod profile;
mod project_facts;
mod project_members;
mod projects;
mod quiet;
mod reactions;
mod relations;
mod repeat;
mod robots;
mod rooms;
mod sales;
mod saving;
mod scheduled;
mod search;
mod search_more;
mod setup;
mod shared_drafts;
mod shelves;
mod sidebar;
mod staff;
mod stages;
mod step_order;
mod step_tasks;
mod steps;
mod subtasks;
pub mod sync;
pub use inupm_protocol::{Capability, LeaveProblem, LeaveType};
mod tabs;
mod tags;
mod task;
mod templates;
mod threads;
mod transfer;
mod uploads;
mod views;
mod windows;
mod workspace;
mod workspaces;

pub use access::{Access, Permission};
pub use accounts::{
    CODE_DIGITS, Found, GoogleAnswer, GoogleProblem, GoogleReply, GoogleRequest, Invitation,
    Profile, SignInCode, SignInProblem, Verified,
};
pub use approvals::{
    Answer, Approval, ApprovalDraft, ApprovalKind, ApprovalProblem, ApprovalState, Approver,
    AskedFor,
};
pub use apps::{App, AppDraft, AppProblem, Service};
pub use arrange::{Group, Horizon, Row, covers, grouped, groups, rows, select};
pub use audit::{AuditEntry, AuditKind};
pub use automation::{
    Condition, Deed, Effect, Failure, MOST_CONDITIONS, MOST_DEEDS, Outcome, Rehearsal, Rule,
    RuleHome, RulePlan, RuleProblem, RuleRest, RuleSubject, RuleWord, Run, RunsHere, Trigger,
    fill_in, has_rule_word,
};
pub use calls::{Call, CallEnd, CallState, Caller, CallerFacts};
pub use channels::{ChannelDraft, NameProblem, channel_name};
pub use chat_changes::{ChatChange, ChatLine, Push};
pub use clock::{Moment, Month, WorkClock, real_time};
pub use colleagues::{Cue, TalkPlace};
pub use comments::{Comment, DeletedComment};
pub use conversation::{
    Conversation, ConversationKind, Delivery, Message, Mine, Posting, Reaction, ReactionKind,
};
pub use dates::{Dates, Due, End};
pub use delivery::Connection;
pub use docs::{Doc, DocAnswer, DocComment, DocHome, DocVersion, Passage, SharedDoc};
pub use drafts::{Draft, DraftPlace};
pub use emoji::{
    CustomEmoji, Emoji, EmojiGroup, EmojiProblem, KnownEmoji, Picture, PictureFormat, emoji_name,
    known_emoji, known_emoji_named,
};
pub use fields::{Amount, Field, FieldKind, FieldOption, FieldValue};
pub use files::{
    Attachment, FileKind, FilePlace, FileProblem, FileScope, FileSource, FoundFile, LARGEST_FILE,
    MOST_FILES, NewFile, RemovedFile, TaskFile,
};
pub use finds::{FindState, Findable, Finder, Findings, LooksAt, Question, Reach, Results};
pub use forward::{Destination, Quote};
pub use goals::{
    CheckIn, Goal, GoalPlan, GoalProblem, GoalStatus, KeyResult, MOST_RESULTS, Measure, Quarter,
};
pub use history::{Change, ChangeKind, KeyIn};
pub use ids::{
    AppId, ApprovalId, CallId, CheckInId, CommentId, ConversationId, DeskId, DocCommentId, DocId,
    DocVersionId, EmojiId, FieldId, FileId, GoalId, InboxId, InviteId, MeetingId, MemberId,
    MessageId, OptionId, ProjectId, ResultId, RoomId, RuleId, RunId, ScheduledId, SectionId,
    StageId, StepId, TagId, TaskId, TeamId, TemplateId, ViewId, WorkspaceId,
};
pub use inbox::{Arrival, InboxGroup, InboxItem, InboxReason, InboxSource, InboxSubject};
pub use inbox_window::{InboxList, InboxPart, Manner, RuleNews};
pub use invites::{Invite, InviteDraft, InviteLink, InviteProblem};
pub use keep::{Pin, Saved};
pub use leave::{AWAY_DAYS, Away, Holiday};
pub use links::SharedTask;
pub use managing::ChannelSettings;
pub use meetings::{LENGTHS, Meeting, MeetingPlan, MeetingProblem, REMINDER};
pub use member::{Contact, Hair, Look, Member, Presence, Status, Zone};
pub use mentions::{EVERYONE, MentionGroup, Mentioned, Team, WHO_IS_HERE, called};
pub use messages::{DeletedMessage, MessagePath};
pub use overview::{Concern, Load, Overview, Week};
pub use past::{Paged, Past, PastChange, PastStage, PastValue};
pub use photo::RemovedPhoto;
pub use place::{Decor, DecorKind, Desk, Floor, Rect, Room, RoomKind, Vec2};
pub use project_facts::{ProjectFacts, ProjectSummary};
pub use projects::{PrefixProblem, ProjectDraft, ProjectProblem, prefix_of};
pub use quiet::{Attention, QuietHours};
pub use relations::{Relation, RelationChange, RelationProblem};
pub use repeat::{NextTask, Repeat, Weekdays};
pub use robots::Robot;
pub use rooms::MeetingRoom;
pub use sales::{deal_due, deal_due_on_wire};
pub use saving::{FileDamage, KeptFile, NeededFiles, SavedFile, Snapshot, is_pasted_name};
pub use scheduled::{Scheduled, SendPlace, SendProblem};
pub use search::{Hit, MessageFilter, Query, Score};
pub use search_more::{Days, Has};
pub use setup::{SetupChange, numbered_name};
pub use shared_drafts::OtherWords;
pub use shelves::{RowOrder, RowSpot};
pub use sidebar::{DeletedSection, Section, Shelf};
pub use staff::StaffChange;
pub use stages::Stage;
pub use step_order::StepMove;
pub use step_tasks::StepTask;
pub use steps::{DeletedStep, Step};
pub use tabs::ChatTab;
pub use tags::{Tag, TagChange, check_tag_name};
pub use task::{DeletedTask, Handoff, Placement, Priority, Project, Task, TaskDraft, TaskStatus};
pub use templates::Template;
pub use threads::Followed;
pub use transfer::PlaceChange;
pub use uploads::{UploadChoice, UploadProblem, Uploading};
pub use views::{
    DueFilter, FieldTest, Filter, Grouping, Layout, SavedView, Scope, Sort, StatusFilter, ViewSetup,
};
pub use windows::{Going, OnScreen, Row as MessageRow, Thread, Window};
pub use workspace::Workspace;
pub use workspaces::{WorkspaceDraft, WorkspaceInfo, WorkspaceProblem};
