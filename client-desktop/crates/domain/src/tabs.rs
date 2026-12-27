//! What a channel holds besides its messages: the project it works on, and
//! which side of it the current member looks at.

use inupm_protocol::Capability;

use crate::codec::stored;
use crate::{Conversation, ConversationId, ProjectId, TaskId, Workspace};

/// The sides of a channel. Other conversations have the first two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChatTab {
    #[default]
    Messages,
    Files,
    Docs,
    Tasks,
}

impl ChatTab {
    pub const ALL: [Self; 4] = [Self::Messages, Self::Files, Self::Docs, Self::Tasks];

    /// The ones that a conversation has.
    pub fn of(chat: &Conversation, data: &Workspace) -> impl Iterator<Item = Self> + use<> {
        let count = if chat.is_channel() { 4 } else { 2 };
        let offered = Self::ALL.map(|tab| {
            let needed = match tab {
                Self::Messages => Capability::Messages,
                Self::Files => Capability::Files,
                Self::Docs => Capability::Documents,
                // Shows what the messages here are about.
                Self::Tasks => Capability::TaskLinks,
            };
            data.offers(needed).then_some(tab)
        });
        offered.into_iter().take(count).flatten()
    }
}

impl Workspace {
    /// The side of a conversation that was open last.
    pub fn chat_tab(&self, id: ConversationId) -> ChatTab {
        self.conversation(id).map_or_default(|chat| chat.mine.tab)
    }

    pub fn set_chat_tab(&mut self, id: ConversationId, tab: ChatTab) -> bool {
        let chat = self.conversation(id);
        let is_there = chat.is_some_and(|chat| ChatTab::of(chat, self).any(|it| it == tab));
        let Some(chat) = self.conversation_mut(id).filter(|_| is_there) else {
            return false;
        };
        std::mem::replace(&mut chat.mine.tab, tab) != tab
    }

    /// The project that a channel works on. An archived one counts again once it
    /// is restored.
    pub fn channel_project(&self, id: ConversationId) -> Option<ProjectId> {
        let project = self.conversation(id)?.project?;
        self.is_project_open(project).then_some(project)
    }

    /// Channels of a project that the current member may read.
    pub fn channels_of(&self, project: ProjectId) -> impl Iterator<Item = &Conversation> {
        let chats = self.visible_conversations();
        chats.filter(move |chat| chat.project == Some(project) && !chat.is_archived)
    }

    /// Tasks that a channel is about: those of its project, and those that its
    /// messages speak of.
    pub fn is_task_of_channel(&self, id: ConversationId, task: TaskId) -> bool {
        self.tasks_of_channel(id).contains(&task)
    }

    pub fn tasks_of_channel(&self, id: ConversationId) -> Vec<TaskId> {
        let Some(chat) = self.conversation(id).filter(|chat| self.can_see(chat)) else {
            return Vec::new();
        };
        let messages = chat.messages.iter();
        let messages = messages.flat_map(|it| std::iter::once(it).chain(&it.replies));
        let mut spoken_of: std::collections::HashSet<_> =
            messages.filter_map(|message| message.task).collect();
        // A server knows of those that are not here.
        let told = self.windows.sheets.tasks_in.get(&id);
        spoken_of.extend(told.into_iter().flatten());
        let project = self.channel_project(id);
        let tasks = self.tasks().filter(|task| {
            (Some(task.project) == project || spoken_of.contains(&task.id))
                && !self.is_private(task.project)
        });
        tasks.map(|task| task.id).collect()
    }
}

stored! {
    enum ChatTab { Messages, Files, Docs, Tasks }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const LAUNCH: ConversationId = ConversationId(1);
    const FINANCE: ConversationId = ConversationId(4);
    const RANI: ConversationId = ConversationId(102);

    #[test]
    fn every_conversation_remembers_its_own_side() {
        let mut data = mock::workspace();
        assert!(data.set_chat_tab(LAUNCH, ChatTab::Docs));
        assert!(!data.set_chat_tab(LAUNCH, ChatTab::Docs));
        assert_eq!(data.chat_tab(LAUNCH), ChatTab::Docs);
        assert_eq!(data.chat_tab(FINANCE), ChatTab::Messages);
        assert!(!data.set_chat_tab(RANI, ChatTab::Tasks));
        assert!(data.set_chat_tab(RANI, ChatTab::Files));
    }

    #[test]
    fn a_channel_shows_its_project_and_what_it_speaks_of() {
        const AUDIT: ProjectId = ProjectId(3);
        const PRIVATE: ProjectId = ProjectId(4);
        let mut data = mock::workspace();
        data.set_channel_project(FINANCE, None);
        let before = data.tasks_of_channel(FINANCE);
        assert!(data.set_channel_project(FINANCE, Some(AUDIT)).is_some());
        assert!(data.set_channel_project(FINANCE, Some(AUDIT)).is_none());
        assert_eq!(data.recent_project(FINANCE), Some(AUDIT));
        let tasks = data.tasks_of_channel(FINANCE);
        let of_project = data.tasks().filter(|task| task.project == AUDIT);
        assert!(of_project.map(|task| task.id).all(|id| tasks.contains(&id)));
        assert!(before.iter().all(|id| tasks.contains(id)));
        assert!(data.channels_of(AUDIT).any(|chat| chat.id == FINANCE));
        assert!(data.set_channel_project(FINANCE, Some(PRIVATE)).is_none());
        assert!(data.set_channel_project(RANI, Some(AUDIT)).is_none());

        let other = data.tasks().find(|task| !tasks.contains(&task.id));
        let other = other.expect("a task elsewhere").id;
        let message = data.post(FINANCE, "Tolong cek").expect("sent");
        assert!(data.link_task(FINANCE, message, other));
        assert!(data.is_task_of_channel(FINANCE, other));
    }
}
