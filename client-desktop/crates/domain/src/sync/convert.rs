//! The same things in the words of the server and of this application.

use std::sync::Arc;

use inupm_protocol as wire;

use crate::{
    Access, ChatLine, ConversationId, Dates, Due, InviteId, MemberId, MessageId, Moment, Posting,
    Priority, ProjectId, Stage, StageId, TaskId, TaskStatus, WorkspaceId,
};

macro_rules! from_wire {
    ($($name:ident),* $(,)?) => {$(
        impl From<wire::$name> for $name {
            fn from(id: wire::$name) -> Self {
                Self(id.get())
            }
        }
    )*};
}

from_wire!(
    ConversationId,
    InviteId,
    MemberId,
    MessageId,
    ProjectId,
    StageId,
    TaskId,
    WorkspaceId,
);

macro_rules! on_wire {
    ($($name:ident),* $(,)?) => {$(
        impl $name {
            /// Nothing if no server can know it.
            pub fn on_wire(self) -> Option<wire::$name> {
                wire::$name::new(self.0)
            }
        }
    )*};
}

on_wire!(
    ConversationId,
    InviteId,
    MemberId,
    MessageId,
    StageId,
    TaskId
);

pub(super) fn access(of: wire::Access) -> Access {
    match of {
        wire::Access::Owner => Access::Owner,
        wire::Access::Admin => Access::Admin,
        wire::Access::Member => Access::Member,
        wire::Access::Guest | wire::Access::Unknown => Access::Guest,
    }
}

impl From<wire::Access> for Access {
    fn from(of: wire::Access) -> Self {
        access(of)
    }
}

impl From<Access> for wire::Access {
    fn from(of: Access) -> Self {
        match of {
            Access::Owner => Self::Owner,
            Access::Admin => Self::Admin,
            Access::Member => Self::Member,
            Access::Guest => Self::Guest,
        }
    }
}

pub(super) fn posting(of: wire::Posting) -> Posting {
    match of {
        wire::Posting::Everyone => Posting::Everyone,
        wire::Posting::Managers | wire::Posting::Unknown => Posting::Managers,
    }
}

pub(super) fn priority(of: wire::Priority) -> Priority {
    match of {
        wire::Priority::Normal | wire::Priority::Unknown => Priority::Normal,
        wire::Priority::High => Priority::High,
        wire::Priority::Urgent => Priority::Urgent,
    }
}

pub(super) fn wire_priority(of: Priority) -> wire::Priority {
    match of {
        Priority::Normal => wire::Priority::Normal,
        Priority::High => wire::Priority::High,
        Priority::Urgent => wire::Priority::Urgent,
    }
}

pub(super) fn status(of: wire::StageKind) -> TaskStatus {
    match of {
        wire::StageKind::NotStarted => TaskStatus::NotStarted,
        wire::StageKind::InProgress | wire::StageKind::Unknown => TaskStatus::InProgress,
        wire::StageKind::InReview => TaskStatus::InReview,
        wire::StageKind::Blocked => TaskStatus::Blocked,
        wire::StageKind::Done => TaskStatus::Done,
    }
}

pub(super) fn stage(of: &wire::Stage, project: ProjectId) -> Stage {
    let name = of.name.as_deref().map(Arc::from);
    Stage::shared(project, of.id.into(), status(of.kind), name, of.color)
}

/// The first day here is not the first one of the server.
fn day(of: wire::Day) -> u32 {
    let passed = of.get() - wire::Day::FIRST_IN_APP.get();
    u32::try_from(passed).unwrap_or(0)
}

fn wire_day(of: u32) -> Option<wire::Day> {
    let day = i32::try_from(of).ok()?;
    wire::Day::new(day.checked_add(wire::Day::FIRST_IN_APP.get())?)
}

pub(super) fn dates(of: wire::Dates) -> Dates {
    Dates {
        start: of.start.map(|start| Moment::new(day(start), 0, 0)),
        due: of.due.map(|due| match due.minute {
            Some(minute) => Due::at(Moment::new(day(due.day), 0, minute.get().into())),
            None => Due::on(day(due.day)),
        }),
    }
}

/// Nothing if a date is beyond the calendar of the server.
pub(super) fn wire_dates(of: Dates) -> Option<wire::Dates> {
    let start = match of.start {
        Some(start) => Some(wire_day(start.day())?),
        None => None,
    };
    let due = match of.due {
        Some(due) => {
            let minute = due.time().map(|(hour, minute)| hour * 60 + minute);
            let minute = minute.and_then(|it| u16::try_from(it).ok());
            Some(wire::Due {
                day: wire_day(due.day())?,
                minute: minute.and_then(wire::MinuteOfDay::new),
            })
        }
        None => None,
    };
    Some(wire::Dates { start, due })
}

/// Nothing for a line that this version cannot tell.
pub(super) fn line(of: &wire::ChatLine) -> Option<ChatLine> {
    Some(match of {
        wire::ChatLine::Joined => ChatLine::Joined,
        wire::ChatLine::Left => ChatLine::Left,
        wire::ChatLine::Added { members } => ChatLine::Added(people(members)),
        wire::ChatLine::Removed { member } => ChatLine::Removed((*member).into()),
        wire::ChatLine::Manager { member, is_manager } => {
            ChatLine::Manager((*member).into(), *is_manager)
        }
        wire::ChatLine::Unknown => return None,
    })
}

pub(super) fn people(of: &[wire::MemberId]) -> Vec<MemberId> {
    of.iter().map(|id| (*id).into()).collect()
}

/// Whether both lists name the same people in the same order.
pub(super) fn are_same(people: &[MemberId], wire: &[wire::MemberId]) -> bool {
    people.len() == wire.len() && people.iter().zip(wire).all(|(a, b)| a.0 == b.get())
}
