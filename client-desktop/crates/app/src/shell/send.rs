//! Messages and tasks that go to others, and messages that go to a task.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{App, AppContext, Context, SharedString, Window, component::WindowExt, px};
use inupm_chat::{AttachForm, ForwardForm, Parcel};
use inupm_domain::{Conversation, Destination, Message, MessagePath, TaskId};
use inupm_ui::{RoomyDialog, notice, text, text_with, undo_button};

use super::{Shell, conversations::Form};

/// Identify the notifications that offer undo.
struct Sent;
struct Attached;

impl Shell {
    /// Asks where a message goes.
    pub fn open_forward(&mut self, path: MessagePath, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(quote) = self.workspace.read(cx).quote_of(path) {
            self.open_parcel(Parcel::Message(quote), window, cx);
        }
    }

    /// Asks who should see a task.
    pub fn open_share(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.read(cx).task(task).is_some() {
            self.open_parcel(Parcel::Task(task), window, cx);
        }
    }

    pub(super) fn open_parcel(
        &mut self,
        parcel: Parcel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, confirm) = match parcel {
            Parcel::Message(_) => ("forward.title", "forward.send"),
            Parcel::Task(_) => ("share.title", "share.send"),
            Parcel::Doc(_) => ("doc.share_title", "share.send"),
        };
        let form = ForwardForm::new(self.workspace.clone(), parcel, window, cx);
        let (field, shell) = (form.clone(), cx.weak_entity());
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let answer = form.update(cx, |form, cx| form.answer(window, cx));
                let Some((parcel, to, note)) = answer else {
                    return false;
                };
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.send(parcel, to, &note, window, cx));
                true
            }),
        }
        .open(window, cx);
    }

    fn send(
        &mut self,
        parcel: Parcel,
        to: Destination,
        note: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let said = match parcel {
            Parcel::Message(_) => "forward.sent",
            Parcel::Task(_) => "share.sent",
            Parcel::Doc(_) => "doc.sent",
        };
        let sent = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            match parcel {
                Parcel::Message(quote) => workspace.forward(quote, to, note),
                Parcel::Task(task) => workspace.share_task(task, to, note),
                Parcel::Doc(doc) => workspace.share_doc(doc, to, note),
            }
        });
        let Some(path) = sent else {
            return;
        };
        let chat = self.workspace.read(cx).conversation(path.chat);
        let place = chat.map_or_default(Conversation::title);
        let shell = cx.weak_entity();
        let undo = notice(move || text_with(said, "place", &place))
            .id1::<Sent>(("sent", path.id.0))
            .action(undo_button("undo-forward", move |_, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.mark(cx, |workspace| workspace.delete_message(path).is_some());
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Asks which task a message is about.
    pub(super) fn open_attach(
        &mut self,
        path: MessagePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = self.workspace.read(cx).message_at(path);
        if !message.is_some_and(Message::is_free_for_task) {
            return;
        }
        let (workspace, shell) = (self.workspace.clone(), cx.weak_entity());
        let form = cx.new(|cx| {
            let pick = move |task, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.attach(path, task, window, cx));
            };
            AttachForm::new(workspace, path, pick, window, cx)
        });
        let is_new = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                form.update(cx, |form, cx| form.focus(window, cx));
            }
            dialog.w(px(568.)).roomy(text("attach.title"), form.clone())
        });
    }

    fn attach(
        &mut self,
        path: MessagePath,
        task: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_linked = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.link_task(path.chat, path.id, task)
        });
        if is_linked {
            self.offer_undo("attach.done", path, task, window, cx);
        }
    }

    /// Takes a message off its task.
    pub(super) fn detach(
        &mut self,
        path: MessagePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = self.workspace.read(cx).message_at(path);
        let Some(task) = message.and_then(|message| message.task) else {
            return;
        };
        let is_unlinked = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.unlink_task(path.chat, path.id, task)
        });
        if is_unlinked {
            self.offer_undo("attach.undone", path, task, window, cx);
        }
    }

    fn offer_undo(
        &mut self,
        said: &'static str,
        path: MessagePath,
        task: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.workspace.read(cx).task(task);
        let key = key.map_or_default(|task| task.key.to_string());
        let shell = cx.weak_entity();
        let was_attached = said == "attach.done";
        let undo = notice(move || text_with(said, "key", &key))
            .id1::<Attached>(("attached", path.id.0))
            .action(undo_button("undo-attach", move |_, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.mark(cx, |workspace| {
                        if was_attached {
                            return workspace.undo_link(path.chat, path.id, task);
                        }
                        workspace.relink_task(path.chat, path.id, task);
                        true
                    });
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}
