//! What someone does about a call. Each is one change of the workspace, and what
//! LiveKit must hear of it follows after the commit. Section 73 of
//! `docs/ARCHITECTURE.md`.

use inupm_protocol::{CallAnswer, CallPass, DeclineCall, JoinCall, LeaveCall, StartCall};
use time::OffsetDateTime;

use super::{
    LiveKit,
    seats::{self, Seated, Wanted},
};
use crate::{
    Result,
    api::{App, Reader, Refused},
    auth::{self, Session},
    workspaces::{Alone, Step, Stop, access_of},
};

/// Begins a call of that conversation or of a meeting there, or joins the one
/// that lives.
pub async fn start(
    app: &App,
    reader: Reader,
    session: Session,
    wanted: StartCall,
) -> Result<CallAnswer, Refused> {
    sit_down(
        app,
        reader,
        session,
        Wanted::In(wanted.conversation, wanted.meeting),
    )
    .await
}

/// Joins a call, or answers one that rings.
pub async fn join(
    app: &App,
    reader: Reader,
    session: Session,
    wanted: JoinCall,
) -> Result<CallAnswer, Refused> {
    sit_down(app, reader, session, Wanted::Call(wanted.call)).await
}

/// Gives up a seat, if it is still taken.
pub async fn leave(app: &App, reader: Reader, wanted: LeaveCall) -> Result<(), Refused> {
    offered(app)?;
    if wanted.seat.member != reader.member {
        return Err(Refused::Unavailable);
    }
    count(app, reader)?;
    change(app, reader, Deed::Leave(wanted.seat.stay.into())).await?;
    Ok(())
}

/// Ends a call that rings for this member, on all of their devices.
pub async fn decline(app: &App, reader: Reader, wanted: DeclineCall) -> Result<(), Refused> {
    offered(app)?;
    count(app, reader)?;
    change(app, reader, Deed::Decline(wanted)).await?;
    Ok(())
}

fn offered(app: &App) -> Result<&LiveKit, Refused> {
    app.livekit.as_ref().ok_or(Refused::Unavailable)
}

/// Each of them takes the lock of the workspace, like a command.
fn count(app: &App, reader: Reader) -> Result<(), Refused> {
    let is_within = app.limits.commands.take(reader, 1);
    is_within.map_err(|wait| Refused::TooMany(Some(wait)))
}

async fn sit_down(
    app: &App,
    reader: Reader,
    session: Session,
    wanted: Wanted,
) -> Result<CallAnswer, Refused> {
    let livekit = offered(app)?;
    let is_within = app.limits.calls.take(reader, 1);
    is_within.map_err(|wait| Refused::TooMany(Some(wait)))?;
    let seated = change(app, reader, Deed::Sit(session, wanted)).await?;
    let Some(Seated { call, seat, room }) = seated else {
        return Ok(CallAnswer::Full);
    };
    // Nobody hears of a seat that leads nowhere for long.
    if let Err(error) = livekit.create(&room).await {
        change(app, reader, Deed::Undo(seat.stay.into())).await?;
        return Err(error.into());
    }
    app.calls.look(room.clone());
    let token = livekit.token(&room, seat, OffsetDateTime::now_utc())?;
    let url = livekit.public_url.clone();
    Ok(CallAnswer::In(CallPass {
        call,
        seat,
        url,
        token,
    }))
}

enum Deed {
    Sit(Session, Wanted),
    Leave(i64),
    Undo(i64),
    Decline(DeclineCall),
}

/// Does one of them under the lock of the workspace. Only sitting down returns
/// anything, and nothing if there is no seat left.
async fn change(app: &App, reader: Reader, deed: Deed) -> Result<Option<Seated>, Refused> {
    let done = under_lock(app, reader, deed).await;
    // Also after an error, which may hide a commit that went through.
    app.hub.wake(reader.workspace);
    app.alarm.notify_one();
    done
}

async fn under_lock(app: &App, reader: Reader, deed: Deed) -> Result<Option<Seated>, Refused> {
    let _turn = app.turn(reader.workspace).await?;
    let alone = Alone::begin(&app.pool, reader.workspace).await?;
    let mut alone = alone.ok_or(Refused::Unavailable)?;
    let access = access_of(alone.conn(), reader).await?;
    let access = access.ok_or(Refused::Unavailable)?;
    if let Deed::Sit(session, _) = &deed
        && auth::still_open(alone.conn(), &[session.id])
            .await?
            .is_empty()
    {
        return Err(Refused::SignedOut);
    }
    let mut change = alone.change(reader.member, access, app.into());
    let done: Step<Option<Seated>> = match deed {
        Deed::Sit(session, wanted) => seats::take(&mut change, session.id, wanted).await,
        Deed::Leave(stay) => seats::leave(&mut change, stay).await.map(|()| None),
        Deed::Undo(stay) => seats::undo(&mut change, stay).await.map(|()| None),
        Deed::Decline(wanted) => seats::decline(&mut change, wanted.call)
            .await
            .map(|()| None),
    };
    let seated = done.map_err(|stop| match stop {
        Stop::Refused(_) => Refused::Unavailable,
        Stop::TooMany(wait) => Refused::TooMany(Some(wait)),
        Stop::Failed(error) => Refused::Failed(error),
    })?;
    let events = change.finish().await?;
    alone.commit(events).await?;
    Ok(seated)
}
