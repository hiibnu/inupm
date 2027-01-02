//! What a member asks the server to change, and what it answers.

use serde::{Deserialize, Serialize};

use crate::{
    Access, ApprovalId, Attention, Availability, CheckInId, CommandId, CommentId, Contact,
    ConversationId, Day, DocCommentId, DocHome, DocId, DocText, DraftPlace, Emoji, EmojiId, Epoch,
    FieldId, FieldTrait, FileId, GoalChange, GoalId, GoalStatus, GuessedKey, InboxItemId,
    InboxSubject, Kept, KeyResult, LabelField, LinkIs, Look, MeetingPlan, MemberId, MessageId,
    NewApproval, NewComment, NewField, NewMeeting, NewOption, NewProject, NewScheduled, NewStage,
    NewStep, NewTask, NewTeam, NewTemplate, OptionId, Passage, Position, Posting, ProjectField,
    ProjectId, Quarter, QuietHours, RelationIs, RelationKind, ResultValue, RoomId, RowOrder,
    RuleId, RulePlan, SavedView, SectionId, Seq, Shelf, StageField, StageId, Status, StepField,
    StepId, TagId, TaskField, TaskId, TeamId, TemplateId, Timestamp, ViewId,
};

/// What one action of a person changes. The server accepts all of it or
/// nothing.
///
/// The member and the ID name a batch for good: the server answers a repeated
/// one with its first answer, whatever it holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub id: CommandId,
    /// At least one, and at most [`limits::BATCH_COMMANDS`](crate::limits::BATCH_COMMANDS).
    pub commands: Vec<Command>,
}

/// Who did it, when, and everything derived from it is never said here: the
/// server knows it from the session, its clock, and its own data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    SendMessage(NewMessage),
    EditMessage {
        message: MessageId,
        body: String,
    },
    DeleteMessage {
        message: MessageId,
    },
    RestoreMessage {
        message: MessageId,
    },
    /// Takes one file out of a message, which stays as long as it says
    /// something without it.
    RemoveFile {
        message: MessageId,
        file: FileId,
    },
    /// Puts it back in its place.
    RestoreFile {
        message: MessageId,
        file: FileId,
    },
    /// Never moves a mark back, so a second device that was offline does no
    /// harm.
    MarkRead {
        conversation: ConversationId,
        seen: Position,
    },
    /// Moves the mark to right before this position, also back.
    MarkUnread {
        conversation: ConversationId,
        from: Position,
    },
    /// Never moves a mark back.
    MarkThreadRead {
        thread: MessageId,
        seen: Position,
    },
    /// The bell of a thread.
    FollowThread {
        thread: MessageId,
        is_followed: bool,
    },
    /// Gives a reaction, or takes it back.
    React {
        message: MessageId,
        emoji: Emoji,
        is_on: bool,
    },
    PinMessage {
        message: MessageId,
    },
    UnpinMessage {
        message: MessageId,
    },
    SaveMessage {
        message: MessageId,
    },
    UnsaveMessage {
        message: MessageId,
    },
    CreateTask(NewTask),
    /// Exactly one field, so that two people who change different ones never
    /// overwrite each other.
    ChangeTask {
        task: TaskId,
        to: TaskField,
        /// Set to take a change back: without effect, but still accepted, if
        /// the same field holds anything else by now.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<TaskField>,
    },
    /// Puts a task right after another one in the order of the whole
    /// workspace, or first.
    PlaceTask {
        task: TaskId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<TaskId>,
    },
    DeleteTask {
        task: TaskId,
    },
    RestoreTask {
        task: TaskId,
    },
    CreateChannel(NewChannel),
    /// Exactly one thing about a channel.
    ChangeChannel {
        conversation: ConversationId,
        to: ChannelField,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<ChannelField>,
    },
    SetManager {
        conversation: ConversationId,
        member: MemberId,
        is_manager: bool,
    },
    /// Opens the conversation between the member and these people: the one that
    /// exists, or a new one with this ID. [`Answer::replaced`] tells which. The
    /// rest of the batch may use the ID either way.
    StartChat {
        id: ConversationId,
        /// One for a direct conversation, more for a group. At most
        /// [`limits::GROUP`](crate::limits::GROUP) minus the member.
        members: Vec<MemberId>,
    },
    /// Of a channel or a group. Whoever is in already is passed over. Only the
    /// member themselves means that they join a channel.
    AddToChannel {
        conversation: ConversationId,
        members: Vec<MemberId>,
    },
    /// The member themselves means that they leave.
    RemoveFromChannel {
        conversation: ConversationId,
        member: MemberId,
    },
    /// Of the workspace.
    RenameWorkspace {
        name: String,
    },
    /// Gives a day another name too. Without one it is a work day again.
    SetHoliday {
        day: Day,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// How many work days of annual leave someone has in a year. Nothing means
    /// as many as everybody else.
    SetLeaveQuota {
        member: MemberId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        days: Option<u32>,
    },
    /// Exactly one field of the member themselves.
    ChangeProfile {
        to: ProfileField,
    },
    SetAccess {
        member: MemberId,
        to: Access,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<Access>,
    },
    /// Ends someone's work here. The member themselves means that they leave.
    DeactivateMember {
        member: MemberId,
    },
    /// Lets someone work here again. They return to no channel.
    RestoreMember {
        member: MemberId,
    },
    /// Its file must be there, with the purpose for it.
    AddEmoji {
        id: EmojiId,
        name: String,
        file: FileId,
    },
    DeleteEmoji {
        emoji: EmojiId,
    },
    RestoreEmoji {
        emoji: EmojiId,
    },
    CreateProject(NewProject),
    ChangeProject {
        project: ProjectId,
        to: ProjectField,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<ProjectField>,
    },
    SetProjectMember {
        project: ProjectId,
        member: MemberId,
        is_in: bool,
    },
    AddStage(NewStage),
    ChangeStage {
        stage: StageId,
        to: StageField,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<StageField>,
    },
    /// Puts it right after another one of its project, or first.
    PlaceStage {
        stage: StageId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<StageId>,
    },
    /// Its tasks get the other one.
    DeleteStage {
        stage: StageId,
        into: StageId,
    },
    /// With those of its tasks that still have the one they got instead.
    RestoreStage {
        stage: StageId,
    },
    AddField(NewField),
    ChangeField {
        field: FieldId,
        to: FieldTrait,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<FieldTrait>,
    },
    /// Puts it right after another one of its project, or first.
    PlaceField {
        field: FieldId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<FieldId>,
    },
    /// The tasks keep what they said in it, out of sight.
    DeleteField {
        field: FieldId,
    },
    RestoreField {
        field: FieldId,
    },
    AddOption {
        field: FieldId,
        option: NewOption,
    },
    ChangeOption {
        option: OptionId,
        to: LabelField,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<LabelField>,
    },
    DeleteOption {
        option: OptionId,
    },
    RestoreOption {
        option: OptionId,
    },
    /// The tag with this name, whatever its capitals: the one that exists, or a
    /// new one with this ID. [`Answer::replaced_tags`] tells which. The rest of
    /// the batch may use the ID either way.
    CreateTag {
        id: TagId,
        name: String,
        color: u64,
        /// The private project of the member, for a tag that only stands on
        /// private tasks so far.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        private_in: Option<ProjectId>,
    },
    ChangeTag {
        tag: TagId,
        to: LabelField,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<LabelField>,
    },
    /// Every task with the first tag has the second one instead.
    MergeTag {
        tag: TagId,
        into: TagId,
    },
    DeleteTag {
        tag: TagId,
    },
    /// Takes back that it was deleted or merged.
    RestoreTag {
        tag: TagId,
        /// Without effect, but still accepted, unless it was merged into this
        /// one. Missing: unless it was deleted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<TagId>,
    },
    /// Puts one tag on a task, or takes it off.
    TagTask {
        task: TaskId,
        tag: TagId,
        is_on: bool,
        /// The tag of the task that it stands before. Without one, or if that
        /// one is not on the task, it stands last. Moves one that is on it
        /// already only if this is set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<TagId>,
    },
    /// Says whether one person helps with a task.
    SetHelper {
        task: TaskId,
        member: MemberId,
        is_helping: bool,
    },
    /// All of these or none. A later one can stand after an earlier one, or be
    /// a part of it.
    CreateTasks {
        tasks: Vec<NewTask>,
    },
    /// With its parts. A part that is moved by itself leaves its whole.
    MoveTask {
        task: TaskId,
        to: ProjectId,
        /// Without effect, but still accepted, if it is in another project by
        /// now. Set for every move.
        from: ProjectId,
    },
    /// Without a kind they have nothing to do with each other.
    Relate {
        task: TaskId,
        other: TaskId,
        /// What `other` is to `task`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<RelationKind>,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<RelationIs>,
    },
    AddStep {
        task: TaskId,
        step: NewStep,
        /// The step of the same task that it stands after. Without one it
        /// stands first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<StepId>,
    },
    ChangeStep {
        step: StepId,
        to: StepField,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<StepField>,
    },
    PlaceStep {
        step: StepId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<StepId>,
    },
    DeleteStep {
        step: StepId,
    },
    /// Puts it back in its place.
    RestoreStep {
        step: StepId,
    },
    AddComment(NewComment),
    EditComment {
        comment: CommentId,
        body: String,
    },
    DeleteComment {
        comment: CommentId,
    },
    RestoreComment {
        comment: CommentId,
    },
    /// As [`Command::React`].
    ReactToComment {
        comment: CommentId,
        emoji: Emoji,
        is_on: bool,
    },
    /// Of the task itself.
    AddTaskFiles {
        task: TaskId,
        files: Vec<FileId>,
    },
    /// Takes one file off a task, or out of a comment on it.
    RemoveTaskFile {
        task: TaskId,
        file: FileId,
    },
    /// Puts it back in its place.
    RestoreTaskFile {
        task: TaskId,
        file: FileId,
    },
    /// Says which task a message is about.
    LinkMessage {
        message: MessageId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<TaskId>,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<LinkIs>,
    },
    SaveTemplate(NewTemplate),
    RenameTemplate {
        template: TemplateId,
        name: String,
        /// As in [`Command::ChangeTask`]: the name it must have.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<String>,
    },
    DeleteTemplate {
        template: TemplateId,
    },
    RestoreTemplate {
        template: TemplateId,
    },

    // The inbox. All of these leave alone what was raised after `up_to`, the
    // cursor of the copy that the member looked at, and items that are not
    // theirs or not there.
    /// Marks everything about something as read.
    ReadInbox {
        about: InboxSubject,
        up_to: Seq,
    },
    /// At most [`limits::INBOX_ITEMS`](crate::limits::INBOX_ITEMS), as in the
    /// next two.
    MarkInbox {
        items: Vec<InboxItemId>,
        is_read: bool,
        up_to: Seq,
    },
    /// Takes items out of the inbox, or puts them back. They stay as read or
    /// unread as they were.
    ClearInbox {
        items: Vec<InboxItemId>,
        is_cleared: bool,
        up_to: Seq,
    },
    /// Takes items away until a time, when they come back unread. One that has
    /// passed means that they came back then. Without one they are back in
    /// their first place, as read or unread as they are.
    PutOff {
        items: Vec<InboxItemId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<Timestamp>,
        up_to: Seq,
    },

    // Messages that wait. Once one was sent, everything but `SendScheduled` is
    // refused.
    Schedule(NewScheduled),
    EditScheduled {
        message: MessageId,
        body: String,
    },
    /// One that has passed means at once.
    MoveScheduled {
        message: MessageId,
        at: Timestamp,
    },
    /// Sends it now. Without effect, but still accepted, if it was sent.
    SendScheduled {
        message: MessageId,
    },
    DeleteScheduled {
        message: MessageId,
    },
    /// If its time has passed, it is sent at once.
    RestoreScheduled {
        message: MessageId,
    },

    // Meetings. Only whoever planned one changes it, and once they no longer work
    // here or left the conversation whoever may manage the channel or the members.
    // Until it is over.
    PlanMeeting(NewMeeting),
    /// All of it at once. The last one counts.
    ChangeMeeting {
        meeting: MessageId,
        #[serde(flatten)]
        plan: MeetingPlan,
    },
    CancelMeeting {
        meeting: MessageId,
    },
    RestoreMeeting {
        meeting: MessageId,
    },

    // Rooms that meetings take. Only whoever runs the workspace sets them up.
    CreateRoom {
        id: RoomId,
        name: String,
    },
    RenameRoom {
        room: RoomId,
        name: String,
    },
    /// Its meetings go on without one, unless it returns.
    DeleteRoom {
        room: RoomId,
    },
    RestoreRoom {
        room: RoomId,
    },

    // Approvals. Only whoever asked and the approvers know of one.
    /// With its card in the same step, if it has one.
    AskApproval(NewApproval),
    /// Of a member whose turn it is.
    AnswerApproval {
        approval: ApprovalId,
        is_yes: bool,
        /// A no needs one.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    /// Until someone after them answered, if they answer in order.
    TakeBackAnswer {
        approval: ApprovalId,
    },
    /// Whoever asked needs no answer any more, or needs one after all. Only
    /// while it waits.
    WithdrawApproval {
        approval: ApprovalId,
        is_withdrawn: bool,
    },
    /// For good, and only until the first answer. The card is a message of its
    /// own and stays.
    DeleteApproval {
        approval: ApprovalId,
    },

    // Documents, by whoever may write in the channel or work in the project.
    CreateDoc {
        id: DocId,
        #[serde(flatten)]
        home: DocHome,
        #[serde(flatten)]
        text: DocText,
    },
    /// What someone made of a text. If it is not what the document says any more,
    /// the server puts both changes together, see section 91. Never refused for
    /// what others wrote.
    WriteDoc {
        doc: DocId,
        /// What they had before them.
        from: DocText,
        to: DocText,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        guessed: Vec<GuessedKey>,
        /// The number of the version that this brings back. It begins a version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        restores: Option<u32>,
    },
    DeleteDoc {
        doc: DocId,
        /// Only if nobody wrote or said anything in it. Otherwise it stays, and
        /// this is still accepted.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        only_if_blank: bool,
    },
    RestoreDoc {
        doc: DocId,
    },
    CommentDoc {
        id: DocCommentId,
        doc: DocId,
        /// The line, as the person saw it. If it is not in its place any more,
        /// the server looks for it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passage: Option<Passage>,
        body: String,
    },
    /// Also opens it again.
    AnswerDocComment {
        comment: DocCommentId,
        body: String,
    },
    ResolveDocComment {
        comment: DocCommentId,
        is_resolved: bool,
    },
    /// One's own, with its answers.
    DeleteDocComment {
        comment: DocCommentId,
    },
    RestoreDocComment {
        comment: DocCommentId,
    },

    // Goals, by everyone but guests. Nobody else is told that there are any.
    CreateGoal {
        id: GoalId,
        title: String,
        owner: MemberId,
        quarter: Quarter,
        results: Vec<KeyResult>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        projects: Vec<ProjectId>,
    },
    /// All of it or nothing.
    ChangeGoal {
        goal: GoalId,
        #[serde(flatten)]
        change: GoalChange,
    },
    /// Lets a task count towards a goal by itself, or no longer.
    LinkGoalTask {
        goal: GoalId,
        task: TaskId,
        is_linked: bool,
    },
    DeleteGoal {
        goal: GoalId,
    },
    RestoreGoal {
        goal: GoalId,
    },
    CheckInGoal {
        id: CheckInId,
        goal: GoalId,
        status: GoalStatus,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        note: String,
        /// Only of results that are a number. Those of others are left out.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        values: Vec<ResultValue>,
    },
    /// One's own.
    DeleteCheckIn {
        check_in: CheckInId,
    },
    RestoreCheckIn {
        check_in: CheckInId,
    },

    // Rules, by everyone but guests: in a channel that they can write in, or a
    // project that is open to all
    CreateRule {
        id: RuleId,
        plan: RulePlan,
    },
    /// Replaces the plan, and lets the rule run as whoever says so, also if the
    /// plan stays as it is.
    ChangeRule {
        rule: RuleId,
        plan: RulePlan,
    },
    SwitchRule {
        rule: RuleId,
        is_on: bool,
    },
    DeleteRule {
        rule: RuleId,
    },
    RestoreRule {
        rule: RuleId,
    },

    // Teams
    CreateTeam(NewTeam),
    RenameTeam {
        team: TeamId,
        name: String,
        /// As in [`Command::ChangeTask`]: the name it must have.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<String>,
    },
    SetTeamMember {
        team: TeamId,
        member: MemberId,
        is_in: bool,
    },
    DeleteTeam {
        team: TeamId,
    },
    RestoreTeam {
        team: TeamId,
    },

    // What the member sets up for themselves
    SetStar {
        conversation: ConversationId,
        is_starred: bool,
    },
    /// Without a section it stands with the others of its kind.
    PutInSection {
        conversation: ConversationId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<SectionId>,
    },
    SetAttention {
        conversation: ConversationId,
        to: Attention,
        /// See [`ChatChoice::muted_until`](crate::ChatChoice::muted_until).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        muted_until: Option<Timestamp>,
    },
    /// The section with this name, whatever its capitals: the one that exists,
    /// or a new one with this ID, below the others.
    /// [`Answer::replaced_sections`] tells which. The rest of the batch may use
    /// the ID either way.
    CreateSection {
        id: SectionId,
        name: String,
    },
    RenameSection {
        section: SectionId,
        name: String,
    },
    /// Puts it right after another one, or first.
    PlaceSection {
        section: SectionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<SectionId>,
    },
    DeleteSection {
        section: SectionId,
    },
    /// With the conversations that got no other section since. If its name is
    /// taken, they join that one, and [`Answer::replaced_sections`] tells it.
    RestoreSection {
        section: SectionId,
    },
    /// All rows of one shelf in their order, see
    /// [`arrange_rows`](crate::arrange_rows).
    OrderRows {
        rows: Vec<ConversationId>,
    },
    SortShelf {
        #[serde(flatten)]
        shelf: Shelf,
        order: RowOrder,
    },
    /// Its name gets a number if it is taken.
    SaveView(SavedView),
    RenameView {
        view: ViewId,
        name: String,
    },
    ChangeView {
        view: ViewId,
        setup: String,
    },
    DeleteView {
        view: ViewId,
    },
    RestoreView {
        view: ViewId,
    },
    /// Without effect, but still accepted, if they have it already.
    AddKeyword {
        word: String,
        /// Its place among the others, from 0 on. Last without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<u32>,
    },
    RemoveKeyword {
        word: String,
    },
    /// Without a time it ends now, also for others.
    SetQuiet {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<Timestamp>,
        /// The end of the weekly hours that end now as well.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skipped_until: Option<Timestamp>,
    },
    SetQuietHours {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hours: Option<QuietHours>,
    },
    /// Without a text the draft goes, but only if nobody wrote it since `over`.
    SetDraft {
        place: DraftPlace,
        text: String,
        written_at: Timestamp,
        /// The version of the words that these replace, also of
        /// [`OtherWords`](crate::OtherWords). Missing if there were none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        over: Option<Seq>,
    },
    /// The member saw the words that lost, and has no use for them any more.
    DropWords {
        place: DraftPlace,
        version: Seq,
    },
    /// Sent once by every device when a server can keep these.
    TakeOver(Kept),
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewMessage {
    pub id: MessageId,
    pub conversation: ConversationId,
    /// Empty only with files, something passed on, a task, or a document.
    #[serde(default)]
    pub body: String,
    /// The message that this one replies to. The author follows the thread from
    /// then on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<MessageId>,
    /// Shows a reply in the conversation as well, see
    /// [`ReplyPlace::echo`](crate::ReplyPlace::echo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo: Option<MessageId>,
    /// All of them must be on the server, from the same member, and in no
    /// message yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileId>,
    /// The message to pass on. The server copies it, and of one that was passed
    /// on itself the original.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwards: Option<MessageId>,
    /// The task that it is sent to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shares: Option<TaskId>,
    /// The document that it is sent to show. Not together with a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shares_doc: Option<DocId>,
}

impl NewMessage {
    /// Words alone, in the conversation itself.
    pub fn text(id: MessageId, conversation: ConversationId, body: impl Into<String>) -> Self {
        Self {
            id,
            conversation,
            body: body.into(),
            thread: None,
            echo: None,
            files: Vec::new(),
            forwards: None,
            shares: None,
            shares_doc: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewChannel {
    pub id: ConversationId,
    /// Exactly as `channel_name` in the domain returns it.
    pub name: String,
    /// What it is for.
    #[serde(default)]
    pub description: String,
    pub is_private: bool,
    /// Whoever joins besides the member, who becomes its manager.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<MemberId>,
}

/// One thing about a channel with its whole value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum ChannelField {
    Name {
        value: String,
    },
    Description {
        value: String,
    },
    Privacy {
        is_private: bool,
    },
    Posting {
        value: Posting,
    },
    Project {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<ProjectId>,
    },
    Archived {
        is_archived: bool,
    },
    #[serde(other)]
    Unknown,
}

impl ChannelField {
    /// Whether both are about the same field, whatever they hold.
    pub fn is_same_field(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// One field of a member that they decide about themselves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum ProfileField {
    Name {
        value: String,
    },
    /// May be empty.
    Job {
        value: String,
    },
    Look {
        value: Look,
    },
    /// Without a file the photo goes away.
    Photo {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<FileId>,
    },
    Contact {
        value: Contact,
    },
    Availability {
        value: Availability,
    },
    /// Without a value it goes away.
    Status {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Status>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub id: CommandId,
    /// `seq` means nothing in another one.
    pub epoch: Epoch,
    /// Once the cursor of the reader is here, their copy holds the outcome. For
    /// a refusal, and for a batch that changed nothing, the last number at that
    /// time.
    pub seq: Seq,
    pub outcome: Outcome,
    /// Conversations that were there already under another ID. The application
    /// uses that one from now on, everywhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaced: Vec<Replaced>,
    /// The same for tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaced_tags: Vec<ReplacedTag>,
    /// The same for sections.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaced_sections: Vec<ReplacedSection>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Replaced {
    /// From [`Command::StartChat`]. It names nothing on the server.
    pub from: ConversationId,
    pub to: ConversationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReplacedTag {
    /// From [`Command::CreateTag`]. It names nothing on the server.
    pub from: TagId,
    pub to: TagId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReplacedSection {
    /// From [`Command::CreateSection`], [`Command::RestoreSection`], or
    /// [`Command::TakeOver`].
    pub from: SectionId,
    pub to: SectionId,
}

/// Closed on purpose: a third outcome would need another
/// [`PROTOCOL`](crate::PROTOCOL).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Outcome {
    Accepted,
    Refused(Refusal),
}

/// The first command that could not be, which ended the whole batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// Its place in the batch, from 0 on.
    pub command: u32,
    pub reason: RefusalReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    /// Something the command names is missing, deleted, taken, or out of
    /// bounds for this member. Which one it was is never told, because the
    /// difference would tell about what others hide.
    Unavailable,
    /// Something else of its kind has this name or prefix, and the member can
    /// see it or may know of it.
    Taken,
    /// There is no room for another one, see [`limits`](crate::limits).
    Full,
    /// The command makes no sense whatever the workspace holds: a blank title,
    /// a text that is too long, a start after the due date.
    Invalid,
    /// The server does not know this command or one of its values.
    Unsupported,
    #[serde(other)]
    Unknown,
}
