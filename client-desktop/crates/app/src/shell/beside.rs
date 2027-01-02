//! A second conversation beside the first. One of the two sides is active: it
//! had the keyboard last, and shortcuts act on it.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Pixels, Styled, Window,
    component::{
        WindowExt,
        resizable::{ResizableState, h_resizable, resizable_panel},
    },
    div, px,
};
use inupm_chat::{ChatEvent, ChatView};
use inupm_domain::ConversationId;

use super::{
    COLLAPSE_BELOW, Mode, Place, Shell,
    frame::{card, handle_appearance},
};
use crate::panel::Panel;

/// The narrowest side that still shows a conversation well.
const NARROWEST: Pixels = px(280.);
/// The room that a second conversation takes.
pub(super) const SECOND_CHAT: Pixels = px(120.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// The right side. It waits while a page without conversations is open.
pub(super) struct Split {
    chat: Option<ConversationId>,
    /// Built once, then kept with its scroll positions and open changes.
    view: Option<Entity<ChatView>>,
    is_active: bool,
    back: Vec<ConversationId>,
    forward: Vec<ConversationId>,
    sizes: Entity<ResizableState>,
    left: FocusHandle,
    right: FocusHandle,
}

impl Split {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            chat: None,
            view: None,
            is_active: false,
            back: Vec::new(),
            forward: Vec::new(),
            sizes: cx.new(|_| ResizableState::default()),
            left: cx.focus_handle(),
            right: cx.focus_handle(),
        }
    }

    pub fn holds(&self, id: ConversationId) -> bool {
        self.chat == Some(id)
    }

    pub fn rename(&mut self, from: ConversationId, to: ConversationId) {
        let all = self
            .chat
            .iter_mut()
            .chain(&mut self.back)
            .chain(&mut self.forward);
        all.filter(|id| **id == from).for_each(|id| *id = to);
    }

    pub fn views(&self) -> impl Iterator<Item = &Entity<ChatView>> {
        self.view.iter()
    }
}

impl Shell {
    // What is on screen

    /// The conversation on the right side.
    pub fn beside(&self) -> Option<ConversationId> {
        let is_chat = matches!(self.place, Place::Conversation(_));
        self.split
            .chat
            .filter(|_| self.mode == Mode::Work && is_chat)
    }

    /// The conversation that would be on the right side after the office.
    pub(super) fn waits_beside(&self) -> Option<ConversationId> {
        let is_chat = matches!(self.place, Place::Conversation(_));
        self.split.chat.filter(|_| is_chat)
    }

    /// Every conversation on screen.
    pub(super) fn on_screen(&self) -> impl Iterator<Item = ConversationId> + use<> {
        let first = match (self.mode, self.place) {
            (Mode::Work, Place::Conversation(id)) => Some(id),
            _ => None,
        };
        first.into_iter().chain(self.beside())
    }

    /// The place that shortcuts act on.
    pub(super) fn here(&self) -> Place {
        match self.beside() {
            Some(id) if self.split.is_active => Place::Conversation(id),
            _ => self.place,
        }
    }

    /// The view of the active side.
    pub fn active_chat(&self) -> &Entity<ChatView> {
        let is_right = self.split.is_active && self.beside().is_some();
        let right = self.split.view.as_ref().filter(|_| is_right);
        right.unwrap_or(&self.chat)
    }

    /// The view that shows a conversation, or would.
    pub(super) fn view_of(&self, id: ConversationId) -> &Entity<ChatView> {
        let is_right = self.beside() == Some(id);
        let right = self.split.view.as_ref().filter(|_| is_right);
        right.unwrap_or(&self.chat)
    }

    // Coming and going

    /// Someone turned from the conversations that were on screen before to
    /// those that are now.
    pub(super) fn turn(&self, before: &[ConversationId], cx: &mut Context<Self>) {
        let now: Vec<_> = self.on_screen().collect();
        for id in before.iter().filter(|id| !now.contains(id)) {
            self.leave_messages(*id, cx);
        }
        for id in now.iter().filter(|id| !before.contains(id)) {
            self.enter_conversation(*id, cx);
        }
    }

    /// Messages count as read once they go off screen. Until then the divider
    /// above the new ones stays.
    pub(super) fn leave_messages(&self, id: ConversationId, cx: &mut Context<Self>) {
        // Behind the screen for signing in nobody saw them.
        if self.returning.is_behind || !self.workspace.read(cx).is_signed_in() {
            return;
        }
        if self.shows_messages(id, cx) {
            self.workspace.update(cx, |workspace, cx| {
                workspace.leave(id);
                cx.notify();
            });
        }
    }

    /// Goes to a conversation without leaving the two sides. Returns false if
    /// that is a matter of the left side alone.
    pub(super) fn go_in_split(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(right) = self.beside() else {
            return false;
        };
        let is_left = self.place == Place::Conversation(id);
        if right != id && (is_left || !self.split.is_active) {
            self.split.is_active = false;
            return false;
        }
        if right != id {
            self.split.back.push(right);
            self.split.forward.clear();
        }
        self.show_beside(id, window, cx);
        true
    }

    /// Puts a conversation next to the one on screen.
    pub fn open_beside(&mut self, id: ConversationId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).is_visible(id) {
            return;
        }
        let left = match self.place {
            Place::Conversation(left) => left,
            _ => self.chat.read(cx).conversation(),
        };
        if left == id {
            // Nothing else is there to stand beside it.
            self.open_conversation(id, window, cx);
            return;
        }
        if self.mode != Mode::Work || self.place != Place::Conversation(left) {
            self.go(Place::Conversation(left), window, cx);
        }
        if let Some(right) = self.beside().filter(|right| *right != id) {
            self.split.back.push(right);
            self.split.forward.clear();
        }
        self.show_beside(id, window, cx);
    }

    fn show_beside(&mut self, id: ConversationId, window: &mut Window, cx: &mut Context<Self>) {
        let before: Vec<_> = self.on_screen().collect();
        let view = self.ensure_beside(id, window, cx);
        self.is_animated = false;
        if self.beside().is_none() && window.viewport_size().width < COLLAPSE_BELOW + SECOND_CHAT {
            // Two conversations are worth more than the list of them.
            self.sidebar = None;
        }
        self.split.chat = Some(id);
        self.split.is_active = true;
        self.settle_side(id, cx);
        self.turn(&before, cx);
        self.enter_conversation(id, cx);
        self.drop_strays(window, cx);
        let place = Place::Conversation(id);
        self.visited.retain(|visited| *visited != place);
        self.visited.insert(0, place);
        view.update(cx, |view, cx| view.show(id, window, cx));
        self.show_chat_page(id, window, cx);
        self.mark_sides(cx);
        self.uncover(window, cx);
        self.dress(window, cx);
        self.come_back(cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    fn ensure_beside(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ChatView> {
        if let Some(view) = &self.split.view {
            return view.clone();
        }
        let view = cx.new(|cx| ChatView::new(self.workspace.clone(), id, window, cx));
        self.subscriptions
            .push(cx.subscribe_in(&view, window, Self::follow_chat));
        let (left, right) = (self.split.left.clone(), self.split.right.clone());
        for (handle, is_right) in [(left, false), (right, true)] {
            self.subscriptions
                .push(cx.on_focus_in(&handle, window, move |this, _, cx| {
                    this.activate(is_right, cx);
                }));
        }
        self.split.view = Some(view.clone());
        view
    }

    fn activate(&mut self, is_right: bool, cx: &mut Context<Self>) {
        if self.split.is_active != is_right {
            self.split.is_active = is_right;
            cx.notify();
        }
    }

    /// Both sides offer to close themselves while there are two.
    pub(super) fn mark_sides(&self, cx: &mut Context<Self>) {
        let is_split = self.beside().is_some();
        for view in std::iter::once(&self.chat).chain(&self.split.view) {
            view.update(cx, |view, cx| view.set_split(is_split, cx));
        }
    }

    /// Closes what belongs to a conversation that is no longer on screen.
    pub(super) fn drop_strays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown: Vec<_> = self.on_screen().collect();
        let is_stray = match &self.panel {
            Some(Panel::Conversation(id)) => !shown.contains(id),
            Some(Panel::Thread(thread)) => {
                !shown.is_empty() && !shown.contains(&thread.read(cx).conversation())
            }
            _ => false,
        };
        if is_stray {
            self.keep_unsent(window, cx);
            self.panel = None;
            self.is_panel_open = false;
        }
    }

    /// Closes the active side. Returns false if there is only one.
    pub(super) fn close_side(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let side = if self.split.is_active {
            Side::Right
        } else {
            Side::Left
        };
        self.close_one(side, window, cx)
    }

    fn close_one(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(right) = self.beside() else {
            return false;
        };
        let before: Vec<_> = self.on_screen().collect();
        self.is_animated = false;
        if side == Side::Left
            && let Some(view) = &mut self.split.view
        {
            // The views change places, so the one that stays keeps everything.
            std::mem::swap(&mut self.chat, view);
            self.back.push(self.place);
            self.forward.clear();
            self.place = Place::Conversation(right);
        }
        self.split.chat = None;
        self.split.is_active = false;
        self.split.back.clear();
        self.split.forward.clear();
        self.turn(&before, cx);
        self.drop_strays(window, cx);
        self.mark_sides(cx);
        self.focus_main(window, cx);
        cx.notify();
        true
    }

    /// Turns away from conversations that are out of reach.
    pub(super) fn forget_unseen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.trim_history(cx);
        let data = self.workspace.read(cx);
        let gone = self.split.chat.filter(|id| !data.is_visible(*id));
        if let Some(id) = gone {
            self.drop_beside(id, cx);
            self.drop_strays(window, cx);
        }
        if self.mode == Mode::Work
            && let Place::Conversation(id) = self.place
            && !self.workspace.read(cx).is_visible(id)
            && (!self.is_apart() || self.is_panel_open)
        {
            self.turn_from(id, window, cx);
        }
        // Whoever is a guest from now on sees no goals, no rules, no apps, no list
        // of projects, and no attendance. Deals are only for some people.
        if self.mode == Mode::Work
            && matches!(
                self.place,
                Place::Goals
                    | Place::Automation
                    | Place::Apps
                    | Place::Projects
                    | Place::Attendance
                    | Place::Sales
            )
            && !self.is_open_to_me(self.place, cx)
        {
            let writing = window.focused(cx).filter(|_| window.has_active_dialog(cx));
            self.leave_page(window, cx);
            // What is typed in a form can still be copied.
            if let Some(writing) = writing {
                writing.focus(window, cx);
            }
        }
    }

    /// Forgets the right side, for example because its conversation is out of
    /// reach or comes to the left.
    pub(super) fn drop_beside(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        self.split.back.retain(|other| *other != id);
        self.split.forward.retain(|other| *other != id);
        if self.split.holds(id) {
            self.split.chat = None;
            self.split.is_active = false;
            self.mark_sides(cx);
        }
    }

    // History

    pub(super) fn can_step(&self, is_back: bool) -> bool {
        let right = self.split.is_active && self.beside().is_some();
        match (right, is_back) {
            (true, true) => !self.split.back.is_empty(),
            (true, false) => !self.split.forward.is_empty(),
            (false, true) => !self.back.is_empty(),
            (false, false) => !self.forward.is_empty(),
        }
    }

    /// Goes through the history of the right side, if it is the active one.
    pub(super) fn step_beside(
        &mut self,
        is_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(right) = self.beside().filter(|_| self.split.is_active) else {
            return false;
        };
        let left = self.place;
        let data = self.workspace.read(cx);
        let is_open = |id: &ConversationId| {
            data.is_visible(*id) && left != Place::Conversation(*id) && *id != right
        };
        let split = &mut self.split;
        let (from, to) = if is_back {
            (&mut split.back, &mut split.forward)
        } else {
            (&mut split.forward, &mut split.back)
        };
        from.retain(is_open);
        if let Some(next) = from.pop() {
            to.push(right);
            self.show_beside(next, window, cx);
        }
        true
    }

    // Drawing

    pub(super) fn follow_chat(
        &mut self,
        view: &Entity<ChatView>,
        event: &ChatEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = view.read(cx).conversation();
        match *event {
            ChatEvent::OpenThread(message) => {
                self.open_thread(chat, message, true, window, cx);
                self.is_animated &= !window.last_input_was_keyboard();
            }
            ChatEvent::SearchAll => self.search_all(window, cx),
            ChatEvent::Find => self.find_in_chat(window, cx),
            ChatEvent::ShowDetails | ChatEvent::ShowPins => self.toggle_details(window, cx),
            ChatEvent::ShowTab(tab) => self.show_tab(tab, window, cx),
            ChatEvent::Close => {
                let side = if *view == self.chat {
                    Side::Left
                } else {
                    Side::Right
                };
                self.close_one(side, window, cx);
            }
            ChatEvent::Ask(ask) => self.follow_ask(ask, window, cx),
        }
    }

    /// The conversation on screen, or two beside each other.
    pub(super) fn render_chats(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.beside()?;
        let right = self.split.view.clone()?;
        let side = |view: Entity<ChatView>, is_right: bool, cx: &mut Context<Self>| {
            let handle = if is_right {
                &self.split.right
            } else {
                &self.split.left
            };
            card(cx).child(
                div()
                    .id(if is_right { "right-side" } else { "left-side" })
                    .size_full()
                    .track_focus(handle)
                    // Whatever is clicked acts on its own side.
                    .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                        if this.split.is_active != is_right {
                            this.activate(is_right, cx);
                            this.focus_main(window, cx);
                        }
                    }))
                    .child(view),
            )
        };
        let gap = px(6.);
        let left = side(self.chat.clone(), false, cx);
        let right = side(right, true, cx);
        let split = h_resizable("split")
            .with_state(&self.split.sizes)
            .with_handle_appearance(handle_appearance())
            .child(
                resizable_panel()
                    .size_range(NARROWEST..Pixels::MAX)
                    .child(div().size_full().pr(gap).child(left)),
            )
            .child(
                resizable_panel()
                    .size_range(NARROWEST..Pixels::MAX)
                    .child(div().size_full().pl(gap).child(right)),
            );
        Some(split.into_any_element())
    }

    pub(super) fn refresh_chats(&self, window: &mut Window, cx: &mut App) {
        for view in std::iter::once(&self.chat).chain(self.split.views()) {
            view.update(cx, |view, cx| view.refresh_text(window, cx));
        }
    }
}
