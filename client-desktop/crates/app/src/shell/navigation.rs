//! The history of places, and where the keyboard goes on the way.

use gpui_kit::{
    Action, App, Context, Div, Focusable, InteractiveElement, KeyContext, Keystroke, Subscription,
    Window, base::actions::Cancel, component::WindowExt,
};
use inupm_chat::FindInChat;
use inupm_domain::{
    ChatTab, ConversationId, DocId, MessageId, MessagePath, Permission, ProjectId, TaskId,
};
use inupm_tasks::Scope;
use inupm_ui::ShowPerson;

use super::{Shell, session::is_there};
use crate::{
    BrowseChannels, CloseView, GoBack, GoForward, NewChat, NextConversation, OpenLatestNews,
    OpenThreads, PreviousConversation, ShowDocs, ShowFiles, ShowMessages, ShowTasks, ToggleQuiet,
    ToggleSidebar, ToggleUnreadOnly, panel::Panel,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Work,
    Office,
}

/// A destination in the work surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Conversation(ConversationId),
    Inbox,
    Tasks(Scope),
    /// The files of a project.
    Files(ProjectId),
    /// The documents of a project.
    Docs(ProjectId),
    /// The side of a conversation with its files. Nobody goes there: it is a
    /// part of the conversation that keeps how it looked.
    ChatFiles(ConversationId),
    /// The same for its documents.
    ChatDocs(ConversationId),
    Doc(DocId),
    /// Only in a window of its own.
    Task(TaskId),
    Settings,
    Search,
    Channels,
    Saved,
    Drafts,
    Approvals,
    Goals,
    Threads,
    /// The rules that run by themselves.
    Automation,
    Apps,
    Members,
    /// Every project that people share.
    Projects,
    /// Checking in and out.
    Attendance,
    /// The deals, for whoever may see them.
    Sales,
    /// The call that the current member is in.
    Call,
}

impl Shell {
    pub fn open_conversation(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(Place::Conversation(id), window, cx);
    }

    pub fn go_to_message(
        &mut self,
        conversation: ConversationId,
        message: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_messages(conversation, window, cx);
        let view = self.view_of(conversation).clone();
        view.update(cx, |chat, cx| chat.point_to(message, cx));
    }

    /// Goes to a message in its conversation, or to a reply in its thread.
    pub fn go_to_path(&mut self, path: MessagePath, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).is_visible(path.chat) {
            return;
        }
        let first = path.parent.unwrap_or(path.id);
        self.go_to_message(path.chat, first, window, cx);
        if path.parent.is_some() {
            self.open_thread(path.chat, first, false, window, cx);
            self.reveal_reply(path.id, cx);
        }
        self.is_animated = false;
    }

    pub(super) fn go(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open_to_me(place, cx) {
            return;
        }
        self.drop_new_workspace();
        if let Place::Conversation(id) = place
            && self.go_in_split(id, window, cx)
        {
            return;
        }
        if place != self.place {
            self.back.push(self.place);
            self.forward.clear();
        }
        self.arrive(place, window, cx);
    }

    pub(super) fn arrive(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if place != self.place {
            self.leave_doc(cx);
            self.finish_settings(cx);
            if self.back.last() == Some(&place) {
                // What was in between is gone.
                self.back.pop();
            }
        }
        let before: Vec<_> = self.on_screen().collect();
        // These pages need the width, and none of their parts belong to a panel.
        if matches!(
            place,
            Place::Settings
                | Place::Search
                | Place::Channels
                | Place::Saved
                | Place::Drafts
                | Place::Apps
                | Place::Members
                | Place::Projects
                | Place::Attendance
                | Place::Sales
                | Place::Call
        ) && self.is_panel_open
        {
            self.close_panel(false, window, cx);
        }
        self.is_animated = false;
        self.mode = Mode::Work;
        self.show_office(window, cx);
        self.place = place;
        self.visited.retain(|visited| *visited != place);
        self.visited.insert(0, place);
        if let Place::Conversation(id) = place {
            // Coming to the left, it leaves the right.
            self.drop_beside(id, cx);
            self.settle_side(id, cx);
        }
        self.turn(&before, cx);
        self.drop_strays(window, cx);
        self.mark_sides(cx);
        if let Place::Conversation(id) = place {
            self.enter_conversation(id, cx);
            self.chat.update(cx, |chat, cx| chat.show(id, window, cx));
            self.show_chat_page(id, window, cx);
        }
        if let Place::Task(task) = place {
            self.ensure_task_page(task, window, cx);
        }
        if let Place::Tasks(scope) = place {
            self.ensure_tasks(scope, window, cx);
        }
        self.ensure_page(place, window, cx);
        if place == Place::Inbox {
            self.ensure_inbox(window, cx);
        }
        if place == Place::Saved {
            self.ensure_saved(window, cx);
        }
        if place == Place::Drafts {
            self.ensure_drafts(window, cx);
        }
        if place == Place::Approvals {
            self.ensure_approvals(window, cx);
        }
        self.ensure_manage(place, window, cx);
        if place == Place::Goals {
            self.ensure_goals(window, cx);
        }
        if place == Place::Threads {
            self.ensure_threads(window, cx);
        }
        if place == Place::Settings {
            self.ensure_settings(window, cx);
        }
        if place == Place::Search {
            self.ensure_search(window, cx);
        }
        if place == Place::Channels {
            self.ensure_channels(window, cx);
        }
        if place == Place::Call {
            self.ensure_call(cx);
        }
        self.watch_call(window, cx);
        self.dress(window, cx);
        self.come_back(cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Focus must always be on something visible, or shortcuts stop working.
    pub(super) fn focus_main(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_cover(window, cx) {
            return;
        }
        if self.mode == Mode::Work && (self.focus_page(window, cx) || self.focus_manage(window, cx))
        {
            return;
        }
        match (self.mode, &self.office, self.here()) {
            (Mode::Office, Some(office), _) => office.focus_handle(cx).focus(window, cx),
            (Mode::Work, _, Place::Conversation(_)) => {
                self.active_chat()
                    .clone()
                    .update(cx, |chat, cx| chat.focus(window, cx));
            }
            (Mode::Work, _, Place::Task(_)) => self.focus_task_page(window, cx),
            (Mode::Work, _, Place::Call) => self.focus_call(window, cx),
            (Mode::Work, _, Place::Tasks(scope)) if self.tasks.contains_key(&scope) => {
                self.tasks[&scope].focus_handle(cx).focus(window, cx);
            }
            (Mode::Work, _, Place::Inbox) if self.inbox.is_some() => {
                if let Some(inbox) = &self.inbox {
                    inbox.focus_handle(cx).focus(window, cx);
                }
            }
            (Mode::Work, _, Place::Saved) if self.saved.is_some() => {
                if let Some(saved) = &self.saved {
                    saved.focus_handle(cx).focus(window, cx);
                }
            }
            (Mode::Work, _, Place::Drafts) if self.drafts.is_some() => {
                if let Some(drafts) = &self.drafts {
                    drafts.focus_handle(cx).focus(window, cx);
                }
            }
            (Mode::Work, _, Place::Approvals) if self.approvals.is_some() => {
                if let Some(approvals) = &self.approvals {
                    approvals.focus_handle(cx).focus(window, cx);
                }
            }
            (Mode::Work, _, Place::Goals) if self.goals.is_some() => {
                if let Some(goals) = &self.goals {
                    goals.focus_handle(cx).focus(window, cx);
                }
            }
            (Mode::Work, _, Place::Threads) if self.threads.is_some() => {
                if let Some(threads) = &self.threads {
                    threads.focus_handle(cx).focus(window, cx);
                }
            }
            (Mode::Work, _, Place::Settings) if self.settings.is_some() => {
                if let Some(settings) = &self.settings {
                    settings.focus_handle(cx).focus(window, cx);
                }
            }
            (Mode::Work, _, Place::Search) if self.search.is_some() => {
                if let Some(search) = &self.search {
                    search.update(cx, |search, cx| search.focus(window, cx));
                }
            }
            (Mode::Work, _, Place::Channels) if self.channels.is_some() => {
                if let Some(channels) = &self.channels {
                    channels.update(cx, |channels, cx| channels.focus(window, cx));
                }
            }
            _ => self.focus.focus(window, cx),
        }
    }

    /// Follows the keyboard when it leaves the shell. A notification lies outside
    /// of it, and the shortcuts have to work from there too.
    pub(super) fn keep_keyboard(window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        let (this, own) = (cx.weak_entity(), window.window_handle());
        let shortcuts = cx.intercept_keystrokes(move |event, window, cx| {
            let keys = event.keystroke.modifiers;
            if window.window_handle() != own || !(keys.secondary(cx) || keys.alt) {
                return;
            }
            let Some(shell) = this.upgrade().map(|this| this.read(cx).focus.clone()) else {
                return;
            };
            if let Some(action) = outer_shortcut(&event.keystroke, window, cx) {
                shell.dispatch_action(&*action, window, cx);
                cx.stop_propagation();
            }
        });
        Subscription::join(cx.on_focus_lost(window, Self::recover_focus), shortcuts)
    }

    /// Takes the keyboard when the element that had it is gone, for example a
    /// button in a notification. An open dialog looks after itself.
    pub(super) fn recover_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let nearest = window.focus_lost_restore_target(cx);
        let lost = window.focused(cx);
        // A dialog that closes gives the keyboard back by itself, a little later.
        if lost.is_none()
            && let Some(nearest) = &nearest
            && !self.focus.contains(nearest, window)
        {
            return;
        }
        let chat = self.active_chat().clone();
        // An element that made its own handle took it along.
        if let Some(lost) = lost {
            chat.update(cx, |chat, cx| chat.note_lost_focus(&lost, cx));
        }
        // The shell surrounds everything, so it is no place to go on from.
        match nearest.filter(|nearest| *nearest != self.focus) {
            Some(nearest) => nearest.focus(window, cx),
            None => self.focus_main(window, cx),
        }
        chat.update(cx, |chat, cx| chat.leave_rest(window, cx));
        // The panel itself shows no focus, but a thread has a place for it.
        if self.panel_focus.is_focused(window)
            && let Some(Panel::Thread(thread)) = &self.panel
        {
            thread.update(cx, |thread, cx| thread.focus(window, cx));
        }
    }

    /// Whether the current member may go to a place. A change of role or of the
    /// people in a channel can close one that was visited before.
    pub(super) fn is_open_to_me(&self, place: Place, cx: &App) -> bool {
        matches!(place, Place::Task(_) | Place::Call) || is_there(place, self.workspace.read(cx))
    }

    /// Forgets places that are out of reach, and steps that would lead nowhere
    /// else.
    pub(super) fn trim_history(&mut self, cx: &App) {
        let data = self.workspace.read(cx);
        let is_there = |place: &Place| match *place {
            Place::Conversation(id) => data.is_visible(id),
            Place::Doc(id) => data.doc(id).is_some(),
            Place::Goals => data.can_set_goals(),
            Place::Automation => data.may(Permission::MakeRules),
            Place::Apps | Place::Projects | Place::Attendance | Place::Sales => {
                is_there(*place, data)
            }
            _ => true,
        };
        self.visited.retain(is_there);
        self.keep_steps(is_there);
    }

    /// Leaves out steps of the history, and what would lead nowhere else then.
    pub(super) fn keep_steps(&mut self, is_there: impl Fn(&Place) -> bool) {
        for places in [&mut self.back, &mut self.forward] {
            let count = places.len();
            places.retain(&is_there);
            if places.len() < count {
                places.dedup();
                places.pop_if(|last| *last == self.place);
            }
        }
    }

    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step_beside(true, window, cx) {
            return;
        }
        while let Some(place) = self.back.pop() {
            if self.is_open_to_me(place, cx) {
                self.forward.push(self.place);
                self.arrive(place, window, cx);
                return;
            }
        }
    }

    pub(super) fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step_beside(false, window, cx) {
            return;
        }
        while let Some(place) = self.forward.pop() {
            if self.is_open_to_me(place, cx) {
                self.back.push(self.place);
                self.arrive(place, window, cx);
                return;
            }
        }
    }

    pub(super) fn step_conversation(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = self.base(cx);
        // The other side keeps what it shows.
        let is_other = |id| self.is_on_screen(id) && here != Place::Conversation(id);
        let ids = self.listed(cx).map(|chat| chat.id);
        let ids: Vec<ConversationId> = ids.filter(|id| !is_other(*id)).collect();
        let current = ids.iter().position(|id| here == Place::Conversation(*id));
        let next = match (current, forward) {
            (Some(ix), true) => ids.get(ix + 1),
            (Some(ix), false) => ix.checked_sub(1).and_then(|ix| ids.get(ix)),
            (None, _) => ids.first(),
        };
        if let Some(&id) = next {
            self.open_conversation(id, window, cx);
        }
    }

    /// Goes somewhere by a shortcut. A menu or a popover does not close when it
    /// loses the keyboard, so it has to be told first.
    pub(super) fn after_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let is_in_menu = window
            .context_stack()
            .iter()
            .any(|context| context.contains("PopupMenu") || context.contains("PopoverContent"));
        if is_in_menu {
            window.dispatch_action(Box::new(Cancel), cx);
            cx.defer_in(window, |_, window, cx| {
                // The menu gives the keyboard back once it has closed.
                cx.defer_in(window, then);
            });
        } else {
            then(self, window, cx);
        }
    }

    /// The shortcuts that go through the history and the conversations.
    pub(super) fn listen_for_navigation(root: Div, cx: &Context<Self>) -> Div {
        let root = Self::listen_for_calls(root, cx);
        root.on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
            this.toggle_sidebar(window, cx);
        }))
        .on_action(cx.listener(|this, _: &FindInChat, window, cx| {
            this.find_in_chat(window, cx);
        }))
        .on_action(cx.listener(|this, _: &GoBack, window, cx| {
            this.after_menu(window, cx, Self::go_back);
        }))
        .on_action(cx.listener(|this, _: &GoForward, window, cx| {
            this.after_menu(window, cx, Self::go_forward);
        }))
        .on_action(cx.listener(|this, _: &PreviousConversation, window, cx| {
            this.after_menu(window, cx, |this, window, cx| {
                this.step_conversation(false, window, cx);
            });
        }))
        .on_action(cx.listener(|this, _: &NextConversation, window, cx| {
            this.after_menu(window, cx, |this, window, cx| {
                this.step_conversation(true, window, cx);
            });
        }))
        .on_action(cx.listener(|this, _: &NewChat, window, cx| {
            this.after_menu(window, cx, Self::open_new_chat);
        }))
        .on_action(cx.listener(|this, _: &BrowseChannels, window, cx| {
            this.after_menu(window, cx, Self::open_channels);
        }))
        .on_action(cx.listener(|this, _: &OpenThreads, window, cx| {
            this.after_menu(window, cx, Self::open_threads);
        }))
        .on_action(cx.listener(|this, _: &OpenLatestNews, window, cx| {
            this.after_menu(window, cx, Self::open_latest_news);
        }))
        .on_action(cx.listener(|this, _: &ToggleQuiet, _, cx| this.toggle_quiet(cx)))
        .on_action(cx.listener(|this, show: &ShowPerson, window, cx| {
            this.show_person(show.member, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CloseView, window, cx| {
            this.close_view(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleUnreadOnly, window, cx| {
            this.toggle_unread_only(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShowMessages, window, cx| {
            this.show_tab(ChatTab::Messages, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShowFiles, window, cx| {
            this.show_tab(ChatTab::Files, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShowDocs, window, cx| {
            this.show_tab(ChatTab::Docs, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShowTasks, window, cx| {
            this.show_tab(ChatTab::Tasks, window, cx);
        }))
    }
}

/// What a key means to the shell while something outside of it has the
/// keyboard. A dialog keeps its keys to itself.
fn outer_shortcut(keys: &Keystroke, window: &mut Window, cx: &mut App) -> Option<Box<dyn Action>> {
    let stack = window.context_stack();
    let is_inside = stack.iter().any(|context| context.contains("Shell"));
    if is_inside || window.has_active_dialog(cx) {
        return None;
    }
    let shell = KeyContext::parse("Shell").ok()?;
    let keymap = cx.key_bindings();
    let (found, _) = keymap
        .borrow()
        .bindings_for_input(std::slice::from_ref(keys), &[shell]);
    // One without a context works everywhere as it is.
    let bound = found.iter().find(|it| it.predicate().is_some());
    bound.map(|binding| binding.action().boxed_clone())
}
