//! The right panel after a restart: the same subject, scrolled to where it was.

use gpui_kit::{App, Context, ScrollHandle, Window};
use inupm_domain::{
    ApprovalId, ConversationId, GoalId, MeetingId, MemberId, MessageId, RuleId, TaskId, Workspace,
};
use inupm_ui::Depth;

use super::{Place, Shell, side_panel::thread_key};
use crate::{panel::Panel, store};

/// What a panel is about. A room is missing, because it belongs to the office,
/// and so is what people said about a project, which only the server keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    Thread(ConversationId, MessageId),
    Task(TaskId),
    Person(MemberId),
    Approval(ApprovalId),
    Goal(GoalId),
    Meeting(MeetingId),
    Rule(RuleId),
    /// The details of a conversation.
    Conversation(ConversationId),
}

impl About {
    fn of(panel: &Panel, cx: &App) -> Option<Self> {
        Some(match panel {
            Panel::Thread(thread) => {
                let (chat, message) = thread_key(thread, cx);
                Self::Thread(chat, message)
            }
            Panel::Task(panel) => Self::Task(panel.read(cx).task()),
            Panel::Person(id) => Self::Person(*id),
            Panel::Approval(panel) => Self::Approval(panel.read(cx).approval()),
            Panel::Goal(id) => Self::Goal(*id),
            Panel::Meeting(id) => Self::Meeting(*id),
            Panel::Rule(id) => Self::Rule(*id),
            Panel::Conversation(id) => Self::Conversation(*id),
            Panel::Room(_) | Panel::Updates(_) => return None,
        })
    }

    /// Whether the current member can still see it.
    fn is_there(self, data: &Workspace) -> bool {
        match self {
            Self::Thread(chat, id) => data.is_visible(chat) && data.message(chat, id).is_some(),
            Self::Task(id) => data.task(id).is_some(),
            Self::Person(id) => data.member(id).is_some(),
            Self::Approval(id) => data.approval(id).is_some(),
            Self::Goal(id) => data.goal(id).is_some(),
            Self::Meeting(id) => data.meeting(id).is_some(),
            Self::Rule(id) => data.rule(id).is_some(),
            Self::Conversation(id) => data.is_visible(id),
        }
    }
}

/// An open panel as it was when the application ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct KeptPanel {
    pub about: About,
    pub depth: Depth,
}

impl Shell {
    fn about(&self, cx: &App) -> Option<About> {
        let panel = self.panel.as_ref().filter(|_| self.is_panel_open)?;
        About::of(panel, cx)
    }

    /// The panel on screen, to open it again. `None` if there is none.
    pub(super) fn kept_panel(&self, cx: &App) -> Option<KeptPanel> {
        let about = self.about(cx)?;
        let depth = match &self.panel {
            Some(Panel::Thread(thread)) => thread.read(cx).depth(),
            _ => Depth::of(&self.scroll_of_panel(cx)),
        };
        Some(KeptPanel { about, depth })
    }

    /// Whatever scrolls in the panel. A thread looks after itself.
    fn scroll_of_panel(&self, cx: &App) -> ScrollHandle {
        match &self.panel {
            Some(Panel::Task(panel)) => panel.read(cx).scroll().clone(),
            Some(Panel::Approval(panel)) => panel.read(cx).scroll().clone(),
            _ => self.panel_scroll.clone(),
        }
    }

    /// Call before another panel takes the place of the one there is. Something
    /// else starts at its top.
    pub(super) fn reset_panel_scroll(&mut self, next: &Panel, cx: &App) {
        let next = About::of(next, cx);
        if next.is_none() || self.about(cx) != next {
            self.panel_scroll = ScrollHandle::new();
        }
    }

    /// Saves where the open panel is scrolled to from now on. One that is no
    /// view of its own scrolls together with the window.
    pub(super) fn follow_panel(&mut self, cx: &mut Context<Self>) {
        self.returning.panel_watch = match &self.panel {
            Some(Panel::Thread(it)) => Some(cx.observe(it, |_, _, cx| store::note_change(cx))),
            Some(Panel::Task(it)) => Some(cx.observe(it, |this, _, cx| {
                // Its history can be open or not.
                this.tell_looks(cx);
                store::note_change(cx);
            })),
            Some(Panel::Approval(it)) => Some(cx.observe(it, |_, _, cx| store::note_change(cx))),
            _ => None,
        };
    }

    /// Whether a panel fits what is on screen. A thread stays next to a page
    /// without conversations.
    fn belongs_here(&self, about: About) -> bool {
        match about {
            About::Conversation(id) => self.is_on_screen(id),
            About::Thread(chat, _) => self.on_screen().next().is_none() || self.is_on_screen(chat),
            // It has the whole window.
            About::Task(id) => self.place != Place::Task(id),
            _ => true,
        }
    }

    /// Opens the panel that was there. The keyboard stays where it is.
    pub(super) fn return_panel(
        &mut self,
        kept: KeptPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let KeptPanel { about, depth } = kept;
        if !about.is_there(self.workspace.read(cx)) || !self.belongs_here(about) {
            return;
        }
        match about {
            About::Thread(chat, message) => self.show_thread(chat, message, window, cx),
            About::Task(id) => self.show_task(id, window, cx),
            About::Approval(id) => self.show_approval(id, window, cx),
            About::Goal(id) => self.show_goal(id, window, cx),
            About::Person(id) => self.open_panel(Panel::Person(id), window, cx),
            About::Meeting(id) => self.open_panel(Panel::Meeting(id), window, cx),
            About::Rule(id) => self.open_panel(Panel::Rule(id), window, cx),
            About::Conversation(id) => self.open_panel(Panel::Conversation(id), window, cx),
        }
        // It was open already.
        self.is_animated = false;
        match &self.panel {
            Some(Panel::Thread(thread)) => {
                thread.update(cx, |thread, cx| thread.return_to(depth, cx));
            }
            _ => depth.go(&self.scroll_of_panel(cx)),
        }
        self.read_panel(cx);
    }

    /// What the open panel shows counts as read, unless its window waits behind
    /// the main one.
    pub(super) fn read_panel(&self, cx: &mut Context<Self>) {
        if self.returning.is_behind {
            return;
        }
        match self.about(cx) {
            Some(About::Thread(chat, message)) => {
                self.mark(cx, |data| data.read_thread(chat, message));
            }
            Some(About::Task(id)) => self.mark(cx, |data| data.read_task(id)),
            Some(About::Approval(id)) => self.mark(cx, |data| data.read_approval(id)),
            Some(About::Goal(id)) => self.mark(cx, |data| data.read_goal(id)),
            Some(About::Rule(id)) => self.mark(cx, |data| data.read_rule(id)),
            _ => {}
        }
    }
}
