//! What messages and tasks have to do with each other.

use crate::codec::stored;
use std::{cmp::Reverse, collections::HashSet, sync::Arc};

use crate::{
    Conversation, ConversationId, Destination, Message, MessageId, MessagePath, ProjectId, Query,
    Task, TaskId, TaskStatus, Workspace,
};

/// What a shared task is called. The message still says it after the task is
/// gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedTask {
    pub key: Arc<str>,
    pub title: Arc<str>,
}

impl SharedTask {
    /// One in a project out of sight, of which this device knows nothing.
    pub(crate) fn unseen() -> Self {
        Self {
            key: "".into(),
            title: "".into(),
        }
    }

    pub fn is_unseen(&self) -> bool {
        self.key.is_empty()
    }

    pub(crate) fn of(task: &Task) -> Arc<Self> {
        Arc::new(Self {
            key: task.key.clone(),
            title: task.title.clone(),
        })
    }
}

/// A task that a message was made about.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Claim {
    chat: ConversationId,
    message: MessageId,
    task: TaskId,
    /// The task whose detachment ended this claim. It keeps its place, so
    /// undoing that restores the order.
    ended_by: Option<TaskId>,
}

impl Claim {
    fn is_of(&self, chat: ConversationId, message: MessageId) -> bool {
        (self.chat, self.message) == (chat, message)
    }
}

impl Message {
    /// Whether it was sent for the sake of its card.
    pub fn brings_card(&self) -> bool {
        self.shared.is_some() || self.doc.is_some() || self.asked.is_some()
    }

    /// Whether it can be about a task. It holds one at most, and one that was
    /// sent to show a task stays about that task.
    pub fn is_free_for_task(&self) -> bool {
        self.task.is_none() && !self.brings_card() && self.is_said()
    }
}

/// Every message of a conversation, each followed by its replies.
fn with_replies(chat: &Conversation) -> impl Iterator<Item = (MessagePath, &Message)> {
    chat.messages.iter().flat_map(|message| {
        let replies = message.replies.iter().map(|reply| {
            let path = MessagePath {
                chat: chat.id,
                parent: Some(message.id),
                id: reply.id,
            };
            (path, reply)
        });
        let path = MessagePath::in_chat(chat.id, message.id);
        std::iter::once((path, message)).chain(replies)
    })
}

impl Workspace {
    /// Makes a message about a task that exists already. Several messages can
    /// be about the same task.
    pub fn link_task(&mut self, chat: ConversationId, id: MessageId, task: TaskId) -> bool {
        if self.task(task).is_none() || self.is_private_task(task) {
            return false;
        }
        let message = self.message_in(chat, id);
        if !message.is_some_and(|message| message.is_free_for_task()) {
            return false;
        }
        self.task_claims.retain(|claim| {
            !claim.is_of(chat, id) || claim.task != task && claim.ended_by != Some(task)
        });
        self.claim(chat, id, task);
        self.settle(chat, id);
        true
    }

    /// Takes a message off a task because someone asked for it. Older tasks do
    /// not take its place, so the message is about nothing.
    pub fn unlink_task(&mut self, chat: ConversationId, id: MessageId, task: TaskId) -> bool {
        if !self.can_unlink(chat, id, task) {
            return false;
        }
        for claim in &mut self.task_claims {
            let ends = claim.task == task || self.tasks.contains_key(&claim.task);
            if claim.is_of(chat, id) && claim.ended_by.is_none() && ends {
                claim.ended_by = Some(task);
            }
        }
        self.settle(chat, id);
        true
    }

    /// Undoes [`Self::unlink_task`]. A task the message got meanwhile is newer
    /// and stays.
    pub fn relink_task(&mut self, chat: ConversationId, id: MessageId, task: TaskId) {
        self.note_task(chat, id);
        for claim in &mut self.task_claims {
            if claim.is_of(chat, id) && claim.ended_by == Some(task) {
                claim.ended_by = None;
            }
        }
        self.settle(chat, id);
    }

    /// Undoes [`Self::link_task`]. The message is about what it was before,
    /// even if that was deleted and came back in the meantime.
    pub fn undo_link(&mut self, chat: ConversationId, id: MessageId, task: TaskId) -> bool {
        if !self.can_unlink(chat, id, task) {
            return false;
        }
        self.task_claims
            .retain(|claim| !claim.is_of(chat, id) || claim.task != task);
        self.settle(chat, id);
        true
    }

    /// A message that shares a task stays about it.
    fn can_unlink(&mut self, chat: ConversationId, id: MessageId, task: TaskId) -> bool {
        self.note_task(chat, id);
        let message = self.message_in(chat, id);
        let is_share = message.is_some_and(|message| message.shared.is_some());
        !is_share && self.claims_of(chat, id).any(|other| other == task)
    }

    /// Sends a task to others, with a few own words if there are any.
    pub fn share_task(&mut self, id: TaskId, to: Destination, note: &str) -> Option<MessagePath> {
        let task = self.task(id).filter(|_| !self.is_private_task(id));
        let shared = SharedTask::of(task?);
        self.bring(to, note, |message| {
            message.task = Some(id);
            message.shared = Some(shared);
        })
    }

    /// Messages about a task that the current member may read, oldest first.
    pub fn messages_about(&self, id: TaskId) -> Vec<(MessagePath, &Message)> {
        let mut found: Vec<_> = if self.is_on_server() {
            self.far_messages_about(id)
        } else {
            let all = self.visible_conversations().flat_map(with_replies);
            all.filter(|(_, message)| message.task == Some(id))
                .collect()
        };
        found.sort_by_key(|(_, message)| (message.at, message.id));
        found
    }

    /// Tasks that a message from `chat` could be about, the likeliest first.
    /// With nothing typed, that is all of them.
    pub fn tasks_for(&self, chat: ConversationId, query: &Query) -> Vec<TaskId> {
        let mut found = self.find_tasks(query, self.recent_project(chat));
        found.retain(|id| !self.is_private_task(*id));
        found
    }

    /// Tasks to choose from, the likeliest first: open ones and those of the
    /// project at hand. Nobody chooses one of an archived project.
    pub(crate) fn find_tasks(&self, query: &Query, near: Option<ProjectId>) -> Vec<TaskId> {
        if !query.is_blank() {
            let found = self.score_tasks(query, usize::MAX).into_iter();
            let found = found.map(|(task, _)| task.id);
            return found.filter(|id| self.can_change_task(*id)).collect();
        }
        let mut tasks: Vec<_> = self
            .tasks()
            .filter(|task| self.can_change_task(task.id))
            .collect();
        tasks.sort_by_key(|task| {
            let is_near = Some(task.project) == near;
            (task.status == TaskStatus::Done, Reverse(is_near))
        });
        tasks.into_iter().map(|task| task.id).collect()
    }

    /// Whether a message is or was about a task, also one that is deleted.
    pub(crate) fn is_talked_about(&self, id: TaskId) -> bool {
        self.task_claims.iter().any(|claim| claim.task == id)
            || self
                .conversations
                .iter()
                .any(|chat| with_replies(chat).any(|(_, message)| message.task == Some(id)))
    }

    /// Also finds a reply. No two messages have the same ID.
    fn message_in(&mut self, chat: ConversationId, id: MessageId) -> Option<&mut Message> {
        let path = self.locate(chat, id)?;
        self.message_mut(path)
    }

    fn claims_of(&self, chat: ConversationId, id: MessageId) -> impl Iterator<Item = TaskId> {
        self.task_claims
            .iter()
            .filter(move |claim| claim.is_of(chat, id) && claim.ended_by.is_none())
            .map(|claim| claim.task)
    }

    fn claim(&mut self, chat: ConversationId, message: MessageId, task: TaskId) {
        self.task_claims.push(Claim {
            chat,
            message,
            task,
            ended_by: None,
        });
    }

    /// Remembers what a message is about before that may change.
    pub(crate) fn note_task(&mut self, chat: ConversationId, id: MessageId) {
        let task = self.message_in(chat, id).and_then(|message| message.task);
        if let Some(task) = task
            && !self.claims_of(chat, id).any(|other| other == task)
        {
            self.claim(chat, id, task);
        }
    }

    /// Makes a message about the newest of its tasks that is there. Tasks and
    /// messages can so be deleted and returned in any order. Needs a call of
    /// [`Self::note_task`] first.
    pub(crate) fn settle(&mut self, chat: ConversationId, id: MessageId) {
        let tasks = self.claims_of(chat, id);
        let task = tasks.filter(|task| self.tasks.contains_key(task)).last();
        let shared = if let Some(task) = task {
            self.task(task).map(SharedTask::of)
        } else {
            let gone = self.claims_of(chat, id).last();
            gone.and_then(|task| self.last_names.get(&task).cloned())
        };
        let message = self.message_in(chat, id);
        if let Some(message) = message.filter(|message| !message.is_deleted) {
            message.task = task;
            if message.shared.is_some() && shared.is_some() {
                message.shared = shared;
            }
        }
    }

    /// Forgets what was claimed about messages that the server knows better.
    pub(crate) fn forget_claims(&mut self, messages: &HashSet<MessageId>) {
        if !messages.is_empty() {
            let claims = &mut self.task_claims;
            claims.retain(|claim| !messages.contains(&claim.message));
        }
    }

    /// Settles every message about a task that came, went, or changed its name.
    pub(crate) fn settle_task(&mut self, id: TaskId) {
        let mut messages: Vec<_> = self
            .conversations()
            .iter()
            .flat_map(with_replies)
            .filter(|(_, message)| message.task == Some(id))
            .map(|(path, _)| (path.chat, path.id))
            .collect();
        let claims = self.task_claims.iter().filter(|claim| claim.task == id);
        messages.extend(claims.map(|claim| (claim.chat, claim.message)));
        for (chat, message) in messages {
            self.note_task(chat, message);
            self.settle(chat, message);
        }
    }
}

stored! {
    struct SharedTask { key, title }
    struct Claim { chat, message, task, ended_by }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MessageFilter, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const DESIGN: ConversationId = ConversationId(3);

    fn tasks(workspace: &Workspace) -> [TaskId; 2] {
        let mut tasks = workspace.tasks().map(|task| task.id);
        [(); 2].map(|()| tasks.next().expect("a task"))
    }

    fn about(workspace: &Workspace, task: TaskId) -> Vec<MessageId> {
        let messages = workspace.messages_about(task).into_iter();
        messages.map(|(_, message)| message.id).collect()
    }

    fn post(workspace: &mut Workspace) -> MessageId {
        workspace.post(LAUNCH, "Rak baru").expect("it was sent")
    }

    fn share(workspace: &mut Workspace, task: TaskId, note: &str) -> MessagePath {
        let to = Destination::Conversation(DESIGN);
        workspace.share_task(task, to, note).expect("it was sent")
    }

    /// Deletes and restores something that has nothing to do with the rest.
    fn shake(workspace: &mut Workspace) {
        let path = MessagePath::in_chat(LAUNCH, post(workspace));
        let deleted = workspace.delete_message(path).expect("deleted");
        workspace.restore_message(&deleted);
    }

    fn task_of(workspace: &Workspace, message: MessageId) -> Option<TaskId> {
        workspace.message(LAUNCH, message).expect("there").task
    }

    #[test]
    fn undoing_a_link_and_a_deletion_works_in_either_order() {
        for task_returns_first in [true, false] {
            let mut workspace = mock::workspace();
            let [old, new] = tasks(&workspace);
            let message = post(&mut workspace);
            workspace.link_task(LAUNCH, message, old);
            let deleted = workspace.delete_task(old).expect("deleted");
            workspace.link_task(LAUNCH, message, new);
            if task_returns_first {
                workspace.restore_task(&deleted);
                assert_eq!(task_of(&workspace, message), Some(new));
                assert!(workspace.undo_link(LAUNCH, message, new));
            } else {
                assert!(workspace.undo_link(LAUNCH, message, new));
                workspace.restore_task(&deleted);
            }
            assert_eq!(task_of(&workspace, message), Some(old));
        }
    }

    #[test]
    fn undoing_a_detachment_waits_for_the_newer_task() {
        let mut workspace = mock::workspace();
        let [old, new] = tasks(&workspace);
        let message = post(&mut workspace);
        workspace.link_task(LAUNCH, message, old);
        workspace.unlink_task(LAUNCH, message, old);
        workspace.link_task(LAUNCH, message, new);
        workspace.relink_task(LAUNCH, message, old);
        assert_eq!(task_of(&workspace, message), Some(new));
        let deleted = workspace.delete_task(new).expect("deleted");
        assert_eq!(task_of(&workspace, message), Some(old));
        shake(&mut workspace);
        assert_eq!(task_of(&workspace, message), Some(old));
        workspace.restore_task(&deleted);
        assert_eq!(task_of(&workspace, message), Some(new));
    }

    #[test]
    fn a_shared_task_goes_by_its_newest_name() {
        let mut workspace = mock::workspace();
        let [task, _] = tasks(&workspace);
        let path = share(&mut workspace, task, "");
        let text = |workspace: &Workspace| {
            let message = workspace.message_at(path).expect("there");
            message.text().into_owned()
        };
        assert!(workspace.rename_task(task, "Zirkonium"));
        assert!(text(&workspace).ends_with(" Zirkonium"));
        let deleted = workspace.delete_message(path).expect("deleted");
        workspace.rename_task(task, "Wolfram");
        workspace.restore_message(&deleted);
        assert!(text(&workspace).ends_with(" Wolfram"));
        let deleted = workspace.delete_message(path).expect("deleted");
        workspace.rename_task(task, "Iridium");
        workspace.delete_task(task);
        workspace.restore_message(&deleted);
        assert!(text(&workspace).ends_with(" Iridium"));
    }

    #[test]
    fn an_undone_detachment_keeps_the_order_of_the_tasks() {
        // The older task returns first.
        let mut workspace = mock::workspace();
        let [old, new] = tasks(&workspace);
        let message = post(&mut workspace);
        workspace.link_task(LAUNCH, message, old);
        let deleted = workspace.delete_task(old).expect("deleted");
        workspace.link_task(LAUNCH, message, new);
        workspace.unlink_task(LAUNCH, message, new);
        workspace.restore_task(&deleted);
        workspace.relink_task(LAUNCH, message, new);
        assert_eq!(task_of(&workspace, message), Some(new));
        // Both were there when the message was detached.
        workspace.unlink_task(LAUNCH, message, new);
        assert_eq!(task_of(&workspace, message), None);
        workspace.relink_task(LAUNCH, message, new);
        workspace.delete_task(new);
        assert_eq!(task_of(&workspace, message), Some(old));

        // The newer task is gone while the older one is linked again.
        let mut workspace = mock::workspace();
        let message = post(&mut workspace);
        workspace.link_task(LAUNCH, message, old);
        workspace.unlink_task(LAUNCH, message, old);
        workspace.link_task(LAUNCH, message, new);
        let deleted = workspace.delete_task(new).expect("deleted");
        workspace.relink_task(LAUNCH, message, old);
        workspace.restore_task(&deleted);
        assert_eq!(task_of(&workspace, message), Some(new));
    }

    enum Undo {
        Link(MessageId, TaskId),
        Detach(MessageId, TaskId),
        Task(Box<crate::DeletedTask>),
        Message(Box<crate::DeletedMessage>),
    }

    /// Does one thing at random and tells how to undo it.
    fn act(
        workspace: &mut Workspace,
        messages: &[MessageId],
        touched: &mut Vec<MessageId>,
        mut random: impl FnMut(usize) -> usize,
    ) -> Option<Undo> {
        let id = messages[random(messages.len())];
        let tasks: Vec<_> = workspace.tasks().map(|task| task.id).take(3).collect();
        let task = *tasks.get(random(3))?;
        match random(4) {
            0 => return Some(Undo::Task(Box::new(workspace.delete_task(task)?))),
            1 => {
                let path = MessagePath::in_chat(LAUNCH, id);
                let deleted = workspace.delete_message(path)?;
                return Some(Undo::Message(Box::new(deleted)));
            }
            // A newer notification would take the place of the first.
            _ if touched.contains(&id) => return None,
            _ => {}
        }
        let current = workspace.message(LAUNCH, id)?.task;
        let undo = match current {
            Some(current) => {
                assert!(workspace.unlink_task(LAUNCH, id, current));
                assert_eq!(task_of(workspace, id), None);
                Undo::Detach(id, current)
            }
            None if workspace.link_task(LAUNCH, id, task) => Undo::Link(id, task),
            None => return None,
        };
        touched.push(id);
        Some(undo)
    }

    #[test]
    fn undoing_everything_in_any_order_leads_back_to_the_start() {
        for seed in 0..60_u64 {
            let mut state = seed;
            let mut random = |below: usize| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                usize::try_from(state >> 33).expect("31 bits") % below
            };
            let mut workspace = mock::workspace();
            let [first, second] = tasks(&workspace);
            let messages = [(); 3].map(|()| post(&mut workspace));
            workspace.link_task(LAUNCH, messages[0], first);
            workspace.link_task(LAUNCH, messages[1], second);
            let start = messages.map(|id| task_of(&workspace, id));

            let (mut undos, mut touched) = (Vec::new(), Vec::new());
            for _ in 0..12 {
                undos.extend(act(&mut workspace, &messages, &mut touched, &mut random));
            }
            while !undos.is_empty() {
                match undos.swap_remove(random(undos.len())) {
                    Undo::Link(id, task) => {
                        workspace.undo_link(LAUNCH, id, task);
                    }
                    Undo::Detach(id, task) => workspace.relink_task(LAUNCH, id, task),
                    Undo::Task(deleted) => assert!(workspace.restore_task(&deleted)),
                    Undo::Message(deleted) => assert!(workspace.restore_message(&deleted)),
                }
                let mut shown = workspace
                    .conversations()
                    .iter()
                    .flat_map(|chat| &chat.messages);
                assert!(shown.all(|item| item.task.is_none_or(|id| workspace.task(id).is_some())));
            }
            assert_eq!(
                messages.map(|id| task_of(&workspace, id)),
                start,
                "seed {seed}"
            );
        }
    }

    #[test]
    fn several_messages_can_be_about_one_task() {
        let mut workspace = mock::workspace();
        let [task, other] = tasks(&workspace);
        let before = about(&workspace, task);
        let (first, second) = (post(&mut workspace), post(&mut workspace));
        assert!(workspace.link_task(LAUNCH, first, task));
        assert!(workspace.link_task(LAUNCH, second, task));
        assert!(!workspace.link_task(LAUNCH, second, other));
        let now = about(&workspace, task);
        assert_eq!(now[before.len()..], [first, second]);

        assert!(!workspace.unlink_task(LAUNCH, first, other));
        assert!(workspace.unlink_task(LAUNCH, first, task));
        assert!(!workspace.unlink_task(LAUNCH, first, task));
        assert!(workspace.link_task(LAUNCH, first, other));
    }

    #[test]
    fn a_link_taken_away_while_its_task_is_gone_stays_away() {
        let mut workspace = mock::workspace();
        let [task, _] = tasks(&workspace);
        let message = post(&mut workspace);
        workspace.link_task(LAUNCH, message, task);
        let deleted = workspace.delete_task(task).expect("deleted");
        assert!(workspace.unlink_task(LAUNCH, message, task));
        workspace.restore_task(&deleted);
        assert!(!about(&workspace, task).contains(&message));
    }

    #[test]
    fn a_link_returns_with_its_task() {
        let mut workspace = mock::workspace();
        let [task, _] = tasks(&workspace);
        let message = post(&mut workspace);
        workspace.link_task(LAUNCH, message, task);
        workspace.unlink_task(LAUNCH, message, task);
        let deleted = workspace.delete_task(task).expect("deleted");
        workspace.relink_task(LAUNCH, message, task);
        assert_eq!(about(&workspace, task), []);
        workspace.restore_task(&deleted);
        assert!(about(&workspace, task).contains(&message));
    }

    #[test]
    fn an_older_link_does_not_return_unasked() {
        let mut workspace = mock::workspace();
        let [old, new] = tasks(&workspace);
        let message = post(&mut workspace);
        workspace.link_task(LAUNCH, message, old);
        let deleted = workspace.delete_task(old).expect("deleted");
        workspace.link_task(LAUNCH, message, new);
        workspace.restore_task(&deleted);
        workspace.unlink_task(LAUNCH, message, new);
        shake(&mut workspace);
        assert!(!about(&workspace, old).contains(&message));
        workspace.relink_task(LAUNCH, message, new);
        assert!(about(&workspace, new).contains(&message));
    }

    #[test]
    fn a_shared_task_says_what_it_was_after_it_is_gone() {
        let mut workspace = mock::workspace();
        let [task, other] = tasks(&workspace);
        let title = workspace.task(task).expect("a task").title.clone();
        let path = share(&mut workspace, task, " ");
        let message = |workspace: &Workspace| workspace.message_at(path).cloned().expect("there");
        assert!(message(&workspace).body.is_empty());
        assert!(about(&workspace, task).contains(&path.id));

        let deleted = workspace.delete_task(task).expect("deleted");
        assert!(message(&workspace).text().contains(&*title));
        assert!(!workspace.link_task(path.chat, path.id, other));
        workspace.restore_task(&deleted);
        assert_eq!(message(&workspace).task, Some(task));
        assert!(!workspace.unlink_task(path.chat, path.id, task));
    }

    #[test]
    fn a_shared_task_can_be_found_and_passed_on() {
        let mut workspace = mock::workspace();
        let [task, _] = tasks(&workspace);
        let key = workspace.task(task).expect("a task").key.clone();
        let path = share(&mut workspace, task, "Lihat ini");
        let filter = MessageFilter {
            place: Some(DESIGN),
            ..MessageFilter::default()
        };
        let found = workspace.find_messages(&Query::new(&key), filter);
        assert_eq!(found, [path]);
        let quote = workspace.quote_of(path).expect("it can be read");
        assert!(quote.body.starts_with("Lihat ini\n") && quote.body.contains(&*key));
        assert!(workspace.edit_message(path, ""));
    }

    #[test]
    fn sharing_does_not_change_the_usual_project() {
        let mut workspace = mock::workspace();
        let before = workspace.recent_project(LAUNCH);
        assert!(before.is_some());
        let mut tasks = workspace.tasks();
        let foreign = tasks.find(|task| Some(task.project) != before);
        let foreign = foreign.map(|task| task.id).expect("another project");
        drop(tasks);
        let to = Destination::Conversation(LAUNCH);
        workspace.share_task(foreign, to, "").expect("sent");
        assert_eq!(workspace.recent_project(LAUNCH), before);
    }

    #[test]
    fn the_likeliest_tasks_come_first() {
        let workspace = mock::workspace();
        let all = workspace.tasks_for(LAUNCH, &Query::new(""));
        // A conversation cannot be about a private task.
        let public = workspace
            .tasks()
            .filter(|task| !workspace.is_private(task.project));
        assert_eq!(all.len(), public.count());
        let first = workspace.task(all[0]).expect("a task");
        assert_eq!(Some(first.project), workspace.recent_project(LAUNCH));
        assert_ne!(first.status, TaskStatus::Done);
        let last = all.last().and_then(|id| workspace.task(*id));
        assert_eq!(last.expect("a task").status, TaskStatus::Done);
        let found = workspace.tasks_for(LAUNCH, &Query::new("pg214"));
        assert_eq!(found, [TaskId(214)]);
        assert_eq!(workspace.tasks_for(LAUNCH, &Query::new("?")), []);
    }
}
