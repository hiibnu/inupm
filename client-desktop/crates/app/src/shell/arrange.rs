//! Folding, filtering, and moving the parts and rows of the sidebar.

use gpui_kit::{
    Context, Div, DragMoveEvent, InteractiveElement, IntoElement, ParentElement, Pixels, Render,
    SharedString, Styled, Window, component::ActiveTheme, div, prelude::FluentBuilder, px, rems,
};
use inupm_domain::{Conversation, ConversationId, RowSpot, SectionId, Shelf};

use super::Shell;
use crate::{
    OpenBeside, RowDown, RowUp,
    heading::drag_label,
    nav::NavRow,
    reveal::{Reveal, scroll_near_edge},
};

/// Around a row and a heading that the keyboard can move.
pub(crate) const ROW_CONTEXT: &str = "SidebarRow";

/// Where something would land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropMark {
    Row(Shelf, RowSpot),
    /// In front of a section, or below the last one.
    Section(Option<SectionId>),
}

#[derive(Clone)]
pub struct DraggedRow {
    pub id: ConversationId,
    pub name: SharedString,
}

impl Render for DraggedRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_label(self.name.clone(), cx)
    }
}

#[derive(Clone)]
pub struct DraggedSection {
    pub id: SectionId,
    pub name: SharedString,
}

impl Render for DraggedSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_label(self.name.clone(), cx)
    }
}

impl Shell {
    pub(super) fn set_folded(&mut self, group: Shelf, is_folded: bool, cx: &mut Context<Self>) {
        self.mark(cx, |data| data.set_folded(group, is_folded));
    }

    /// Lists only what has something unread, or everything again.
    pub fn toggle_unread_only(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_apart() {
            return;
        }
        // What is listed is only worth choosing where it can be seen.
        if !self.is_sidebar_open(window) {
            self.toggle_sidebar(window, cx);
            if self.is_filtered(cx) {
                return;
            }
        }
        self.mark(cx, |data| data.set_unread_only(!data.is_unread_only()));
    }

    // Rows

    /// A conversation in its place, where it can be picked up and dropped on.
    pub(super) fn conversation_place(
        &self,
        chat: &Conversation,
        group: Shelf,
        cx: &Context<Self>,
    ) -> Reveal {
        let id = chat.id;
        let can_move = self.workspace.read(cx).can_arrange(chat) && !self.is_filtered(cx);
        let row: NavRow = self.conversation_row(chat, cx);
        let row = row.drag(can_move.then(|| DraggedRow {
            id,
            name: (&chat.name).into(),
        }));
        let mark = self.drop_mark.filter(|_| cx.has_active_drag());
        let place = div()
            .relative()
            .key_context(ROW_CONTEXT)
            .on_action(cx.listener(move |this, _: &OpenBeside, window, cx| {
                this.open_beside(id, window, cx);
            }))
            .when(can_move, |place| {
                place
                    .on_action(cx.listener(move |this, _: &RowUp, _, cx| {
                        this.step_row(id, true, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &RowDown, _, cx| {
                        this.step_row(id, false, cx);
                    }))
            })
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedRow>, _, cx| {
                    let pointer = event.event.position;
                    if event.bounds.contains(&pointer) {
                        let spot = if pointer.y < event.bounds.center().y {
                            RowSpot::Before(id)
                        } else {
                            RowSpot::After(id)
                        };
                        this.drag_row_over(event.drag(cx).id, group, spot, cx);
                    }
                }),
            )
            .child(row)
            .children(match mark {
                Some(DropMark::Row(at, RowSpot::Before(other))) if (at, other) == (group, id) => {
                    Some(drop_line(cx).top(px(-2.)))
                }
                Some(DropMark::Row(at, RowSpot::After(other))) if (at, other) == (group, id) => {
                    Some(drop_line(cx).bottom(px(-2.)))
                }
                _ => None,
            });
        Reveal::new(("conversation-place", id.0), &self.sidebar_scroll, place)
    }

    pub(super) fn is_filtered(&self, cx: &Context<Self>) -> bool {
        self.workspace.read(cx).is_unread_only()
    }

    /// Whether a conversation can stand in a part of the sidebar.
    fn takes(&self, group: Shelf, id: ConversationId, cx: &Context<Self>) -> bool {
        let chat = self.workspace.read(cx).conversation(id);
        chat.is_some_and(|chat| match group {
            Shelf::Starred | Shelf::Section(_) => true,
            Shelf::Channels => chat.is_channel(),
            Shelf::Projects => false,
            Shelf::Chats => !chat.is_channel(),
        })
    }

    fn drag_row_over(
        &mut self,
        id: ConversationId,
        group: Shelf,
        spot: RowSpot,
        cx: &mut Context<Self>,
    ) {
        let mark = self
            .takes(group, id, cx)
            .then_some(DropMark::Row(group, spot));
        self.set_drop_mark(mark, cx);
    }

    fn set_drop_mark(&mut self, mark: Option<DropMark>, cx: &mut Context<Self>) {
        if self.drop_mark != mark {
            self.drop_mark = mark;
            cx.notify();
        }
    }

    /// Moves a conversation one place with the keyboard. At the end of its part
    /// it goes on in the next one that takes it.
    fn step_row(&mut self, id: ConversationId, is_up: bool, cx: &mut Context<Self>) {
        let shelves: Vec<(Shelf, Vec<ConversationId>)> = self
            .shelves(cx)
            .into_iter()
            .map(|part| (part.group, part.chats.iter().map(|chat| chat.id).collect()))
            .collect();
        let found = shelves.iter().enumerate().find_map(|(ix, (_, chats))| {
            let row = chats.iter().position(|chat| *chat == id)?;
            Some((ix, row))
        });
        let Some((part, row)) = found else {
            return;
        };
        let (group, chats) = &shelves[part];
        let beside = if is_up {
            row.checked_sub(1).map(|row| RowSpot::Before(chats[row]))
        } else {
            chats.get(row + 1).map(|chat| RowSpot::After(*chat))
        };
        if let Some(spot) = beside {
            self.mark(cx, |data| data.place_row(id, *group, spot));
            return;
        }
        // A star says more than a place, so nothing gets one on the way.
        let takes =
            |(group, _): &&(Shelf, Vec<_>)| *group != Shelf::Starred && self.takes(*group, id, cx);
        let next = if is_up {
            shelves[..part].iter().rev().find(takes)
        } else {
            shelves[part + 1..].iter().find(takes)
        };
        let Some((group, chats)) = next.cloned() else {
            return;
        };
        let spot = if is_up {
            chats.last().map(|chat| RowSpot::After(*chat))
        } else {
            chats.first().map(|chat| RowSpot::Before(*chat))
        };
        self.mark(cx, |data| {
            data.set_folded(group, false);
            data.place_row(id, group, spot.unwrap_or(RowSpot::Anywhere))
        });
    }

    // Parts

    /// Makes one part of the sidebar a place to drop rows and sections on.
    pub(super) fn take_drops(&self, part: Div, group: Shelf, cx: &Context<Self>) -> Div {
        let sections = self.workspace.read(cx).sections();
        let own = sections.iter().map(|section| section.id);
        let own: Vec<_> = own.collect();
        // What a section dropped on the upper and on the lower half lands
        // in front of.
        let (above, below) = match group {
            Shelf::Starred => (own.first().copied(), own.first().copied()),
            Shelf::Section(id) => {
                let next = own.iter().skip_while(|it| **it != id).nth(1);
                (Some(id), next.copied())
            }
            Shelf::Channels | Shelf::Projects | Shelf::Chats => (None, None),
        };
        let mark = self.drop_mark.filter(|_| cx.has_active_drag());
        let is_goal = mark == Some(DropMark::Row(group, RowSpot::Anywhere));
        let is_line = match (mark, group) {
            (Some(DropMark::Section(before)), Shelf::Section(id)) => before == Some(id),
            (Some(DropMark::Section(before)), Shelf::Channels) => before.is_none(),
            _ => false,
        };
        let tint = cx.theme().link.opacity(0.1);
        part.relative()
            .rounded(rems(0.75))
            .when(is_goal, |part| part.bg(tint))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedRow>, _, cx| {
                    // The rows inside come later and say more.
                    if event.bounds.contains(&event.event.position) {
                        let id = event.drag(cx).id;
                        this.drag_row_over(id, group, RowSpot::Anywhere, cx);
                    }
                }),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedSection>, _, cx| {
                    let pointer = event.event.position;
                    if event.bounds.contains(&pointer) {
                        let is_upper = pointer.y < event.bounds.center().y;
                        let before = if is_upper { above } else { below };
                        this.set_drop_mark(Some(DropMark::Section(before)), cx);
                    }
                }),
            )
            .children(is_line.then(|| drop_line(cx).top(rems(0.5))))
    }

    /// Makes the whole list follow what is dragged over it.
    pub(super) fn follow_drags(list: Div, cx: &Context<Self>) -> Div {
        list.on_drag_move(
            cx.listener(|this, event: &DragMoveEvent<DraggedRow>, _, cx| {
                this.drag_near_edge(event.event.position, cx);
            }),
        )
        .on_drag_move(
            cx.listener(|this, event: &DragMoveEvent<DraggedSection>, _, cx| {
                this.drag_near_edge(event.event.position, cx);
            }),
        )
        .on_drop(cx.listener(|this, row: &DraggedRow, _, cx| {
            if let Some(DropMark::Row(group, spot)) = this.drop_mark.take() {
                let id = row.id;
                this.mark(cx, |data| data.place_row(id, group, spot));
            }
            cx.notify();
        }))
        .on_drop(cx.listener(|this, section: &DraggedSection, _, cx| {
            if let Some(DropMark::Section(before)) = this.drop_mark.take() {
                let id = section.id;
                this.mark(cx, |data| data.place_section(id, before));
            }
            cx.notify();
        }))
    }

    fn drag_near_edge(&mut self, pointer: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
        let area = self.sidebar_scroll.bounds();
        if !area.contains(&pointer) {
            self.set_drop_mark(None, cx);
        } else if scroll_near_edge(&self.sidebar_scroll, area, pointer) {
            cx.notify();
        }
    }

    /// Puts back what is being dragged. Returns whether something was.
    pub(super) fn cancel_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_dragging = cx.stop_active_drag(window);
        if was_dragging {
            self.set_drop_mark(None, cx);
        }
        was_dragging
    }
}

/// Where the row will be.
fn drop_line(cx: &Context<Shell>) -> Div {
    div()
        .absolute()
        .left_2()
        .right_2()
        .h(px(2.))
        .rounded_full()
        .bg(cx.theme().link)
}
