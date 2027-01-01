//! The same things in the words of the server and of this application.

use std::{collections::HashMap, sync::Arc};

use inupm_protocol as wire;

use crate::{
    Access, Amount, ApprovalId, ApprovalKind, Attachment, CallId, ChatLine, CheckInId, Contact,
    ConversationId, ConversationKind, Dates, DocCommentId, DocId, Due, Emoji, EmojiId, FileId,
    FileSource, GoalId, Hair, InviteId, Look, MeetingId, MeetingPlan, MemberId, Message, MessageId,
    MessagePath, Moment, Posting, Presence, Priority, ProjectId, Push, Quote, ReactionKind,
    ResultId, Robot, RoomId, RuleId, RunId, SectionId, Stage, StageId, Status, TaskId, TaskStatus,
    TeamId, ViewId, WorkspaceId, Zone, forward::NOWHERE,
};

/// Where the files are that did not arrive yet.
pub(crate) type Sources = HashMap<wire::FileId, FileSource>;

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
    ApprovalId,
    CheckInId,
    ConversationId,
    DocCommentId,
    DocId,
    EmojiId,
    FileId,
    GoalId,
    InviteId,
    MemberId,
    MessageId,
    ProjectId,
    ResultId,
    RoomId,
    RuleId,
    RunId,
    SectionId,
    StageId,
    TaskId,
    TeamId,
    ViewId,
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
    ApprovalId,
    CheckInId,
    ConversationId,
    DocCommentId,
    DocId,
    EmojiId,
    FileId,
    GoalId,
    InviteId,
    MemberId,
    MessageId,
    ProjectId,
    ResultId,
    RoomId,
    RuleId,
    SectionId,
    StageId,
    TaskId,
    TeamId,
    ViewId
);

/// Whoever stands on the screen for something: the rule if one did it, and not
/// the person it ran as.
pub(crate) fn actor(by: wire::MemberId, rule: Option<&wire::ByRule>) -> MemberId {
    rule.map_or(by.into(), |it| Robot::Rule(it.id.into()).actor())
}

pub(super) fn access(of: wire::Access) -> Access {
    match of {
        wire::Access::Owner => Access::Owner,
        wire::Access::Admin => Access::Admin,
        wire::Access::Member => Access::Member,
        wire::Access::Guest | wire::Access::Unknown => Access::Guest,
    }
}

impl From<wire::MessageId> for MeetingId {
    fn from(id: wire::MessageId) -> Self {
        Self(id.get())
    }
}

impl MeetingId {
    /// On a server a meeting has the ID of its line.
    pub fn on_wire(self) -> Option<wire::MessageId> {
        wire::MessageId::new(self.0)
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

pub(super) fn wire_posting(of: Posting) -> wire::Posting {
    match of {
        Posting::Everyone => wire::Posting::Everyone,
        Posting::Managers => wire::Posting::Managers,
    }
}

/// A direct conversation is with whoever in it is not this member.
pub(super) fn kind(about: &wire::Conversation, me: MemberId) -> ConversationKind {
    match about.kind {
        wire::ConversationKind::Channel | wire::ConversationKind::Unknown => {
            ConversationKind::Channel
        }
        wire::ConversationKind::Group => ConversationKind::Group,
        wire::ConversationKind::Direct => {
            let mut others = about.members.iter().filter(|it| it.get() != me.0);
            ConversationKind::Direct(others.next().map_or(me, |it| (*it).into()))
        }
    }
}

/// Nothing for one that this version cannot draw.
pub(super) fn reaction(of: &wire::Emoji) -> Option<ReactionKind> {
    Some(match of {
        wire::Emoji::Drawn { name } => match name {
            wire::Drawn::Agree => ReactionKind::Agree,
            wire::Drawn::Love => ReactionKind::Love,
            wire::Drawn::Done => ReactionKind::Done,
            wire::Drawn::Seen => ReactionKind::Seen,
            wire::Drawn::Celebrate => ReactionKind::Celebrate,
            wire::Drawn::Funny => ReactionKind::Funny,
            wire::Drawn::Unknown => return None,
        },
        wire::Emoji::Plain { text } => ReactionKind::Emoji(Emoji::Plain(text.as_str().into())),
        wire::Emoji::Custom { id } => ReactionKind::Emoji(Emoji::Custom((*id).into())),
        wire::Emoji::Unknown => return None,
    })
}

pub(super) fn wire_reaction(of: &ReactionKind) -> Option<wire::Emoji> {
    let name = match of {
        ReactionKind::Agree => wire::Drawn::Agree,
        ReactionKind::Love => wire::Drawn::Love,
        ReactionKind::Done => wire::Drawn::Done,
        ReactionKind::Seen => wire::Drawn::Seen,
        ReactionKind::Celebrate => wire::Drawn::Celebrate,
        ReactionKind::Funny => wire::Drawn::Funny,
        ReactionKind::Emoji(Emoji::Plain(text)) => {
            return Some(wire::Emoji::Plain {
                text: text.to_string(),
            });
        }
        ReactionKind::Emoji(Emoji::Custom(id)) => {
            return Some(wire::Emoji::Custom { id: id.on_wire()? });
        }
    };
    Some(wire::Emoji::Drawn { name })
}

pub(super) fn wire_file(of: &Attachment, id: wire::FileId) -> wire::File {
    let picture = match of.source {
        FileSource::Server { picture } => picture,
        FileSource::Path(_) | FileSource::Bytes(_) => None,
    };
    wire::File {
        id,
        name: of.name.to_string(),
        size: of.size,
        picture: picture.map(|(width, height)| wire::files::PictureSize { width, height }),
    }
}

/// `sources` has those that are still on this computer.
pub(crate) fn files(of: &[wire::files::File], sources: &Sources) -> Vec<Attachment> {
    let files = of.iter().map(|file| Attachment {
        id: file.id.into(),
        name: file.name.as_str().into(),
        size: file.size,
        source: sources
            .get(&file.id)
            .cloned()
            .unwrap_or(FileSource::Server {
                picture: file.picture.map(|it| (it.width, it.height)),
            }),
    });
    files.collect()
}

pub(super) fn quote(of: &wire::Quote, sources: &Sources, utc_offset: i64) -> Quote {
    let source = of.source.map(|it| MessagePath {
        chat: it.conversation.into(),
        parent: it.thread.map(Into::into),
        id: it.message.into(),
    });
    Quote {
        author: actor(of.author, of.rule.as_ref()),
        at: Moment::of(of.at, utc_offset),
        body: of.body.as_str().into(),
        files: files(&of.files, sources),
        source: source.unwrap_or(NOWHERE),
        is_unseen: source.is_none(),
        through: None,
    }
}

/// A message by itself, as a search finds it.
pub(crate) fn found(of: &wire::Message, utc_offset: i64) -> Message {
    let body = match &of.content {
        wire::MessageContent::Text { body, .. } => body.as_str(),
        _ => "",
    };
    let at = Moment::of(of.at, utc_offset);
    let author = actor(of.author, of.rule.as_ref());
    let mut message = Message::new(of.id.into(), author, at, body);
    let sources = Sources::new();
    message.files = files(&of.files, &sources);
    let quote = of.quote.as_ref();
    message.quote = quote.map(|it| Arc::new(self::quote(it, &sources, utc_offset)));
    message
}

// People

pub(super) fn presence(of: wire::Availability) -> Presence {
    match of {
        wire::Availability::Open => Presence::Open,
        wire::Availability::Focusing => Presence::Focusing,
        wire::Availability::InConversation => Presence::InConversation,
        wire::Availability::Away => Presence::Away,
    }
}

/// Nobody chooses to be offline.
pub(crate) fn availability(of: Presence) -> Option<wire::Availability> {
    Some(match of {
        Presence::Open => wire::Availability::Open,
        Presence::Focusing => wire::Availability::Focusing,
        Presence::InConversation => wire::Availability::InConversation,
        Presence::Away => wire::Availability::Away,
        Presence::Offline => return None,
    })
}

pub(super) fn status_line(of: &wire::Status, utc_offset: i64) -> Status {
    Status {
        text: of.text.as_str().into(),
        until: of.until.map(|until| Moment::of(until, utc_offset)),
    }
}

pub(super) fn contact(of: Option<&wire::Contact>) -> Contact {
    of.map_or_default(|of| Contact {
        team: of.team.as_str().into(),
        phone: of.phone.as_str().into(),
        email: of.email.as_str().into(),
        zone: match of.zone {
            wire::Zone::Western => Zone::Western,
            wire::Zone::Central => Zone::Central,
            wire::Zone::Eastern => Zone::Eastern,
        },
    })
}

pub(crate) fn wire_contact(of: &Contact) -> wire::Contact {
    wire::Contact {
        team: of.team.to_string(),
        phone: of.phone.to_string(),
        email: of.email.to_string(),
        zone: match of.zone {
            Zone::Western => wire::Zone::Western,
            Zone::Central => wire::Zone::Central,
            Zone::Eastern => wire::Zone::Eastern,
        },
    }
}

/// Without one that this version can draw it comes from the ID.
pub(super) fn look(of: Option<&wire::Look>, id: MemberId) -> Look {
    let Some(of) = of.filter(|it| it.is_known()) else {
        let pick = |from: u64, count: u64| u8::try_from(id.0 / from % count).unwrap_or(0);
        return Look {
            skin: pick(1, 4),
            hair: Hair::ALL[usize::from(pick(1, Hair::ALL.len() as u64))],
            hair_color: pick(3, 4),
            outfit: pick(2, 6),
            glasses: id.0.is_multiple_of(5),
        };
    };
    Look {
        skin: of.skin,
        hair: match of.hair {
            wire::Hair::Short | wire::Hair::Unknown => Hair::Short,
            wire::Hair::Swept => Hair::Swept,
            wire::Hair::Curly => Hair::Curly,
            wire::Hair::Bob => Hair::Bob,
            wire::Hair::Long => Hair::Long,
            wire::Hair::Bun => Hair::Bun,
            wire::Hair::Headscarf => Hair::Headscarf,
        },
        hair_color: of.hair_color,
        outfit: of.outfit,
        glasses: of.glasses,
    }
}

pub(crate) fn wire_look(of: Look) -> wire::Look {
    wire::Look {
        skin: of.skin,
        hair: match of.hair {
            Hair::Short => wire::Hair::Short,
            Hair::Swept => wire::Hair::Swept,
            Hair::Curly => wire::Hair::Curly,
            Hair::Bob => wire::Hair::Bob,
            Hair::Long => wire::Hair::Long,
            Hair::Bun => wire::Hair::Bun,
            Hair::Headscarf => wire::Hair::Headscarf,
        },
        hair_color: of.hair_color,
        outfit: of.outfit,
        glasses: of.glasses,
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

pub(crate) fn approval_kind(of: wire::ApprovalKind) -> ApprovalKind {
    match of {
        wire::ApprovalKind::Leave { from, to, leave } => ApprovalKind::Leave {
            from: day(from),
            to: day(to),
            leave,
        },
        wire::ApprovalKind::Purchase { amount } => ApprovalKind::Purchase {
            amount: Amount::thousandths(amount),
        },
        wire::ApprovalKind::Document => ApprovalKind::Document,
        wire::ApprovalKind::Other | wire::ApprovalKind::Unknown => ApprovalKind::Other,
    }
}

/// Nothing if a day is beyond the calendar of the server.
pub(super) fn wire_approval_kind(of: ApprovalKind) -> Option<wire::ApprovalKind> {
    Some(match of {
        ApprovalKind::Leave { from, to, leave } => wire::ApprovalKind::Leave {
            from: wire_day(from)?,
            to: wire_day(to)?,
            leave,
        },
        ApprovalKind::Purchase { amount } => wire::ApprovalKind::Purchase {
            amount: amount.in_thousandths(),
        },
        ApprovalKind::Document => wire::ApprovalKind::Document,
        ApprovalKind::Other => wire::ApprovalKind::Other,
    })
}

/// The first day here is not the first one of the server.
pub(super) fn day(of: wire::Day) -> u32 {
    let passed = of.get() - wire::Day::FIRST_IN_APP.get();
    u32::try_from(passed).unwrap_or(0)
}

pub(crate) fn wire_day(of: u32) -> Option<wire::Day> {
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

pub(crate) fn meeting_plan(of: &wire::MeetingPlan, utc_offset: i64) -> MeetingPlan {
    MeetingPlan {
        title: of.title.as_str().into(),
        at: Moment::of(of.at, utc_offset),
        minutes: meeting_minutes(of),
        people: people(&of.people),
        room: of.room.map(Into::into),
        note: of.note.as_str().into(),
    }
}

/// More would make the file of the workspace look damaged.
fn meeting_minutes(of: &wire::MeetingPlan) -> u32 {
    of.minutes.min(wire::limits::MEETING_MINUTES)
}

pub(super) fn wire_meeting_plan(of: &MeetingPlan, at: wire::Timestamp) -> wire::MeetingPlan {
    wire::MeetingPlan {
        title: of.title.to_string(),
        at,
        minutes: of.minutes,
        people: of.people.iter().filter_map(|it| it.on_wire()).collect(),
        note: of.note.to_string(),
        room: of.room.and_then(RoomId::on_wire),
    }
}

/// Whether both say the same.
pub(crate) fn is_same_plan(shown: &MeetingPlan, known: &wire::MeetingPlan, offset: i64) -> bool {
    *shown.title == *known.title
        && *shown.note == *known.note
        && shown.at == Moment::of(known.at, offset)
        && shown.minutes == meeting_minutes(known)
        && shown.room == known.room.map(Into::into)
        && are_same(&shown.people, &known.people)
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
        wire::ChatLine::Renamed { from, to } => ChatLine::Renamed {
            from: from.as_str().into(),
            to: to.as_str().into(),
        },
        wire::ChatLine::Privacy { is_private } => ChatLine::Closed(*is_private),
        wire::ChatLine::Posting { posting } => ChatLine::Posting(self::posting(*posting)),
        wire::ChatLine::Archived { is_archived } => ChatLine::Archived(*is_archived),
        wire::ChatLine::Described => ChatLine::PurposeChanged,
        wire::ChatLine::Project { is_linked, project } => match project {
            _ if !is_linked => ChatLine::Project(None),
            Some(project) => ChatLine::Project(Some((*project).into())),
            None => ChatLine::ProjectUnseen,
        },
        wire::ChatLine::Call { call } => ChatLine::Call(CallId(call.id.get())),
        wire::ChatLine::Meeting { meeting } => ChatLine::Meeting(meeting.id.into()),
        wire::ChatLine::Push { push } => ChatLine::Push(Arc::new(Push::of(push))),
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
