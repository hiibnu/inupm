//! What was written and not sent yet.

use gpui_kit::{App, AppContext, Context, Entity, Window};
use inupm_domain::{ConversationId, DraftPlace};
use inupm_inbox::{DraftsEvent, DraftsView};

use super::{Panel, Place, Shell};

impl Shell {
    /// The page of drafts, once it was visited.
    pub fn drafts(&self) -> Option<&Entity<DraftsView>> {
        self.drafts.as_ref()
    }

    pub fn open_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Drafts, window, cx);
    }

    pub(super) fn ensure_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drafts) = &self.drafts {
            drafts.update(cx, DraftsView::arrange);
            return;
        }
        let drafts = cx.new(|cx| DraftsView::new(self.workspace.clone(), cx));
        self.subscriptions.push(
            cx.subscribe_in(&drafts, window, |this, _, event, window, cx| match *event {
                DraftsEvent::Open(place) => this.open_draft(place, window, cx),
                DraftsEvent::Edit(id) => this.open_edit_scheduled(id, window, cx),
                DraftsEvent::SendNow(id) => this.send_scheduled_now(id, window, cx),
                DraftsEvent::Move(id, at) => this.open_move_scheduled(id, at, window, cx),
            }),
        );
        self.drafts = Some(drafts);
    }

    /// Puts the keyboard after the last word of a draft.
    pub fn open_draft(&mut self, place: DraftPlace, window: &mut Window, cx: &mut Context<Self>) {
        match place {
            DraftPlace::Chat(chat) => {
                self.uncover(window, cx);
                self.open_messages(chat, window, cx);
            }
            DraftPlace::Thread(chat, message) => {
                self.go_to_message(chat, message, window, cx);
                self.open_thread(chat, message, true, window, cx);
            }
            DraftPlace::Task(task) => {
                self.open_task(task, true, window, cx);
                if let Some(Panel::Task(panel)) = &self.panel {
                    panel.update(cx, |panel, cx| panel.focus_comment(window, cx));
                }
            }
        }
        self.is_animated = false;
    }

    /// Whether a conversation holds a draft that is not on screen.
    pub(super) fn has_hidden_draft(&self, id: ConversationId, cx: &App) -> bool {
        let data = self.workspace.read(cx);
        !self.is_on_screen(id) && data.draft(DraftPlace::Chat(id)).is_some()
    }
}
