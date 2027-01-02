use gpui_kit::{AnyElement, App, Entity, IntoElement, ScrollHandle, SharedString, WeakEntity, div};
use inupm_chat::ThreadView;
use inupm_domain::{ConversationId, GoalId, MeetingId, MemberId, RoomId, RuleId, Workspace};
use inupm_office::OfficeView;
use inupm_ui::text;

use crate::{
    Shell, approvals::ApprovalPanel, automation, conversation_panel, goals, meetings, person_panel,
    project_updates::UpdatesPanel, room_panel, task_panel::TaskPanel,
};

/// What the right panel shows. Only one thing at a time.
#[derive(Clone)]
pub enum Panel {
    Thread(Entity<ThreadView>),
    Task(Entity<TaskPanel>),
    Person(MemberId),
    Approval(Entity<ApprovalPanel>),
    Goal(GoalId),
    Meeting(MeetingId),
    Rule(RuleId),
    /// What people said about how a project goes.
    Updates(Entity<UpdatesPanel>),
    /// Only next to the conversation itself.
    Conversation(ConversationId),
    /// Only while the office is on screen.
    Room(RoomId),
}

impl Panel {
    pub fn title(&self, workspace: &Workspace, cx: &App) -> SharedString {
        match self {
            Self::Thread(_) => text("chat.thread"),
            Self::Task(panel) => workspace
                .task(panel.read(cx).task())
                .map_or_default(|task| (&task.key).into()),
            Self::Person(_) => text("nav.profile"),
            Self::Approval(_) => text("approval.title"),
            Self::Meeting(_) => text("meeting.one"),
            Self::Goal(_) => text("goal.one_title"),
            Self::Rule(_) => text("rule.page"),
            Self::Updates(_) => text("project_update.title"),
            Self::Conversation(_) => text("channel.details"),
            Self::Room(_) => text("office.room"),
        }
    }

    /// `office` and `here`, a conversation, are there only while they are on
    /// screen.
    pub fn body(
        &self,
        workspace: &Entity<Workspace>,
        office: Option<&Entity<OfficeView>>,
        here: Option<ConversationId>,
        shell: &WeakEntity<Shell>,
        scroll: &ScrollHandle,
        cx: &App,
    ) -> AnyElement {
        match self {
            Self::Thread(thread) => thread.clone().into_any_element(),
            Self::Task(panel) => panel.clone().into_any_element(),
            Self::Person(id) => {
                person_panel::render(*id, workspace, (office, here), shell, scroll, cx)
            }
            Self::Approval(panel) => panel.clone().into_any_element(),
            Self::Updates(panel) => panel.clone().into_any_element(),
            Self::Meeting(id) => meetings::render(*id, workspace, shell, scroll, cx),
            Self::Goal(id) => goals::panel::render(*id, workspace, shell, scroll, cx),
            Self::Rule(id) => automation::panel::render(*id, workspace, shell, scroll, cx),
            Self::Conversation(id) => conversation_panel::render(*id, workspace, shell, scroll, cx),
            Self::Room(id) => office.map_or_else(
                || div().into_any_element(),
                |office| room_panel::render(*id, workspace, office, shell, cx),
            ),
        }
    }
}
