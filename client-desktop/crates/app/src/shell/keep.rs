//! Pinned and saved messages, and what a message asks for.

use gpui_kit::{AppContext, Context, Entity, Window, component::WindowExt};
use inupm_chat::Ask;
use inupm_domain::MessagePath;
use inupm_inbox::{SavedEvent, SavedView};
use inupm_ui::{notice, text, undo_button};

use super::{Place, Shell};
use crate::remote;

/// Identifies the notification that offers undo.
struct Unpinned;

impl Shell {
    /// The page of saved messages, once it was visited.
    pub fn saved(&self) -> Option<&Entity<SavedView>> {
        self.saved.as_ref()
    }

    pub fn open_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Saved, window, cx);
    }

    pub(super) fn ensure_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved.is_some() {
            return;
        }
        let saved = cx.new(|cx| SavedView::new(self.workspace.clone(), cx));
        self.subscriptions.push(
            cx.subscribe_in(&saved, window, |this, _, event, window, cx| match *event {
                SavedEvent::Open(path) => this.go_to_path(path, window, cx),
            }),
        );
        self.saved = Some(saved);
    }

    pub(crate) fn follow_ask(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            Ask::Forward(path) => self.open_forward(path, window, cx),
            Ask::OpenTask(task) => {
                self.open_task(task, false, window, cx);
                self.is_animated &= !window.last_input_was_keyboard();
            }
            Ask::Attach(path) => self.open_attach(path, window, cx),
            Ask::Detach(path) => self.detach(path, window, cx),
            Ask::AskApproval(path) => self.ask_approval_about(path, window, cx),
            Ask::OpenApproval(id) => {
                self.open_approval(id, false, window, cx);
                self.is_animated &= !window.last_input_was_keyboard();
            }
            Ask::MakeTask(path) => self.make_task(path, window, cx),
            Ask::Later(place, at) => self.send_later(place, at, window, cx),
            Ask::Run(place, command) => self.run_slash(place, command, window, cx),
            Ask::Writing(place) => {
                if let Some(remote) = remote::current(cx) {
                    remote.update(cx, |remote, cx| remote.write_at(place, cx));
                }
            }
            Ask::ShowScheduled => self.open_drafts(window, cx),
            Ask::ShowPicture(place, file) => self.show_picture(place, file, window, cx),
            Ask::OpenDoc(doc) => {
                self.uncover(window, cx);
                self.open_doc(doc, window, cx);
            }
            Ask::JoinCall(id) => self.join_call(id, window, cx),
            Ask::Call(chat) => self.call_in(chat, window, cx),
            Ask::CallBack(chat) => self.ask_to_call_back(chat, cx),
            Ask::ShowCall => self.open_call(window, cx),
            Ask::PlanMeeting(chat) => self.plan_meeting(chat, window, cx),
            Ask::OpenMeeting(id) => self.open_meeting(id, false, window, cx),
            Ask::JoinMeeting(id) => self.join_meeting(id, window, cx),
            Ask::Unpin(path) => self.unpin(path, window, cx),
            Ask::Visit(path) => {
                self.uncover(window, cx);
                self.go_to_path(path, window, cx);
            }
        }
    }

    /// Takes a pin away and offers to undo it.
    pub(super) fn unpin(&mut self, path: MessagePath, window: &mut Window, cx: &mut Context<Self>) {
        let pin = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.unpin(path)
        });
        let Some(pin) = pin else {
            return;
        };
        let shell = cx.weak_entity();
        let undo = notice(|| text("keep.unpinned"))
            .id1::<Unpinned>(("unpinned", path.id.0))
            .action(undo_button("undo-unpin", move |_, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.mark(cx, |workspace| workspace.restore_pin(pin));
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}
