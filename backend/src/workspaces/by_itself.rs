//! What the server changes without being asked, next to what someone asks for in
//! `change.rs`: under the same lock, with the same checks and events.

use inupm_protocol::{Access, MemberId, MessageId, RuleId, WorkspaceId};
use sqlx::{Connection, PgConnection};
use time::OffsetDateTime;

use super::{Change, Step, Tools, access_of};
use crate::{api::Reader, calls, chat, inbox, own, rules, sync::Events};

/// One thing that is done as a whole or not at all, in the name of a member.
#[derive(Clone, Copy)]
pub enum Deed {
    /// Sends a message whose time has come.
    Send(MessageId),
    /// Leaves it to its author, because it could not go out.
    SetAside(MessageId),
    /// Brings an item back that was put off until now.
    Wake(i64),
    /// Ends a pause that is over.
    EndQuiet,
    /// Gives up a call that nobody answered.
    StopRinging(MessageId),
    /// Lets a rule answer what it heard, by the ID of the call.
    Answer(i64),
    /// Lets a rule look at the time.
    LookAtClock(RuleId),
}

/// The moment of a change, and what it needs.
#[derive(Clone, Copy)]
pub struct Moment<'a> {
    pub workspace: WorkspaceId,
    /// The last number that was given out.
    pub seq: i64,
    pub now: OffsetDateTime,
    pub tools: Tools<'a>,
}

/// `conn` must be in a transaction that holds the lock. Returns what has to be
/// told if that is committed.
pub async fn by_itself(
    conn: &mut PgConnection,
    at: Moment<'_>,
    member: MemberId,
    deed: Deed,
) -> Step<Events> {
    let mut trial = conn.begin().await.map_err(crate::Error::from)?;
    let reader = Reader {
        workspace: at.workspace,
        member,
    };
    // Someone who left sees nothing, whatever they were.
    let access = access_of(&mut trial, reader).await?;
    let access = access.unwrap_or(Access::Guest);
    let mut change = Change::begin(&mut trial, reader, access, at.now, at.seq, at.tools);
    let done = match deed {
        Deed::Send(message) => chat::send_due(&mut change, message).await,
        Deed::SetAside(message) => chat::set_aside(&mut change, message).await,
        Deed::Wake(item) => inbox::wake(&mut change, item).await,
        Deed::EndQuiet => own::end_quiet(&mut change).await,
        Deed::StopRinging(call) => calls::stop_ringing(&mut change, call).await,
        Deed::Answer(call) => rules::answer(&mut change, call).await,
        Deed::LookAtClock(rule) => rules::look_at_clock(&mut change, rule).await,
    };
    let done = match done {
        Ok(()) => change.settle().await,
        Err(stop) => Err(stop),
    };
    if let Err(stop) = done {
        trial.rollback().await.map_err(crate::Error::from)?;
        return Err(stop);
    }
    let events = change.finish().await?;
    trial.commit().await.map_err(crate::Error::from)?;
    Ok(events)
}
