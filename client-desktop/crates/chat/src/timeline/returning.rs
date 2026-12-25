//! Where a conversation is scrolled to, to return there after a restart.

use gpui_kit::{App, Context, ListOffset, px};
use inupm_domain::ConversationId;
use inupm_ui::Sight;

use super::ChatView;

impl ChatView {
    /// The message at the top of a conversation that was open here. Nothing
    /// while it shows its end, which it then follows.
    pub fn sight(&self, conversation: ConversationId, cx: &App) -> Option<Sight> {
        let scroll = self.scrollers.get(&conversation)?;
        let state = scroll.state.read(cx);
        let top = state.logical_scroll_top();
        let message = scroll.rows.get(top.item_ix)?;
        (!state.is_following_tail()).then(|| Sight::new(message.0, top.item_ix, top.offset_in_item))
    }

    /// Scrolls the conversation on screen to where it was. If that message is
    /// gone, it shows the end.
    pub fn return_to(&mut self, sight: Sight, cx: &mut Context<Self>) {
        let Some(scroll) = self.scrollers.get(&self.conversation) else {
            return;
        };
        if let Some(item_ix) = sight.find(scroll.rows.iter().map(|id| id.0)) {
            // Less than nothing would leave a gap above the first message.
            let offset_in_item = px(sight.past.max(0.));
            let offset = ListOffset {
                item_ix,
                offset_in_item,
            };
            scroll
                .state
                .update(cx, |state, cx| state.scroll_to_offset(offset, cx));
        }
    }
}
