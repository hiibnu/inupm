//! What this person did and the copy of the server does not hold yet, in one
//! order for everything.

use std::collections::HashSet;

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{
    ApprovalId, Batch, Capability, ChannelField, Command, CommandId, CommentId, ConversationId,
    DraftPlace, MessageId, RefusalReason, Seq, StepField, TaskField, TaskId, Timestamp, limits,
};

use super::{
    dependents::Work,
    diff::{own_needs, work_needs},
    facts::Fact,
    rules,
    uploads::{Upload, files_of},
};
use crate::Amount;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum Progress {
    /// Only the first one of these that is ready may have left this computer.
    Waiting,
    /// The server has it, but the cursor is not there yet.
    Accepted { seq: Seq },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub batch: Batch,
    pub made: Timestamp,
    #[serde(flatten)]
    pub progress: Progress,
    /// What its commands name and the server needs first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Upload>,
    /// A delivery brought its message before the answer came. Then it counts
    /// among the replies already.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_there: bool,
    /// Its files were sent a second time, because the server did not know them
    /// any more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_second: bool,
    /// It left for a history of the server that is over. The new one may hold
    /// it, so it stays as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_left: bool,
    /// The revision of the copy that holds it as it is now.
    #[serde(skip)]
    pub since: u64,
}

/// Something that the server did not take. All of it is gone from the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub reason: RefusalReason,
    /// The refused batch, and the later ones that made no sense without it.
    pub batches: Vec<Batch>,
}

impl Refused {
    /// Whether there is anything to tell. That a read mark did not move is
    /// nobody's concern, nor that a message is gone which someone kept only for
    /// themselves.
    pub fn is_worth_telling(&self) -> bool {
        let mut commands = self.batches.iter().flat_map(|batch| &batch.commands);
        commands.any(|command| match command {
            // Drafts have their own words for it.
            Command::UnsaveMessage { .. }
            | Command::FollowThread { .. }
            | Command::SetDraft { .. }
            | Command::DropWords { .. }
            | Command::TakeOver(_)
            // Nobody wrote a word in it.
            | Command::DeleteDoc {
                only_if_blank: true,
                ..
            } => false,
            // Whatever it was about is gone, and so is its place.
            Command::SaveMessage { .. }
            | Command::SetStar { .. }
            | Command::PutInSection { .. }
            | Command::PlaceSection { .. }
            | Command::OrderRows { .. }
            | Command::SortShelf { .. }
            | Command::SetAttention { .. }
            | Command::ClearInbox { .. }
            | Command::PutOff { .. } => self.reason == RefusalReason::Full,
            command => !is_mark(command),
        })
    }
}

/// What a delivery brings that already has the command in it.
pub(super) fn brings(command: &Command) -> Option<wire::RecordKey> {
    Some(match command {
        Command::SendMessage(message) => wire::RecordKey::Message { id: message.id },
        Command::SendScheduled { message } => wire::RecordKey::Message { id: *message },
        Command::PlanMeeting(new) => wire::RecordKey::Message { id: new.id },
        Command::AskApproval(new) => wire::RecordKey::Approval { id: new.id },
        Command::AddComment(comment) => wire::RecordKey::Comment { id: comment.id },
        Command::RestoreComment { comment } => wire::RecordKey::Comment { id: *comment },
        Command::CreateGoal { id, .. } => wire::RecordKey::Goal { id: *id },
        Command::CheckInGoal { id, .. } => wire::RecordKey::CheckIn { id: *id },
        Command::CreateRule { id, .. } => wire::RecordKey::Rule { id: *id },
        _ => return None,
    })
}

/// The same for what a delivery takes away. Without the comments of a task
/// nobody could tell that one of them does not count any more.
pub(super) fn takes(command: &Command) -> Option<wire::RecordKey> {
    match command {
        Command::DeleteComment { comment } => Some(wire::RecordKey::Comment { id: *comment }),
        _ => None,
    }
}

/// Whether it only says what someone has read.
pub(super) fn is_mark(command: &Command) -> bool {
    matches!(
        command,
        Command::MarkRead { .. }
            | Command::MarkUnread { .. }
            | Command::MarkThreadRead { .. }
            | Command::ReadInbox { .. }
            | Command::MarkInbox { .. }
    )
}

/// Whether it is about words that nobody sent yet.
pub(super) fn is_draft(command: &Command) -> bool {
    draft_of(command).is_some()
}

/// Words of the person that the server did not take. They stay until the person
/// lets go of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsent {
    pub at: Timestamp,
    pub place: UnsentPlace,
    pub text: String,
    /// What the words came with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Upload>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum UnsentPlace {
    Message {
        conversation: wire::ConversationId,
    },
    /// A reply.
    Reply {
        conversation: wire::ConversationId,
        thread: wire::MessageId,
    },
    /// What a channel is for.
    Purpose {
        conversation: wire::ConversationId,
    },
    /// Another text for a message.
    Edit {
        message: wire::MessageId,
    },
    /// The title of a new task.
    NewTask {
        project: wire::ProjectId,
    },
    Title {
        task: TaskId,
    },
    Description {
        task: TaskId,
    },
    /// Something to tick off in a task.
    Step {
        task: TaskId,
    },
    /// Another text for a step.
    StepText {
        step: wire::StepId,
    },
    Comment {
        task: TaskId,
    },
    /// Another text for a comment.
    CommentText {
        comment: CommentId,
    },
    /// Files of a task itself.
    TaskFiles {
        task: TaskId,
    },
    /// A request for approval that no conversation shows.
    Approval,
    /// The reason of an answer to one.
    Reason {
        approval: ApprovalId,
    },
    /// The title and the text of a document.
    Doc {
        doc: wire::DocId,
    },
    /// A comment on a document.
    DocComment {
        doc: wire::DocId,
    },
    /// An answer to one.
    DocAnswer {
        comment: wire::DocCommentId,
    },
    /// The title of a goal, which may be a new one that nobody has.
    Goal {
        goal: wire::GoalId,
    },
    /// What someone said about a goal.
    CheckIn {
        goal: wire::GoalId,
    },
    /// The name or a text of a rule, which may be a new one that nobody has.
    Rule {
        rule: wire::RuleId,
    },
    #[serde(other)]
    Unknown,
}

impl UnsentPlace {
    pub(super) fn in_lane(conversation: ConversationId, thread: Option<MessageId>) -> Self {
        match thread {
            Some(thread) => Self::Reply {
                conversation,
                thread,
            },
            None => Self::Message { conversation },
        }
    }
}

impl Entry {
    /// Whether the server has everything that its commands name.
    pub fn is_ready(&self) -> bool {
        self.files.iter().all(|it| it.is_whole)
    }

    /// Lets it start from nothing under another name.
    pub fn begin_anew(&mut self, id: CommandId, revision: u64) {
        self.batch.id = id;
        self.is_second = true;
        self.has_left = false;
        self.since = revision;
        for file in &mut self.files {
            (file.is_whole, file.sent) = (false, 0);
        }
    }

    /// Everything that someone typed for it. What they changed about a meeting is
    /// in `Replica::words_about_meetings`, because only the rest tells what is new.
    /// So it is with the reasons of answers, and with everything in documents and
    /// about goals.
    pub fn texts(&self) -> Vec<Unsent> {
        let mut texts = Vec::new();
        let mut keep_all = |place, text: &String, files: Vec<Upload>| {
            if !text.is_empty() || !files.is_empty() {
                texts.push(Unsent {
                    at: self.made,
                    place,
                    text: text.clone(),
                    files,
                });
            }
        };
        for command in &self.batch.commands {
            let said = match command {
                Command::SendMessage(message) => Some(message),
                Command::Schedule(new) => Some(&new.message),
                _ => None,
            };
            if let Some(message) = said {
                let conversation = message.conversation;
                let place = UnsentPlace::in_lane(conversation, message.thread);
                keep_all(place, &message.body, self.files.clone());
                continue;
            }
            if let Command::AddComment(comment) = command {
                let place = UnsentPlace::Comment { task: comment.task };
                keep_all(place, &comment.body, self.files.clone());
                continue;
            }
            if let Command::AddTaskFiles { task, .. } = command {
                let place = UnsentPlace::TaskFiles { task: *task };
                keep_all(place, &String::new(), self.files.clone());
                continue;
            }

            let mut keep = |place, text: &String| keep_all(place, text, Vec::new());
            match command {
                Command::CreateChannel(new) => {
                    let conversation = new.id;
                    keep(UnsentPlace::Purpose { conversation }, &new.description);
                }
                Command::ChangeChannel {
                    conversation,
                    to: ChannelField::Description { value },
                    ..
                } => {
                    let conversation = *conversation;
                    keep(UnsentPlace::Purpose { conversation }, value);
                }
                Command::EditMessage { message, body }
                | Command::EditScheduled { message, body } => {
                    keep(UnsentPlace::Edit { message: *message }, body);
                }
                Command::PlanMeeting(new) => {
                    let conversation = new.conversation;
                    let text = format!("{}\n{}", new.plan.title, new.plan.note);
                    let text = text.trim().to_owned();
                    keep(UnsentPlace::Message { conversation }, &text);
                }
                Command::AskApproval(new) => {
                    let place = new.card.map_or(UnsentPlace::Approval, |it| {
                        UnsentPlace::in_lane(it.conversation, it.thread)
                    });
                    let amount = match new.what {
                        wire::ApprovalKind::Purchase { amount } => {
                            // Without groups every language reads it the same.
                            let label = Amount::thousandths(amount).label(',');
                            format!("{}\n", label.replace('.', ""))
                        }
                        _ => String::new(),
                    };
                    let text = format!("{}\n{amount}{}", new.title, new.note);
                    keep_all(place, &text.trim().to_owned(), self.files.clone());
                }
                Command::EditComment { comment, body } => {
                    keep(UnsentPlace::CommentText { comment: *comment }, body);
                }
                Command::CreateTask(task) => keep_task(task, &mut keep),
                Command::CreateTasks { tasks } => {
                    for task in tasks {
                        keep_task(task, &mut keep);
                    }
                }
                Command::AddStep { task, step, .. } => {
                    keep(UnsentPlace::Step { task: *task }, &step.text);
                }
                Command::ChangeStep {
                    step,
                    to: StepField::Text { value },
                    ..
                } => keep(UnsentPlace::StepText { step: *step }, value),
                Command::ChangeTask { task, to, .. } => match to {
                    TaskField::Title { value } => keep(UnsentPlace::Title { task: *task }, value),
                    TaskField::Description { value } => {
                        keep(UnsentPlace::Description { task: *task }, value);
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        texts
    }
}

fn keep_task(task: &wire::NewTask, keep: &mut impl FnMut(UnsentPlace, &String)) {
    let project = task.project;
    keep(UnsentPlace::NewTask { project }, &task.title);
    let id = task.id;
    keep(UnsentPlace::Description { task: id }, &task.description);
    for step in &task.details.steps {
        keep(UnsentPlace::Step { task: id }, &step.text);
    }
}

/// The conversation that a command is about, if it is not the one it makes.
pub(super) fn chat_of(command: &mut Command) -> Option<&mut ConversationId> {
    match command {
        Command::SendMessage(message) => Some(&mut message.conversation),
        Command::Schedule(new) => Some(&mut new.message.conversation),
        Command::PlanMeeting(new) => Some(&mut new.conversation),
        Command::AskApproval(new) => new.card.as_mut().map(|it| &mut it.conversation),
        Command::SetDraft {
            place: DraftPlace::Conversation { id },
            ..
        }
        | Command::DropWords {
            place: DraftPlace::Conversation { id },
            ..
        }
        | Command::SaveView(wire::SavedView {
            place: wire::ViewPlace::Channel { id },
            ..
        })
        | Command::CreateDoc {
            home: wire::DocHome::Channel { conversation: id },
            ..
        } => Some(id),
        Command::SetStar { conversation, .. }
        | Command::PutInSection { conversation, .. }
        | Command::SetAttention { conversation, .. }
        | Command::MarkRead { conversation, .. }
        | Command::MarkUnread { conversation, .. }
        | Command::ChangeChannel { conversation, .. }
        | Command::SetManager { conversation, .. }
        | Command::AddToChannel { conversation, .. }
        | Command::RemoveFromChannel { conversation, .. } => Some(conversation),
        _ => None,
    }
}

/// What holds up the entries behind it that depend on it, and no others.
#[derive(Default)]
struct Held {
    is_any: bool,
    /// Somebody speaks in these.
    chats: HashSet<ConversationId>,
    /// These are made.
    made: HashSet<ConversationId>,
    messages: HashSet<MessageId>,
    emoji: HashSet<wire::EmojiId>,
    has_tasks: bool,
    /// Somebody says something about these tasks, or puts files on them.
    talked_about: HashSet<TaskId>,
    comments: HashSet<CommentId>,
    files: HashSet<wire::FileId>,
    drafts: HashSet<DraftPlace>,
    approvals: HashSet<ApprovalId>,
    rows: HashSet<Row>,
    /// The same kinds of everything else keep their order.
    others: Vec<std::mem::Discriminant<Command>>,
}

/// Commands that keep their order among each other.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Row {
    /// What someone sets up for themselves.
    Setup,
    Docs,
    Goals,
    Rules,
}

fn row_of(command: &Command) -> Option<Row> {
    if is_for_docs(command) {
        Some(Row::Docs)
    } else if own_needs(command) == Some(Capability::Goals) {
        Some(Row::Goals)
    } else if own_needs(command) == Some(Capability::Automation) {
        Some(Row::Rules)
    } else {
        is_setup(command).then_some(Row::Setup)
    }
}

/// The request for approval that a command is about or makes.
fn approval_of(command: &Command) -> Option<ApprovalId> {
    match command {
        Command::AskApproval(new) => Some(new.id),
        Command::AnswerApproval { approval, .. }
        | Command::TakeBackAnswer { approval }
        | Command::WithdrawApproval { approval, .. }
        | Command::DeleteApproval { approval } => Some(*approval),
        _ => None,
    }
}

/// The emoji that a command is about.
fn emoji_of(command: &Command) -> Option<wire::EmojiId> {
    match command {
        Command::AddEmoji { id, .. }
        | Command::DeleteEmoji { emoji: id }
        | Command::RestoreEmoji { emoji: id }
        | Command::React {
            emoji: wire::Emoji::Custom { id },
            ..
        } => Some(*id),
        _ => None,
    }
}

/// The task that a command says something about without changing the plan. Such
/// a command can wait for its files while the work goes on.
fn talk_of(command: &Command) -> Option<TaskId> {
    match command {
        Command::AddComment(new) => Some(new.task),
        Command::AddTaskFiles { task, .. }
        | Command::RemoveTaskFile { task, .. }
        | Command::RestoreTaskFile { task, .. } => Some(*task),
        _ => None,
    }
}

/// The comments that a command is about.
fn comments_of(command: &Command) -> [Option<CommentId>; 2] {
    match command {
        Command::AddComment(new) => [Some(new.id), new.answers],
        Command::EditComment { comment, .. }
        | Command::DeleteComment { comment }
        | Command::RestoreComment { comment }
        | Command::ReactToComment { comment, .. } => [Some(*comment), None],
        _ => [None, None],
    }
}

fn is_for_tasks(command: &Command) -> bool {
    matches!(
        command,
        Command::CreateTask(_)
            | Command::ChangeTask { .. }
            | Command::PlaceTask { .. }
            | Command::DeleteTask { .. }
            | Command::RestoreTask { .. }
    ) || work_needs(command).is_some()
}

/// Whether it is about what a member sets up for themselves.
fn is_setup(command: &Command) -> bool {
    let needed = own_needs(command);
    needed.is_some_and(|it| {
        let own = [
            Capability::OwnSidebar,
            Capability::SavedViews,
            Capability::Quiet,
        ];
        own.contains(&it)
    })
}

pub(super) fn is_for_docs(command: &Command) -> bool {
    own_needs(command) == Some(Capability::Documents)
}

fn shares_doc(command: &Command) -> bool {
    matches!(command, Command::SendMessage(message) if message.shares_doc.is_some())
}

fn draft_of(command: &Command) -> Option<DraftPlace> {
    match command {
        Command::SetDraft { place, .. } | Command::DropWords { place, .. } => Some(*place),
        _ => None,
    }
}

/// The conversations that a command only names, besides the one it is about.
fn named_chats(command: &Command) -> Vec<ConversationId> {
    match command {
        Command::OrderRows { rows } => rows.clone(),
        Command::TakeOver(kept) => {
            let choices = kept.choices.iter().map(|it| it.conversation);
            choices.chain(kept.settings.rows.iter().copied()).collect()
        }
        Command::CreateDoc {
            home: wire::DocHome::Channel { conversation },
            ..
        } => vec![*conversation],
        _ => rules::chats_in(command),
    }
}

/// Whether it needs a project or a task that may not be there yet.
fn is_beside_tasks(command: &Command) -> bool {
    let has_guess = matches!(
        command,
        Command::WriteDoc { guessed, .. } if !guessed.is_empty()
    );
    has_guess
        || matches!(
            command,
            Command::SetDraft {
                place: DraftPlace::Task { .. },
                ..
            } | Command::SaveView(wire::SavedView {
                place: wire::ViewPlace::Project { .. },
                ..
            }) | Command::CreateDoc {
                home: wire::DocHome::Project { .. },
                ..
            } | Command::CreateGoal { .. }
                | Command::ChangeGoal { .. }
                | Command::LinkGoalTask { .. }
                | Command::CreateRule { .. }
                | Command::ChangeRule { .. }
                | Command::TakeOver(_)
        )
}

fn shares_task(command: &Command) -> bool {
    match command {
        Command::SendMessage(message) => message.shares.is_some(),
        Command::AskApproval(new) => new.task.is_some(),
        _ => false,
    }
}

/// The conversation that a command is about or makes.
fn any_chat_of(command: &Command) -> Option<ConversationId> {
    match command {
        Command::CreateChannel(new) => Some(new.id),
        Command::SendMessage(message) => Some(message.conversation),
        Command::Schedule(new) => Some(new.message.conversation),
        Command::PlanMeeting(new) => Some(new.conversation),
        Command::AskApproval(new) => new.card.map(|it| it.conversation),
        Command::StartChat { id, .. }
        | Command::SetDraft {
            place: DraftPlace::Conversation { id },
            ..
        }
        | Command::SaveView(wire::SavedView {
            place: wire::ViewPlace::Channel { id },
            ..
        }) => Some(*id),
        Command::SetStar { conversation, .. }
        | Command::PutInSection { conversation, .. }
        | Command::SetAttention { conversation, .. }
        | Command::MarkRead { conversation, .. }
        | Command::MarkUnread { conversation, .. }
        | Command::ChangeChannel { conversation, .. }
        | Command::SetManager { conversation, .. }
        | Command::AddToChannel { conversation, .. }
        | Command::RemoveFromChannel { conversation, .. } => Some(*conversation),
        _ => None,
    }
}

impl Held {
    fn stops(&self, command: &Command) -> bool {
        if !self.is_any {
            return false;
        }
        let chat = any_chat_of(command);
        let mut messages = messages_of(command).into_iter().flatten();
        let is_apart = is_mark(command) || own_needs(command).is_some();
        // That someone has read something waits for no message.
        chat.is_some_and(|it| self.made.contains(&it) || !is_apart && self.chats.contains(&it))
            || !self.made.is_empty() && named_chats(command).iter().any(|it| self.made.contains(it))
            || row_of(command).is_some_and(|it| self.rows.contains(&it))
            || shares_doc(command) && self.rows.contains(&Row::Docs)
            || draft_of(command).is_some_and(|it| self.drafts.contains(&it))
            || messages.any(|it| self.messages.contains(&it))
            || emoji_of(command).is_some_and(|it| self.emoji.contains(&it))
            || approval_of(command).is_some_and(|it| self.approvals.contains(&it))
            || self.has_tasks
                && (is_for_tasks(command) || shares_task(command) || is_beside_tasks(command))
            || self.stops_talk(command)
            || self.others.contains(&std::mem::discriminant(command))
    }

    /// What waits for files of a task holds up only what needs them, and what
    /// takes the task away.
    fn stops_talk(&self, command: &Command) -> bool {
        let task = match command {
            Command::DeleteTask { task } | Command::MoveTask { task, .. } => Some(*task),
            command => talk_of(command),
        };
        let mut comments = comments_of(command).into_iter().flatten();
        task.is_some_and(|it| self.talked_about.contains(&it))
            || comments.any(|it| self.comments.contains(&it))
            || !self.files.is_empty() && files_of(command).iter().any(|it| self.files.contains(it))
    }

    fn add(&mut self, command: &Command) {
        self.is_any = true;
        self.messages
            .extend(messages_of(command).into_iter().flatten());
        self.emoji.extend(emoji_of(command));
        self.approvals.extend(approval_of(command));
        let comments = comments_of(command);
        self.comments.extend(comments.into_iter().flatten());
        self.talked_about.extend(talk_of(command));
        self.files.extend(files_of(command));
        let is_talk = talk_of(command).is_some() || comments != [None, None];
        self.has_tasks |= is_for_tasks(command) && !is_talk;
        self.drafts.extend(draft_of(command));
        self.rows.extend(row_of(command));
        match command {
            Command::SendMessage(message) => {
                self.messages.insert(message.id);
                self.chats.insert(message.conversation);
            }
            // Nothing that is said now waits for it.
            Command::Schedule(new) => _ = self.messages.insert(new.message.id),
            Command::PlanMeeting(new) => _ = self.messages.insert(new.id),
            Command::AskApproval(new) => self.messages.extend(new.card.map(|it| it.id)),
            _ if draft_of(command).is_some() || row_of(command).is_some() => {}
            _ if approval_of(command).is_some() => {}
            Command::CreateChannel(_) | Command::StartChat { .. } => {
                self.made.extend(any_chat_of(command));
            }
            _ if is_mark(command) => {}
            _ => match any_chat_of(command) {
                Some(chat) => _ = self.chats.insert(chat),
                None if messages_of(command) == [None, None] && !is_for_tasks(command) => {
                    self.others.push(std::mem::discriminant(command));
                }
                None => {}
            },
        }
    }
}

/// The first entry that can go to the server, by its place. One whose files are
/// not there yet lets everything pass that does not depend on it.
pub(super) fn first_ready(queue: &[Entry], is_ready: impl Fn(&Entry) -> bool) -> Option<usize> {
    let mut held = Held::default();
    for (ix, entry) in queue.iter().enumerate() {
        if entry.progress != Progress::Waiting {
            continue;
        }
        let commands = &entry.batch.commands;
        if is_ready(entry) && !commands.iter().any(|it| held.stops(it)) {
            return Some(ix);
        }
        for command in commands {
            held.add(command);
        }
    }
    None
}

/// The messages that a command is about, without the one it sends.
pub(super) fn messages_of(command: &Command) -> [Option<MessageId>; 2] {
    match command {
        Command::SendMessage(message) => [message.thread, message.forwards],
        Command::Schedule(new) => [new.message.thread, None],
        Command::AskApproval(new) => [new.card.and_then(|it| it.thread), None],
        Command::SetDraft {
            place: DraftPlace::Thread { id },
            ..
        } => [Some(*id), None],
        Command::EditScheduled { message, .. }
        | Command::MoveScheduled { message, .. }
        | Command::SendScheduled { message }
        | Command::DeleteScheduled { message }
        | Command::RestoreScheduled { message }
        | Command::ChangeMeeting {
            meeting: message, ..
        }
        | Command::CancelMeeting { meeting: message }
        | Command::RestoreMeeting { meeting: message }
        | Command::EditMessage { message, .. }
        | Command::DeleteMessage { message }
        | Command::RestoreMessage { message }
        | Command::RemoveFile { message, .. }
        | Command::RestoreFile { message, .. }
        | Command::React { message, .. }
        | Command::LinkMessage { message, .. }
        | Command::PinMessage { message }
        | Command::UnpinMessage { message }
        | Command::SaveMessage { message }
        | Command::UnsaveMessage { message } => [Some(*message), None],
        Command::MarkThreadRead { thread, .. } | Command::FollowThread { thread, .. } => {
            [Some(*thread), None]
        }
        _ => [None, None],
    }
}

/// The row that a message is sent to.
pub(super) fn lane_of(command: &Command) -> Option<wire::Lane> {
    match command {
        Command::SendMessage(message) => Some(wire::Lane {
            conversation: message.conversation,
            thread: message.thread,
        }),
        Command::AskApproval(new) => new.card.map(|it| wire::Lane {
            conversation: it.conversation,
            thread: it.thread,
        }),
        _ => None,
    }
}

/// Takes a refused entry out together with every later one that is about
/// something it made. None of those ever left this computer, so what only
/// stands next to such a task gets the place above it instead. Returns the
/// removed ones and marks the changed ones with `revision`.
pub(super) fn take_out(queue: &mut Vec<Entry>, ix: usize, revision: u64) -> Vec<Entry> {
    let mut work = Work::default();
    let mut messages = HashSet::new();
    let mut chats = HashSet::new();
    let mut emoji = HashSet::new();
    let mut removed = Vec::new();
    let later = queue.split_off(ix);
    for mut entry in later {
        let is_about = |command: &mut Command| {
            let mut about = messages_of(command).into_iter().flatten();
            about.any(|message| messages.contains(&message))
                || emoji_of(command).is_some_and(|it| emoji.contains(&it))
                || chat_of(command).is_some_and(|chat| chats.contains(chat))
                || rules::chats_in(command).iter().any(|it| chats.contains(it))
                || work.is_needed_by(command)
        };
        if removed.is_empty() || entry.batch.commands.iter_mut().any(is_about) {
            for command in &entry.batch.commands {
                match command {
                    Command::SendMessage(message) => _ = messages.insert(message.id),
                    Command::Schedule(new) => _ = messages.insert(new.message.id),
                    Command::PlanMeeting(new) => _ = messages.insert(new.id),
                    Command::SendScheduled { message } => _ = messages.insert(*message),
                    Command::CreateChannel(new) => _ = chats.insert(new.id),
                    Command::StartChat { id, .. } => _ = chats.insert(*id),
                    Command::AddEmoji { id, .. } => _ = emoji.insert(*id),
                    Command::AskApproval(new) => {
                        messages.extend(new.card.map(|it| it.id));
                        work.add(command);
                    }
                    command => work.add(command),
                }
            }
            removed.push(entry);
            continue;
        }
        if work.leave_out(&mut entry.batch.commands) {
            entry.since = revision;
        }
        if !entry.batch.commands.is_empty() {
            queue.push(entry);
        }
    }
    removed
}

/// Every change of a field of a task, in order.
pub(super) fn changes(queue: &[Entry]) -> impl Iterator<Item = (TaskId, &TaskField)> {
    let commands = queue.iter().flat_map(|entry| &entry.batch.commands);
    commands.filter_map(|command| match command {
        Command::ChangeTask { task, to, .. } => Some((*task, to)),
        _ => None,
    })
}

/// Every change of something else that has one value, in order.
pub(super) fn facts(queue: &[Entry]) -> impl Iterator<Item = Fact> {
    let commands = queue.iter().flat_map(|entry| &entry.batch.commands);
    commands.filter_map(|command| Fact::of(command).map(|(to, _)| to))
}

/// The places of those that the server may have seen without an answer: the
/// first one, the first that passed those with files, and all that left before
/// the history of the server became another one.
pub(super) fn maybe_out(queue: &[Entry]) -> Vec<usize> {
    let mut waiting = queue.iter();
    let first = waiting.position(|it| it.progress == Progress::Waiting);
    let left = queue.iter().enumerate().filter(|(_, it)| it.has_left);
    let left = left.map(|(ix, _)| ix);
    let ready = first_ready(queue, |it| it.files.is_empty());
    left.chain(first).chain(ready).collect()
}

/// Lets whatever goes back to `old` in the queue go back to `new`, and marks it
/// with `revision`. Returns whether anything does. A batch that may have left
/// already stays as it is.
///
/// Only a change on top of another one in the queue can mean `old` that way.
/// The first one knew it from the server, so if it takes something back, the
/// server has to see that someone else was faster.
pub(super) fn rebase(
    queue: &mut [Entry],
    id: TaskId,
    old: &TaskField,
    new: &TaskField,
    revision: u64,
) -> bool {
    let out = maybe_out(queue);
    let (mut is_any, mut is_on_top) = (false, false);
    for (ix, entry) in queue.iter_mut().enumerate() {
        let may_change = !out.contains(&ix) && entry.progress == Progress::Waiting;
        for command in &mut entry.batch.commands {
            let Command::ChangeTask { task, to, only_if } = command else {
                continue;
            };
            if *task != id || !to.is_same_field(old) {
                continue;
            }
            let is_first = !std::mem::replace(&mut is_on_top, true);
            let Some(only_if) = only_if.as_mut().filter(|_| may_change && !is_first) else {
                continue;
            };
            for value in [to, only_if] {
                if value == old {
                    value.clone_from(new);
                    entry.since = revision;
                    is_any = true;
                }
            }
        }
    }
    is_any
}

/// The same as [`rebase`].
pub(super) fn rebase_fact(queue: &mut [Entry], old: &Fact, new: &Fact, revision: u64) -> bool {
    let out = maybe_out(queue);
    let (mut is_any, mut is_on_top) = (false, false);
    for (ix, entry) in queue.iter_mut().enumerate() {
        let may_change = !out.contains(&ix) && entry.progress == Progress::Waiting;
        for command in &mut entry.batch.commands {
            let Some((to, only_if)) = Fact::of(command).filter(|it| it.0.is_same_thing(old)) else {
                continue;
            };
            let is_first = !std::mem::replace(&mut is_on_top, true);
            let Some(only_if) = only_if.filter(|_| may_change && !is_first) else {
                continue;
            };
            if to != *old && only_if != *old {
                continue;
            }
            let turned = |it: Fact| if it == *old { new.clone() } else { it };
            *command = turned(to).into_command(Some(turned(only_if)));
            entry.since = revision;
            is_any = true;
        }
    }
    is_any
}

/// Leaves room for the ID and the brackets.
pub(super) const MOST_BYTES: usize = limits::BATCH_BYTES - 1024;

/// Cuts commands into pieces that the server takes, in the same order.
pub(super) fn pieces(commands: Vec<Command>) -> Vec<Vec<Command>> {
    let mut pieces: Vec<Vec<Command>> = Vec::new();
    let mut bytes = 0;
    for command in commands {
        // Nothing here can fail to become JSON, but then it goes alone.
        let size = serde_json::to_vec(&command).map_or(MOST_BYTES, |it| it.len() + 1);
        // Many tasks at once go alone, so that nothing else is refused with
        // them.
        let is_many = |it: &Command| matches!(it, Command::CreateTasks { .. });
        let has_room = |piece: &&mut Vec<_>| {
            piece.len() < limits::BATCH_COMMANDS
                && bytes + size <= MOST_BYTES
                && !is_many(&command)
                && !piece.iter().any(is_many)
        };
        if let Some(piece) = pieces.last_mut().filter(has_room) {
            bytes += size;
            piece.push(command);
        } else {
            bytes = size;
            pieces.push(vec![command]);
        }
    }
    pieces
}

/// The IDs of batches. They begin at random bits from the system that no other
/// start of any device has, and count on from there.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Names(pub u128);

impl Names {
    pub fn next(&mut self) -> CommandId {
        self.0 = self.0.wrapping_add(1);
        CommandId::from_bytes(self.0.to_be_bytes())
    }
}
