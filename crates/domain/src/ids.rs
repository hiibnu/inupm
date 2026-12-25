use crate::codec::{Damage, Read, Reader, Stored, Writer};

/// Leaves room for every ID that is still to come.
pub(crate) const MOST: u64 = 1 << 56;

/// The number of the next ID of its kind, which still has many after it.
pub(crate) fn count(from: &mut Reader<'_>) -> Read<u64> {
    let next = u64::read(from)?;
    (next < MOST / 2).then_some(next).ok_or(Damage)
}

macro_rules! id {
    ($($name:ident),* $(,)?) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u64);

        impl Stored for $name {
            fn write(&self, out: &mut Writer) {
                out.number(self.0);
            }

            fn read(from: &mut Reader<'_>) -> Read<Self> {
                let id = from.value_number()?;
                (id < MOST).then_some(Self(id)).ok_or(Damage)
            }
        }
    )*};
}

id!(
    AppId,
    ApprovalId,
    CallId,
    CheckInId,
    CommentId,
    ConversationId,
    DeskId,
    DocCommentId,
    DocId,
    DocVersionId,
    EmojiId,
    FieldId,
    FileId,
    GoalId,
    InboxId,
    InviteId,
    MeetingId,
    MemberId,
    MessageId,
    OptionId,
    ProjectId,
    ResultId,
    RoomId,
    RuleId,
    RunId,
    ScheduledId,
    SectionId,
    StageId,
    StepId,
    TagId,
    TaskId,
    TeamId,
    TemplateId,
    ViewId,
    WorkspaceId,
);
