//! How much a workspace holds, so that no snapshot gets too large for an
//! application. Triggers count it.

use inupm_protocol::{Command, TaskField, limits};

use super::{Change, Step, Stop};
use crate::Result;

/// Bytes as they go over the wire, at least.
#[derive(Clone, Copy)]
pub struct Held {
    /// By all shared projects, all documents of channels, all goals, and all
    /// rules together.
    shared: i64,
    /// By whoever changes something, alone.
    pub own: i64,
}

impl Held {
    /// What may go above each ceiling so that nobody is kept from finishing a
    /// task or from shortening a document.
    pub const ABOVE: i64 = 4 * 1024 * 1024;

    pub async fn read(change: &mut Change<'_>) -> Result<Self> {
        let held = "
            SELECT coalesce(sum(used_bytes) FILTER (WHERE keeper_id = 0), 0)::bigint,
                coalesce(sum(used_bytes) FILTER (WHERE keeper_id <> 0), 0)::bigint
            FROM held_bytes WHERE workspace_id = $1 AND keeper_id IN (0, $2)
        ";
        let query = sqlx::query_as(held).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me));
        let (shared, own) = query.fetch_one(&mut *change.conn).await?;
        Ok(Self { shared, own })
    }

    /// Whether this can be more after a command, which does not ask itself.
    pub fn can_grow_with(command: &Command) -> bool {
        !matches!(
            command,
            Command::SendMessage(_)
                | Command::EditMessage { .. }
                | Command::MarkRead { .. }
                | Command::MarkUnread { .. }
                | Command::MarkThreadRead { .. }
                | Command::React { .. }
                | Command::SendScheduled { .. }
                | Command::PlanMeeting(_)
                | Command::ChangeMeeting { .. }
                | Command::CancelMeeting { .. }
                | Command::RestoreMeeting { .. }
                | Command::AskApproval(_)
                | Command::AnswerApproval { .. }
                | Command::TakeBackAnswer { .. }
                | Command::WithdrawApproval { .. }
                | Command::DeleteApproval { .. }
                | Command::WriteDoc { .. }
                | Command::DeleteDoc { .. }
                | Command::ResolveDocComment { .. }
                | Command::DeleteDocComment { .. }
                | Command::LinkGoalTask {
                    is_linked: false,
                    ..
                }
                | Command::DeleteGoal { .. }
                | Command::DeleteCheckIn { .. }
                | Command::SwitchRule { .. }
                | Command::DeleteRule { .. }
                | Command::ReadInbox { .. }
                | Command::MarkInbox { .. }
                | Command::ClearInbox { .. }
                | Command::PutOff { .. }
        )
    }

    /// Whoever is above a ceiling already can still make it less.
    pub fn fits(self, before: Self, command: &Command) -> Step {
        // Finishing a task that repeats makes another, which should not wait
        // until someone made room, but cannot go on for ever either.
        let is_finishing = matches!(
            command,
            Command::ChangeTask {
                to: TaskField::Stage { .. },
                ..
            }
        );
        let more = if is_finishing { Self::ABOVE } else { 0 };
        self.has_room_since(before, more)
    }

    /// The same with `more` above each ceiling.
    pub fn has_room_since(self, before: Self, more: i64) -> Step {
        let is_too_much = |now, before, most: i64| now > most + more && now > before;
        if is_too_much(self.shared, before.shared, limits::SHARED_BYTES)
            || is_too_much(self.own, before.own, limits::OWN_BYTES)
        {
            return Err(Stop::FULL);
        }
        Ok(())
    }
}
