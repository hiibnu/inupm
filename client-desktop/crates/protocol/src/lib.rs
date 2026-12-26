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
pub mod frames;
pub mod http;
pub mod ids;
pub mod limits;
pub mod records;
pub mod values;

pub use commands::{Answer, Batch, Command, NewTask, Outcome, Refusal, RefusalReason, TaskField};
pub use frames::{Capability, ClientFrame, Delivery, GoodbyeReason, Hello, Resume, ServerFrame};
pub use http::{ErrorBody, ErrorCode, Membership, SessionInfo, Snapshot};
pub use ids::{
    CommandId, ContentId, ConversationId, Epoch, IdMint, MemberId, MessageId, NotAnId, ProjectId,
    StageId, TaskId, WorkspaceId,
};
pub use records::{
    Access, ChatLine, Conversation, ConversationKind, Member, Message, MessageContent, Posting,
    Priority, Project, ReadMark, Record, RecordKey, Scope, ScopeContent, Stage, StageKind, Task,
    Workspace,
};
pub use values::{Dates, Day, Due, MinuteOfDay, NotAValue, Position, Rank, Seq, Timestamp};

/// Goes up only when an older counterpart can no longer take part. Everything
/// that an older one may skip is added without touching this.
pub const PROTOCOL: u32 = 1;

/// Goes up whenever a record gains a kind or a field. An application that kept
/// records with a lower one has holes in them, so it loads everything again.
pub const RECORDS: u32 = 1;
