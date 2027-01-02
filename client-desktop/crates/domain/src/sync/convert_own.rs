//! What a member sets up for themselves, in the words of both sides.

use inupm_protocol as wire;

use super::convert;
use crate::{
    Attention, ConversationId, DraftPlace, InboxId, InboxItem, InboxReason, InboxSource, MessageId,
    Moment, QuietHours, RowOrder, ScheduledId, Scope as ViewScope, SendPlace, SendProblem, Shelf,
    Weekdays,
};

impl ScheduledId {
    /// It has the ID of the message that it becomes.
    pub fn on_wire(self) -> Option<wire::MessageId> {
        MessageId(self.0).on_wire()
    }
}

impl InboxId {
    pub(crate) fn on_wire(self) -> Option<wire::InboxItemId> {
        wire::InboxItemId::new(self.0)
    }
}

impl DraftPlace {
    pub(crate) fn on_wire(self) -> Option<wire::DraftPlace> {
        Some(match self {
            Self::Chat(chat) => wire::DraftPlace::Conversation {
                id: chat.on_wire()?,
            },
            Self::Thread(_, message) => wire::DraftPlace::Thread {
                id: message.on_wire()?,
            },
            Self::Task(task) => wire::DraftPlace::Task {
                id: task.on_wire()?,
            },
        })
    }
}

/// Nothing for a thread whose conversation nobody knows.
pub(super) fn draft_place(
    of: wire::DraftPlace,
    conversation: Option<wire::ConversationId>,
) -> Option<DraftPlace> {
    Some(match of {
        wire::DraftPlace::Conversation { id } => DraftPlace::Chat(id.into()),
        wire::DraftPlace::Thread { id } => DraftPlace::Thread(conversation?.into(), id.into()),
        wire::DraftPlace::Task { id } => DraftPlace::Task(id.into()),
        wire::DraftPlace::Unknown => return None,
    })
}

/// Nothing for one that this version does not know.
pub(super) fn shelf(of: wire::Shelf) -> Option<Shelf> {
    Some(match of {
        wire::Shelf::Starred => Shelf::Starred,
        wire::Shelf::Section { id } => Shelf::Section(id.into()),
        wire::Shelf::Channels => Shelf::Channels,
        wire::Shelf::Projects => Shelf::Projects,
        wire::Shelf::Chats => Shelf::Chats,
        wire::Shelf::Unknown => return None,
    })
}

pub(super) fn wire_shelf(of: Shelf) -> Option<wire::Shelf> {
    Some(match of {
        Shelf::Starred => wire::Shelf::Starred,
        Shelf::Section(id) => wire::Shelf::Section { id: id.on_wire()? },
        Shelf::Channels => wire::Shelf::Channels,
        Shelf::Projects => wire::Shelf::Projects,
        Shelf::Chats => wire::Shelf::Chats,
    })
}

pub(super) fn row_order(of: wire::RowOrder) -> RowOrder {
    match of {
        wire::RowOrder::Manual => RowOrder::Manual,
        wire::RowOrder::Recent => RowOrder::Recent,
        wire::RowOrder::Name => RowOrder::Name,
    }
}

pub(super) fn wire_row_order(of: RowOrder) -> wire::RowOrder {
    match of {
        RowOrder::Manual => wire::RowOrder::Manual,
        RowOrder::Recent => wire::RowOrder::Recent,
        RowOrder::Name => wire::RowOrder::Name,
    }
}

pub(super) fn wire_attention(of: Attention) -> wire::Attention {
    match of {
        Attention::All => wire::Attention::All,
        Attention::Mentions => wire::Attention::Mentions,
        Attention::Nothing => wire::Attention::Nothing,
    }
}

pub(super) fn attention(of: wire::Attention) -> Attention {
    match of {
        wire::Attention::All => Attention::All,
        wire::Attention::Mentions => Attention::Mentions,
        wire::Attention::Nothing => Attention::Nothing,
    }
}

/// Nothing for hours on no day at all.
pub(super) fn quiet_hours(of: wire::QuietHours) -> Option<QuietHours> {
    let days = (0..7).filter(|day| of.days & 1 << day != 0);
    Some(QuietHours {
        days: Weekdays::new(days)?,
        from: of.from.get().into(),
        to: of.to.get().into(),
    })
}

pub(super) fn wire_quiet_hours(of: QuietHours) -> Option<wire::QuietHours> {
    let minute = |of: u32| wire::MinuteOfDay::new(u16::try_from(of).ok()?);
    Some(wire::QuietHours {
        days: of.days.iter().fold(0, |days, day| days | 1 << day),
        from: minute(of.from)?,
        to: minute(of.to)?,
    })
}

pub(super) fn view_scope(of: wire::ViewPlace) -> Option<ViewScope> {
    Some(match of {
        wire::ViewPlace::Mine => ViewScope::Mine,
        wire::ViewPlace::Project { id } => ViewScope::Project(id.into()),
        wire::ViewPlace::Channel { id } => ViewScope::Channel(id.into()),
        wire::ViewPlace::Unknown => return None,
    })
}

pub(super) fn wire_view_place(of: ViewScope) -> Option<wire::ViewPlace> {
    Some(match of {
        ViewScope::Mine => wire::ViewPlace::Mine,
        ViewScope::Project(id) => wire::ViewPlace::Project { id: id.on_wire()? },
        ViewScope::Channel(id) => wire::ViewPlace::Channel { id: id.on_wire()? },
    })
}

pub(super) fn send_place(of: &wire::Scheduled) -> SendPlace {
    SendPlace {
        chat: ConversationId::from(of.conversation),
        parent: of.thread.map(Into::into),
        is_also_in_chat: of.echo.is_some(),
    }
}

pub(super) fn send_problem(of: wire::SendProblem) -> SendProblem {
    match of {
        wire::SendProblem::Closed => SendProblem::Closed,
        wire::SendProblem::Gone => SendProblem::Gone,
    }
}

pub(super) fn inbox_reason(of: wire::InboxReason) -> Option<InboxReason> {
    Some(match of {
        wire::InboxReason::Mention => InboxReason::Mention,
        wire::InboxReason::Reply => InboxReason::Reply,
        wire::InboxReason::Comment => InboxReason::Comment,
        wire::InboxReason::Reaction => InboxReason::Reaction,
        wire::InboxReason::Assigned => InboxReason::Assigned,
        wire::InboxReason::Due => InboxReason::Due,
        wire::InboxReason::Overdue => InboxReason::Overdue,
        wire::InboxReason::Approval => InboxReason::Approval,
        wire::InboxReason::Answered => InboxReason::Answered,
        wire::InboxReason::DocComment => InboxReason::DocComment,
        wire::InboxReason::CheckIn => InboxReason::CheckIn,
        wire::InboxReason::Rule => InboxReason::Rule,
        wire::InboxReason::MissedCall => InboxReason::MissedCall,
        wire::InboxReason::Unknown => return None,
    })
}

pub(super) fn inbox_source(of: wire::InboxSource) -> Option<InboxSource> {
    Some(match of {
        wire::InboxSource::Message {
            conversation,
            message,
            thread,
        } => InboxSource::Message {
            chat: conversation.into(),
            message: message.into(),
            parent: thread.map(Into::into),
        },
        wire::InboxSource::Task { task, .. } => InboxSource::Task(task.into()),
        wire::InboxSource::Comment { task, comment, .. } => {
            InboxSource::Comment(task.into(), comment.into())
        }
        wire::InboxSource::Approval { approval } => InboxSource::Approval(approval.into()),
        wire::InboxSource::DocComment { doc, comment, .. } => {
            InboxSource::DocComment(doc.into(), comment.into())
        }
        wire::InboxSource::CheckIn { goal, check_in } => {
            InboxSource::CheckIn(goal.into(), check_in.into())
        }
        wire::InboxSource::Rule { rule, run, .. } => InboxSource::Run(rule.into(), run.into()),
        wire::InboxSource::Unknown => return None,
    })
}

/// Nothing for one that this version cannot show.
pub(super) fn inbox_item(of: &wire::InboxItem, utc_offset: i64) -> Option<InboxItem> {
    let moment = |at| Moment::of(at, utc_offset);
    Some(InboxItem {
        id: InboxId(of.id.get()),
        reason: inbox_reason(of.reason)?,
        source: inbox_source(of.source)?,
        from: convert::actor(of.from, of.rule.as_ref()),
        at: moment(of.at),
        is_read: of.is_read,
        is_cleared: of.is_cleared,
        later: of.later.map(moment),
        shown: (of.shown_at != of.at).then(|| moment(of.shown_at)),
    })
}

/// Nothing if the minute that the wall shows is the same, because the screen
/// is less exact.
pub(super) fn other_time(
    known: wire::Timestamp,
    shown: Moment,
    utc_offset: i64,
) -> Option<wire::Timestamp> {
    (Moment::of(known, utc_offset) != shown).then(|| shown.real(utc_offset))
}

/// Whether both name the same files in the same order.
pub(super) fn are_same_files(shown: &[crate::Attachment], known: &[wire::File]) -> bool {
    shown.len() == known.len() && shown.iter().zip(known).all(|(a, b)| a.id.0 == b.id.get())
}
