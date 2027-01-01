//! What this window has on screen, for a workspace that holds only parts of what
//! was said, and what follows when the server puts something in its place.

use gpui_kit::{App, Context, Subscription, Window, component::WindowExt};
use inupm_docs::Side;
use inupm_domain::{ChatTab, ConversationId, MessagePath, OnScreen};
use inupm_ui::{notice, text};

use super::{Mode, Place, Shell, Subject, windows};
use crate::{
    panel::Panel,
    remote::{self, RemoteEvent},
};

/// Identifies the notification about a message that is not there any more.
struct Gone;

impl Shell {
    pub(super) fn follow_talk(window: &mut Window, cx: &mut Context<Self>) -> Vec<Subscription> {
        let this = cx.entity();
        let looks = cx.observe(&this, |this, _, cx| this.tell_looks(cx));
        let remote = remote::current(cx).map(|remote| {
            cx.subscribe_in(&remote, window, |this, _, event, window, cx| match event {
                RemoteEvent::Moved { from, to } => this.move_chat(*from, *to, window, cx),
                RemoteEvent::Missed(path) => this.miss(*path, window, cx),
                _ => {}
            })
        });
        std::iter::once(looks).chain(remote).collect()
    }

    fn looks(&self, cx: &App) -> Vec<OnScreen> {
        let mut looks: Vec<_> = self.on_screen().map(OnScreen::Chat).collect();
        if self.mode == Mode::Work {
            match self.place {
                Place::Threads => looks.push(OnScreen::Threads),
                Place::Saved => looks.push(OnScreen::Saved),
                Place::Inbox => {
                    let inbox = self.inbox.as_ref();
                    looks.extend(inbox.map(|it| OnScreen::Inbox(it.read(cx).filter())));
                }
                _ => {}
            }
        }
        if let Some((chat, message)) = self.shown_thread(cx) {
            looks.push(OnScreen::Thread(chat, message));
        }
        looks.extend(self.shown_details().map(OnScreen::Pins));
        let task = match &self.panel {
            Some(Panel::Task(panel)) if self.is_panel_open => Some(panel),
            _ => None,
        };
        let page = matches!(self.place, Place::Task(_)).then_some(self.task_page.as_ref());
        for panel in task.into_iter().chain(page.flatten()) {
            let panel = panel.read(cx);
            looks.push(OnScreen::Task(panel.task()));
            if panel.shows_history() {
                looks.push(OnScreen::History(panel.task()));
            }
        }
        looks.extend(self.shown_rule().map(OnScreen::Rule));
        let doc = self.doc().map(|doc| doc.read(cx));
        let doc = doc.filter(|doc| doc.side() == Some(Side::History));
        looks.extend(doc.map(|doc| OnScreen::DocHistory(doc.id())));
        if self.mode == Mode::Work {
            for id in self.on_screen() {
                if self.side_of(id, cx) == ChatTab::Tasks {
                    looks.push(OnScreen::TasksIn(id));
                }
            }
            if let Place::Tasks(scope) = self.place {
                let page = self.tasks.get(&scope);
                let project = page.and_then(|page| page.read(cx).shown_overview());
                looks.extend(project.map(OnScreen::Overview));
            }
        }
        looks
    }

    /// Tells the workspace what all windows show together, so it keeps that and
    /// loads what is missing.
    pub(super) fn tell_looks(&self, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).is_on_server() {
            return;
        }
        let mut looks = self.looks(cx);
        for shell in windows::others(cx) {
            looks.extend(shell.read(cx).looks(cx));
        }
        // The order says nothing, but another one must not count as news.
        looks.sort_unstable();
        looks.dedup();
        self.mark(cx, |data| data.look_at(looks));
    }

    /// Two people started the same conversation, and the server keeps one of
    /// them. Whoever has the other one open goes on in that.
    fn move_chat(
        &mut self,
        from: ConversationId,
        to: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let renamed = |place: &mut Place| {
            if *place == Place::Conversation(from) {
                *place = Place::Conversation(to);
            }
        };
        for places in [&mut self.back, &mut self.forward, &mut self.visited] {
            places.iter_mut().for_each(renamed);
        }
        self.visited.dedup();
        renamed(&mut self.place);
        if self.subject == Some(Subject::Conversation(from)) {
            self.subject = Some(Subject::Conversation(to));
        }
        windows::rename(from, to, cx);
        self.split.rename(from, to);
        if self.place == Place::Conversation(to) && self.beside() == Some(to) {
            self.drop_beside(to, cx);
        }
        let views: Vec<_> = std::iter::once(&self.chat)
            .chain(self.split.views())
            .cloned()
            .collect();
        for view in views {
            if view.read(cx).conversation() == from {
                view.update(cx, |view, cx| view.show(to, window, cx));
            }
        }
        match self.panel {
            Some(Panel::Conversation(id)) if id == from => {
                self.panel = Some(Panel::Conversation(to));
            }
            Some(Panel::Thread(_)) => {
                if let Some((_, message)) = self.shown_thread(cx).filter(|it| it.0 == from) {
                    self.show_thread(to, message, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Somebody went to a message that was deleted meanwhile.
    fn miss(&mut self, path: MessagePath, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = self.is_on_screen(path.chat);
        let thread = self.shown_thread(cx);
        let is_in_thread = thread == Some((path.chat, path.parent.unwrap_or(path.id)));
        if !is_open && !is_in_thread {
            return;
        }
        for view in std::iter::once(&self.chat).chain(self.split.views()) {
            view.update(cx, |view, cx| view.stop_waiting_for(path.id, cx));
        }
        if is_in_thread && let Some(Panel::Thread(thread)) = &self.panel {
            thread.update(cx, |thread, _| thread.stop_waiting_for(path.id));
            if path.parent.is_none() {
                self.close_panel(false, window, cx);
            }
        }
        let words = notice(|| text("chat.message_gone")).id::<Gone>();
        window.push_notification(words.autohide(true), cx);
    }
}
