//! Which messages the timeline has rows for. A workspace on a server holds only
//! a part of a conversation, and loads more of it on the way.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ListAlignment, ListOffset,
    ParentElement, SharedString, Styled, WeakEntity,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex,
        message_scroller::MessageScrollerState,
    },
    div, px,
};
use inupm_domain::{Conversation, ConversationId, Going, MessageId, MessagePath, Window};
use inupm_ui::text;

use super::ChatView;
use crate::{gap::gap, target::Target};

/// More rows than fit on a tall display.
const VISIBLE_ROWS: usize = 80;

/// Where a conversation is scrolled to, and the rows it was laid out with.
pub(super) struct Scroll {
    pub state: Entity<MessageScrollerState>,
    pub rows: Vec<MessageId>,
    /// Whether the last row is the end of the conversation.
    is_end: bool,
}

impl Scroll {
    fn new(rows: Vec<MessageId>, is_end: bool, cx: &mut Context<ChatView>) -> Self {
        let state = cx.new(|cx| {
            // Only the end of the conversation stands at the bottom and stays
            // there. A part before it keeps its first row in place.
            let alignment = if is_end {
                ListAlignment::Bottom
            } else {
                ListAlignment::Top
            };
            MessageScrollerState::new(rows.len(), cx).with_alignment(alignment)
        });
        Self {
            state,
            rows,
            is_end,
        }
    }

    /// The row at the top, unless it shows the end.
    fn top(&self, cx: &App) -> Option<(MessageId, ListOffset)> {
        let state = self.state.read(cx);
        let top = state.logical_scroll_top();
        let is_at_end = self.is_end && state.is_following_tail();
        let id = self.rows.get(top.item_ix).filter(|_| !is_at_end)?;
        Some((*id, top))
    }

    fn go_to(&self, id: MessageId, offset_in_item: f32, cx: &mut Context<ChatView>) -> bool {
        let Some(item_ix) = self.rows.iter().position(|it| *it == id) else {
            return false;
        };
        let offset = ListOffset {
            item_ix,
            offset_in_item: px(offset_in_item),
        };
        self.state
            .update(cx, |state, cx| state.scroll_to_offset(offset, cx))
    }

    /// Only the rows that came or went are replaced, so the reader stays where
    /// they were.
    fn follow(
        &mut self,
        rows: impl Iterator<Item = MessageId>,
        is_end: bool,
        cx: &mut Context<ChatView>,
    ) {
        let top = self.top(cx);
        if self.is_end != is_end {
            *self = Self::new(rows.collect(), is_end, cx);
        } else if let Some((old, new)) = difference(&self.rows, rows) {
            self.state.update(cx, |state, cx| {
                state.splice(old.clone(), new.len(), cx);
            });
            self.rows.splice(old, new);
            if is_end {
                return;
            }
            // What comes after a part that was read to its end is no news, so
            // it does not come into view by itself.
        } else {
            return;
        }
        if let Some((id, top)) = top {
            self.go_to(id, top.offset_in_item.as_f32(), cx);
        }
    }
}

impl ChatView {
    pub(super) fn ensure_scroller(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<_> = self.rows(self.conversation, cx).collect();
        let is_end = self.part(self.conversation, cx).is_end;
        let scrollers = self.scrollers.entry(self.conversation);
        scrollers.or_insert_with(|| Scroll::new(rows, is_end, cx));
    }

    /// Which part of a conversation is here.
    pub(super) fn part(&self, conversation: ConversationId, cx: &App) -> Window {
        let chat = self.workspace.read(cx).conversation(conversation);
        chat.map_or(Window::WHOLE, Conversation::messages_here)
    }

    /// Follows changes to the data in every conversation that was open, because
    /// an undo can reach one that is no longer shown.
    pub(super) fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let mut scrollers = std::mem::take(&mut self.scrollers);
        for (conversation, scroll) in &mut scrollers {
            let rows = self.rows(*conversation, cx).collect::<Vec<_>>();
            let is_end = self.part(*conversation, cx).is_end;
            scroll.follow(rows.into_iter(), is_end, cx);
        }
        self.scrollers = scrollers;
        if let Some(message) = self.coming
            && self.scroll_here(message, cx)
        {
            self.coming = None;
            self.outline(message, cx);
        }
        if let Some(scroller) = self.scroller().cloned() {
            scroller.update(cx, |scroller, cx| {
                // A visible row changes height with its text and its replies.
                let first = scroller.logical_scroll_top().item_ix.saturating_sub(1);
                let count = scroller.item_count();
                scroller.remeasure_items(first.min(count)..(first + VISIBLE_ROWS).min(count), cx);
            });
        }
        cx.notify();
    }

    /// Takes the reader to a message, which may have to be loaded first.
    pub fn scroll_to(&mut self, message: MessageId, cx: &mut Context<Self>) {
        let path = MessagePath::in_chat(self.conversation, message);
        let going = self.workspace.update(cx, |workspace, cx| {
            let going = workspace.go_to(path);
            if going == Going::Coming {
                cx.notify();
            }
            going
        });
        self.coming = (going == Going::Coming).then_some(message);
        if going == Going::Here {
            self.scroll_here(message, cx);
        }
        cx.notify();
    }

    fn scroll_here(&mut self, message: MessageId, cx: &mut Context<Self>) -> bool {
        let scroll = self.scrollers.get(&self.conversation);
        scroll.is_some_and(|scroll| scroll.go_to(message, 0., cx))
    }

    /// Takes the reader to a message and points it out for a moment.
    pub fn point_to(&mut self, message: MessageId, cx: &mut Context<Self>) {
        self.scroll_to(message, cx);
        if self.coming.is_none() {
            self.outline(message, cx);
        }
    }

    fn outline(&mut self, message: MessageId, cx: &mut Context<Self>) {
        self.target = Some(Target::new(message, cx, |this| this.target = None));
    }

    /// The message that someone waited for is not there any more.
    pub fn stop_waiting_for(&mut self, message: MessageId, cx: &mut Context<Self>) {
        if self.coming == Some(message) {
            self.coming = None;
            cx.notify();
        }
    }

    /// Back to where new messages come.
    pub(super) fn go_to_newest(&mut self, cx: &mut Context<Self>) {
        self.coming = None;
        let row = (self.conversation, None);
        self.workspace.update(cx, |workspace, cx| {
            if workspace.go_to_newest(row) {
                cx.notify();
            }
        });
        if let Some(scroller) = self.scroller().cloned() {
            scroller.update(cx, MessageScrollerState::scroll_to_end);
        }
    }

    fn load(&mut self, is_earlier: bool, cx: &mut Context<Self>) {
        let row = (self.conversation, None);
        self.workspace.update(cx, |workspace, cx| {
            let is_asked = if is_earlier {
                workspace.load_earlier(row)
            } else {
                workspace.load_later(row)
            };
            if is_asked {
                cx.notify();
            }
        });
    }

    /// Stands for the messages before or after the ones that are here.
    pub(super) fn render_gap(view: &WeakEntity<Self>, is_earlier: bool, cx: &App) -> AnyElement {
        let Some(this) = view.upgrade() else {
            return div().into_any_element();
        };
        let data = this.read(cx).workspace.read(cx);
        let id = if is_earlier { "earlier" } else { "later" };
        let load = move |this: &mut Self, cx: &mut Context<Self>| this.load(is_earlier, cx);
        gap(id, data, view.clone(), load, cx)
    }

    /// The way out of an old part of the conversation. At the end the list has
    /// a button of its own.
    pub(super) fn render_way_back(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let label: SharedString = text("chat.latest");
        let theme = cx.theme();
        (!self.part(self.conversation, cx).is_end).then(|| {
            h_flex()
                .absolute()
                .left_0()
                .right_0()
                .bottom_4()
                .justify_center()
                .child(
                    Button::new("to-newest")
                        .secondary()
                        .icon(AppIcon::ArrowDown)
                        .accessibility_label(label.clone())
                        .tooltip(label)
                        .rounded(theme.radius_full())
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background)
                        .on_click(cx.listener(|this, _, _, cx| this.go_to_newest(cx))),
                )
        })
    }
}

/// The rows that differ: which old ones to take out, and what comes instead.
fn difference(
    old: &[MessageId],
    new: impl Iterator<Item = MessageId>,
) -> Option<(Range<usize>, Vec<MessageId>)> {
    let mut new = new.peekable();
    let mut start = 0;
    while old.get(start).is_some() && old.get(start) == new.peek() {
        start += 1;
        new.next();
    }
    let mut new: Vec<_> = new.collect();
    let old = &old[start..];
    if old.is_empty() && new.is_empty() {
        return None;
    }
    let same = old.iter().rev().zip(new.iter().rev());
    let same = same.take_while(|(old, new)| old == new).count();
    new.truncate(new.len() - same);
    Some((start..start + old.len() - same, new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rows_that_came_or_went_are_replaced() {
        let ids = |ids: &[u64]| ids.iter().copied().map(MessageId).collect::<Vec<_>>();
        let change = |old: &[u64], new: &[u64]| {
            difference(&ids(old), ids(new).into_iter())
                .map(|(range, new)| (range, new.iter().map(|id| id.0).collect::<Vec<_>>()))
        };
        assert_eq!(change(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(change(&[], &[]), None);
        assert_eq!(change(&[1, 2], &[1, 2, 3]), Some((2..2, vec![3])));
        assert_eq!(change(&[1, 2, 3], &[1, 3]), Some((1..2, vec![])));
        assert_eq!(change(&[1, 3], &[1, 2, 3]), Some((1..1, vec![2])));
        assert_eq!(change(&[1], &[]), Some((0..1, vec![])));
        assert_eq!(change(&[1, 2, 3], &[1, 4, 3]), Some((1..2, vec![4])));
    }
}
