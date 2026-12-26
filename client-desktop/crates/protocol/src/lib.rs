//! What the application and the server say to each other. Types only: no
//! network, no files, no clock. The few functions here are rules that both
//! sides must apply in the same way.
//!
//! The algorithms behind these types are in `backend/docs/ARCHITECTURE.md`.
//!
//! An older application must survive a newer server, so every enum the server
//! can extend has an `Unknown` variant, and unknown fields are skipped. The
//! server never sends `Unknown`, and refuses a command that holds one.

pub mod commands;
pub mod emoji;
pub mod files;
pub mod frames;
pub mod http;
pub mod ids;
pub mod limits;
pub mod messages;
pub mod people;
pub mod records;
pub mod search;
pub mod sign_in;
pub mod values;
pub mod windows;
pub mod workspaces;

pub use commands::{
    Answer, Batch, ChannelField, Command, NewChannel, NewMessage, NewTask, Outcome, ProfileField,
    Refusal, RefusalReason, Replaced, TaskField,
};
pub use emoji::{Drawn, Emoji, is_emoji};
pub use files::{File, FileKind, FilePurpose, FileState, NewFile, PictureSize};
pub use frames::{Capability, ClientFrame, Delivery, GoodbyeReason, Hello, Resume, ServerFrame};
pub use http::{AccountInfo, ErrorBody, ErrorCode, Membership, SessionInfo, Snapshot};
pub use ids::{
    CommandId, ContentId, ConversationId, EmojiId, Epoch, FileId, IdMint, InviteId, MemberId,
    MessageId, NotAnId, ProjectId, ReturnTag, Secret, StageId, TaskId, WorkspaceId,
};
pub use messages::{
    ChatLine, CustomEmoji, Message, MessageContent, MessagePlace, Pin, Quote, Reaction, ReadMark,
    Replies, ReplyPlace, Saved, ThreadMark, Unread,
};
pub use people::{Access, Availability, Contact, Hair, Look, Member, Profile, Status, Zone};
pub use records::{
    Conversation, ConversationKind, Posting, Priority, Project, Record, RecordKey, Scope,
    ScopeContent, Stage, StageKind, Task, Workspace,
};
pub use search::{
    FileSearch, FoundFile, FoundFilePlace, FoundFiles, FoundMessages, FoundPlace, Has,
    MessageSearch,
};
pub use sign_in::{
    CodeCheck, CodeOutcome, CodeRequest, CodeSent, GoogleFinish, GoogleOutcome,
    GoogleReturnProblem, GoogleStart, GoogleStarted, Language, SignedIn, Ways,
};
pub use values::{Dates, Day, Due, MinuteOfDay, NotAValue, Position, Rank, Seq, Timestamp};
pub use windows::{Lane, Load, Page, Stretch, ThreadPlace};
pub use workspaces::{
    Decline, Done, Invitation, InvitationKey, Invitations, Invite, InviteLink, Invited, Join,
    LinkChange, LinkRequest, LookAt, NewWorkspace, WaitingInvitation,
};

/// Goes up only when an older counterpart can no longer take part. Everything
/// that an older one may skip is added without touching this.
///
/// 2: a copy holds only a part of the messages, and replies are among them. An
/// application that knows neither would show replies as messages, and take the
/// part for everything.
pub const PROTOCOL: u32 = 2;

/// Goes up whenever a record gains a kind or a field. An application that kept
/// records with a lower one has holes in them, so it loads everything again.
pub const RECORDS: u32 = 2;
