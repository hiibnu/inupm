use std::collections::HashMap;

use gpui_kit::{
    AnyElement, App, AppContext, ClipboardItem, Context, Div, Entity, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, SharedString, Stateful, Styled, Subscription,
    TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Sizable, WindowExt,
        button::Button,
        h_flex,
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder,
};
use inupm_domain::{
    ApprovalId, Attachment, CallId, Capability, ConversationId, DocId, FileId, FilePlace,
    MeetingId, Message, MessageId, MessagePath, Moment, Pin, SendPlace, TalkPlace, TaskId,
    Workspace,
};
use inupm_ui::{files::FileGroup, message_words, notice, text, text_with};

use crate::{
    AskApproval, AttachToTask, Composer, ComposerEvent, DeleteMessage, DocSlip, EditMessage,
    ForwardMessage, MESSAGE_CONTEXT, MakeTask, MarkUnread, PinMessage, QuoteCard, ReplyInThread,
    SaveMessage, SlashCommand,
    approval_slip::{approval_slip, unseen_slip},
    message_row::{Mark, MessageRow},
    reactions::{Reactable, ReactionPicker, TOOL, reaction_row},
    task_slip::{TaskSlip, gone_slip},
};

/// Identifies the notification about a deleted message.
struct Deleted;

/// Fields that change a message where it stands. Several can be open, so
/// nothing typed is lost by starting another.
pub type Editors = HashMap<MessageId, OpenEdit>;

pub struct OpenEdit {
    path: MessagePath,
    pub field: Entity<Composer>,
    _events: Subscription,
}

/// What a message asks of whoever owns the view it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Pass this message on.
    Forward(MessagePath),
    /// Go to the original of a forwarded message.
    Visit(MessagePath),
    /// Take a pin away, which concerns everyone and can be undone.
    Unpin(MessagePath),
    OpenTask(TaskId),
    /// Turn this message into a task.
    MakeTask(MessagePath),
    /// Find the task that this message is about.
    Attach(MessagePath),
    /// Take this message off its task.
    Detach(MessagePath),
    /// Ask people to agree to what this message says.
    AskApproval(MessagePath),
    OpenApproval(ApprovalId),
    /// Keep the draft of this place for later, or ask when if there is no time.
    Later(SendPlace, Option<Moment>),
    /// Do what the command in the draft of this place asks for.
    Run(SendPlace, SlashCommand),
    /// Somebody writes a new message there.
    Writing(TalkPlace),
    /// Show the messages that wait for their time.
    ShowScheduled,
    /// Show a picture large.
    ShowPicture(FilePlace, FileId),
    OpenDoc(DocId),
    /// Call in this conversation, or join who talks there.
    Call(ConversationId),
    /// Ask the other person to call back.
    CallBack(ConversationId),
    /// Go to the call that the current member is in.
    ShowCall,
    /// One that runs, also that of a meeting.
    JoinCall(CallId),
    PlanMeeting(ConversationId),
    OpenMeeting(MeetingId),
    JoinMeeting(MeetingId),
}

/// A view that shows messages and lets people act on them.
pub trait MessageHost: Sized + 'static {
    /// Whether hints about keys have no room.
    const IS_NARROW: bool;

    fn workspace(&self) -> &Entity<Workspace>;

    fn composer(&self) -> &Entity<Composer>;

    fn editors(&mut self) -> &mut Editors;

    /// The conversation these messages belong to.
    fn place(&self) -> ConversationId;

    /// Has the keyboard where nobody can write.
    fn closed_focus(&self) -> &FocusHandle;

    fn ask(ask: Ask, cx: &mut Context<Self>);

    /// Whether new messages can be written here. A thread can stay open where
    /// only some start one.
    fn can_write_here(&self, cx: &App) -> bool {
        self.workspace().read(cx).can_write(self.place())
    }

    /// Lets the news start at a message, if there is such a line here.
    fn unread_action() -> Option<fn(&mut Self, MessageId, &mut Context<Self>)> {
        None
    }

    /// What replying does here, if it opens a thread.
    fn reply_action() -> Option<fn(&mut Self, MessageId, &mut Context<Self>)> {
        None
    }

    /// Opens a field with the text of one's own message.
    fn edit(&mut self, path: MessagePath, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.editors().get(&path.id) {
            let editor = edit.field.clone();
            editor.update(cx, |editor, cx| editor.focus(window, cx));
            return;
        }
        let data = self.workspace().read(cx);
        let Some(message) = data
            .message_at(path)
            .filter(|message| data.is_mine(message) && data.can_write(path.chat))
        else {
            return;
        };
        let body = SharedString::from(&message.body);
        let needs_no_words = message.brings_something();
        let workspace = self.workspace().clone();
        let editor = cx.new(|cx| {
            Composer::new(workspace, window, cx)
                .in_chat(path.chat)
                .editing(body, Self::IS_NARROW, window, cx)
                .optional(needs_no_words)
        });
        let events = cx.subscribe_in(&editor, window, move |this, _, event, window, cx| {
            match event {
                ComposerEvent::Submitted(body, _) => {
                    let workspace = this.workspace().clone();
                    workspace.update(cx, |workspace, cx| {
                        if workspace.edit_message(path, body) {
                            cx.notify();
                        }
                    });
                }
                ComposerEvent::Cancelled => {}
                ComposerEvent::EditLast
                | ComposerEvent::Later(_)
                | ComposerEvent::Run(_)
                | ComposerEvent::Writing(_)
                | ComposerEvent::ShowPicture(..) => return,
            }
            this.editors().remove(&path.id);
            this.focus_composer(window, cx);
            cx.notify();
        });
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        let edit = OpenEdit {
            path,
            field: editor,
            _events: events,
        };
        self.editors().insert(path.id, edit);
        cx.notify();
    }

    /// Follows changes made in another view: an untouched field shows the
    /// newer text, and the field of a deleted message closes.
    fn follow_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace().clone();
        self.editors().retain(|_, edit| {
            let message = workspace.read(cx).message_at(edit.path);
            let Some(message) = message.filter(|message| !message.is_deleted) else {
                return false;
            };
            let field = edit.field.read(cx);
            if !field.is_changed(cx) && *field.draft(cx) != *message.body {
                let body = SharedString::from(&message.body);
                edit.field
                    .update(cx, |field, cx| field.rebase(body, window, cx));
            }
            true
        });
    }

    /// Updates the text that open fields hold outside `render`.
    fn refresh_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for edit in self.editors().values() {
            edit.field.update(cx, |field, cx| {
                field.set_placeholder(text("chat.edit_label"), window, cx);
            });
        }
    }

    /// Deletes one's own message and offers to undo it.
    fn delete(&mut self, path: MessagePath, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace().clone();
        let deleted = workspace.update(cx, |workspace, cx| {
            let deleted = workspace.delete_message(path)?;
            cx.notify();
            Some(deleted)
        });
        let Some(deleted) = deleted else {
            return;
        };
        self.editors().remove(&path.id);
        self.focus_composer(window, cx);
        let undo = notice(|| text("chat.deleted"))
            .id1::<Deleted>(("deleted", path.id.0))
            .action(move |_, _, cx| {
                let (workspace, deleted) = (workspace.clone(), deleted.clone());
                Button::new("undo-delete")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("task.undo"))
                    .on_click(cx.listener(move |note, _, window, cx| {
                        workspace.update(cx, |workspace, cx| {
                            workspace.restore_message(&deleted);
                            cx.notify();
                        });
                        note.dismiss(window, cx);
                    }))
            })
            .autohide(true);
        window.push_notification(undo, cx);
    }

    fn keep(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Workspace) -> bool) {
        self.workspace().clone().update(cx, |workspace, cx| {
            if edit(workspace) {
                cx.notify();
            }
        });
    }

    fn toggle_pin(&mut self, path: MessagePath, cx: &mut Context<Self>) {
        if self.workspace().read(cx).pin_of(path).is_some() {
            Self::ask(Ask::Unpin(path), cx);
        } else {
            self.keep(cx, |data| data.pin(path));
        }
    }

    fn toggle_saved(&mut self, path: MessagePath, cx: &mut Context<Self>) {
        self.keep(cx, |data| data.unsave(path).is_some() || data.save(path));
    }

    /// A message that was acted on may be gone, so the keyboard returns to a
    /// place that stays.
    fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_write_here(cx) {
            self.composer()
                .update(cx, |composer, cx| composer.focus(window, cx));
        } else {
            self.closed_focus().focus(window, cx);
        }
    }
}

/// Whoever shows a message. It may be rendering, so nothing here reads it.
pub struct Host<V> {
    pub view: Entity<V>,
    pub workspace: Entity<Workspace>,
    /// The open field for this message.
    pub editor: Option<Entity<Composer>>,
}

/// Fills in the state and the controls of a message, and wraps it with its
/// shortcuts and its menu.
pub fn message_block<V: MessageHost>(
    row: MessageRow,
    id: impl Into<gpui_kit::ElementId>,
    path: MessagePath,
    message: &Message,
    host: Host<V>,
    cx: &App,
) -> AnyElement {
    let block = gpui_kit::div().id(id).w_full();
    if message.is_deleted {
        return block.test_support().child(row).into_any_element();
    }
    let Host {
        view,
        workspace,
        editor,
    } = host;
    let target = Reactable::Message(path);
    let reactions = reaction_row(&workspace, target, &message.reactions, cx);
    let row = match reactions {
        Some(reactions) => row.reactions(reactions),
        None => row,
    };
    let place = FilePlace::Message(path);
    let group = |files: &[Attachment]| {
        let view = view.clone();
        FileGroup::new(&workspace, place, files, move |place, file, _, cx| {
            view.update(cx, |_, cx| V::ask(Ask::ShowPicture(place, file), cx));
        })
    };
    let data = workspace.read(cx);
    let mut row = row.marks(marks(message, path, data));
    if !message.files.is_empty() {
        row = row.files(group(&message.files));
    }
    if let Some(quote) = &message.quote {
        let mut card = QuoteCard::new(quote, data);
        if !quote.files.is_empty() {
            card = card.files(group(&quote.files));
        }
        // One that is not here is loaded on the way. Whether it is still there
        // shows then.
        let source = quote.source();
        let source = source.filter(|it| data.can_visit(*it));
        row = row.quote(if let Some(source) = source {
            let view = view.clone();
            let id = format!("quote-{}", path.id.0);
            card.on_open(id, move |_, cx| {
                view.update(cx, |_, cx| V::ask(Ask::Visit(source), cx));
            })
        } else {
            card
        });
    }
    let can_write = data.can_write(path.chat);
    // What was being changed waits until writing is possible again.
    if let Some(editor) = editor.filter(|_| can_write) {
        // Letters typed in the field must not act on the message.
        return block
            .test_support()
            .child(row.editor(editor))
            .into_any_element();
    }

    let actions = Actions {
        host: view,
        path,
        body: if message.brings_something() {
            message_words(message).into_owned().into()
        } else {
            (&message.body).into()
        },
        reach: if can_write && data.is_mine(message) {
            Reach::Change
        } else if can_write && data.can_delete(path.chat, message) {
            Reach::Delete
        } else {
            Reach::Read
        },
        can_write,
        // The request stands where the message does.
        can_ask: can_write && (path.parent.is_some() || data.can_post(path.chat)),
        about: About::of(message, data),
        is_pinned: data.can_pin(path).then(|| data.pin_of(path).is_some()),
        is_saved: message.is_posted().then(|| data.is_saved(path)),
        // On a server a card without words has nothing to pass on.
        has_words_to_pass: (message.asked.is_none() && message.doc.is_none())
            || data.quote_of(path).is_some(),
        offered: NEEDED.map(|what| data.offers(what).then_some(what)),
    };
    let menu = {
        let actions = actions.clone();
        move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| actions.fill(menu)
    };
    let can_react = can_write && data.offers(Capability::Reactions);
    let react = (can_react && message.is_posted())
        .then(|| ReactionPicker::new(&workspace, target, &message.reactions, cx));
    let toolbar = h_flex().gap_1().children(react).child(
        Button::new(("more", path.id.0))
            .outline()
            .small()
            .size(TOOL)
            .bg(cx.theme().popover)
            .border_color(cx.theme().border)
            .icon(gpui_kit::component::IconName::Ellipsis)
            .accessibility_label(text("chat.more"))
            .tooltip(text("chat.more"))
            .dropdown_menu(menu.clone()),
    );
    actions
        .listen(block.key_context(MESSAGE_CONTEXT))
        .test_support()
        .child(row.toolbar(toolbar))
        .context_menu(menu)
        .into_any_element()
}

/// What people did with a message besides answering it.
fn marks(message: &Message, path: MessagePath, data: &Workspace) -> Vec<Mark> {
    // Without words there is no text that could say that it was edited.
    let brought = |icon, label: &str| Mark {
        icon,
        label: if message.is_edited && message.body.is_empty() {
            format!("{} {}", text(label), text("chat.edited")).into()
        } else {
            text(label)
        },
    };
    let forwarded = message.quote.as_ref();
    let forwarded = forwarded.map(|_| brought(AppIcon::Forward, "forward.mark"));
    let shared = message.shared.as_ref();
    let shared = shared.map(|_| brought(AppIcon::ListTodo, "share.mark"));
    let asked = message.asked.as_ref().filter(|it| !it.is_unseen());
    let asked = asked.map(|_| brought(AppIcon::Stamp, "approval.mark"));
    let doc = message.doc.as_ref().filter(|it| !it.is_unseen());
    let doc = doc.map(|_| brought(AppIcon::NotebookText, "doc.mark"));
    let pinned = data.pin_of(path).map(|pin| Mark {
        icon: AppIcon::Pin,
        label: pinned_by(pin, data),
    });
    let saved = data.is_saved(path).then(|| Mark {
        icon: AppIcon::Bookmark,
        label: text("keep.saved"),
    });
    // In the conversation the line below the text leads to the thread.
    let echoed = path.parent.and_then(|_| data.twin(path));
    let echoed = echoed.map(|_| Mark {
        icon: AppIcon::Hash,
        label: text("thread.also_in_chat"),
    });
    [echoed, forwarded, shared, asked, doc, pinned, saved]
        .into_iter()
        .flatten()
        .collect()
}

pub fn pinned_by(pin: Pin, data: &Workspace) -> SharedString {
    if pin.by == data.me() {
        return text("keep.pinned_by_you");
    }
    let name = data.member(pin.by).map_or("", |member| member.first_name());
    text_with("keep.pinned_by", "name", name)
}

/// The card of a message: its task or what it asks for, also while a task is
/// deleted.
pub fn task_card<V: MessageHost>(
    message: &Message,
    data: &Workspace,
    is_target: bool,
    view: &WeakEntity<V>,
    cx: &App,
) -> Option<AnyElement> {
    let view = view.clone();
    let ask = move |ask, cx: &mut App| {
        // An error means the view closed.
        _ = view.update(cx, |_, cx| V::ask(ask, cx));
    };
    brought_card(message, data, is_target, ask, cx)
}

/// [`task_card`] for a page that has no [`MessageHost`].
pub fn brought_card(
    message: &Message,
    data: &Workspace,
    is_target: bool,
    ask: impl Fn(Ask, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let is_target = is_target && message.body.is_empty();
    if let Some(task) = message.task.and_then(|task| data.task(task)) {
        let slip = TaskSlip::new(task, data.member(task.owner), data)
            .target(is_target)
            .on_open(move |task, _, cx| ask(Ask::OpenTask(task), cx));
        return Some(slip.into_any_element());
    }
    if let Some(asked) = &message.asked {
        let Some(approval) = data.approval(asked.id) else {
            return Some(unseen_slip(message.id, is_target, cx).into_any_element());
        };
        let open = move |id, _: &mut Window, cx: &mut App| ask(Ask::OpenApproval(id), cx);
        return Some(approval_slip(approval, data, is_target, open, cx).into_any_element());
    }
    if let Some(doc) = &message.doc {
        let slip = DocSlip::new(doc, data)
            .target(is_target)
            .on_open(move |doc, _, cx| ask(Ask::OpenDoc(doc), cx));
        if data.doc(doc.id).is_none() {
            let gone = div().id(("doc-gone", message.id.0)).test_support();
            return Some(gone.w_full().child(slip).into_any_element());
        }
        return Some(slip.into_any_element());
    }
    let shared = message.shared.as_ref()?;
    Some(gone_slip(message.id, shared, is_target, cx).into_any_element())
}

/// The task a message is about.
#[derive(Clone, Debug, PartialEq, Eq)]
enum About {
    Nothing,
    /// It can be taken off the task with this key.
    Task(SharedString),
    /// It was sent for its card, so it stays with it.
    Shared,
}

impl About {
    fn of(message: &Message, data: &Workspace) -> Self {
        if message.brings_card() {
            return Self::Shared;
        }
        let task = message.task.and_then(|task| data.task(task));
        task.map_or(Self::Nothing, |task| Self::Task((&task.key).into()))
    }
}

/// How far the current member may go with a message.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Reach {
    Read,
    /// What a rule or an app said can go away, but nobody rewrites it.
    Delete,
    /// Change it, and delete it too.
    Change,
}

/// What can be done to one message, for its menu and its shortcuts.
struct Actions<V> {
    host: Entity<V>,
    path: MessagePath,
    body: SharedString,
    reach: Reach,
    can_write: bool,
    can_ask: bool,
    about: About,
    /// `None` where it cannot be pinned.
    is_pinned: Option<bool>,
    /// `None` if it was not sent, so it cannot be passed on either.
    is_saved: Option<bool>,
    has_words_to_pass: bool,
    /// Which of [`NEEDED`] the workspace knows, see [`Workspace::offers`].
    offered: [Option<Capability>; NEEDED.len()],
}

/// What some of the entries need.
const NEEDED: [Capability; 5] = [
    Capability::Threads,
    Capability::TaskLinks,
    Capability::Approvals,
    Capability::Pins,
    Capability::Forwarding,
];

// Derived, this would ask for a view that can be cloned.
impl<V> Clone for Actions<V> {
    fn clone(&self) -> Self {
        Self {
            host: self.host.clone(),
            path: self.path,
            body: self.body.clone(),
            about: self.about.clone(),
            ..*self
        }
    }
}

impl<V: MessageHost> Actions<V> {
    fn offers(&self, what: Capability) -> bool {
        self.offered.contains(&Some(what))
    }

    /// A message holds one task at most.
    fn can_hold_task(&self) -> bool {
        self.about == About::Nothing && self.offers(Capability::TaskLinks)
    }

    /// The key of the task it can be taken off.
    fn detachable(&self) -> Option<&SharedString> {
        match &self.about {
            About::Task(key) if self.offers(Capability::TaskLinks) => Some(key),
            _ => None,
        }
    }

    /// Whether people can be asked to agree to it, right where it was said.
    fn can_ask(&self) -> bool {
        let is_said = self.is_saved.is_some() && self.about != About::Shared;
        self.can_ask && is_said && self.offers(Capability::Approvals)
    }

    /// Whether it is saved, where that can be changed.
    fn is_saved(&self) -> Option<bool> {
        self.is_saved.filter(|_| self.offers(Capability::Pins))
    }

    fn can_forward(&self) -> bool {
        self.is_saved.is_some() && self.has_words_to_pass && self.offers(Capability::Forwarding)
    }

    fn reply_action(&self) -> Option<fn(&mut V, MessageId, &mut Context<V>)> {
        V::reply_action().filter(|_| self.can_write && self.offers(Capability::Threads))
    }

    /// Only what was sent can be news.
    fn unread_action(&self) -> Option<fn(&mut V, MessageId, &mut Context<V>)> {
        V::unread_action().filter(|_| self.can_write && self.is_saved.is_some())
    }

    fn item(
        &self,
        label: &str,
        run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> PopupMenuItem {
        self.named_item(text(label), run)
    }

    fn named_item(
        &self,
        label: SharedString,
        run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> PopupMenuItem {
        let host = self.host.clone();
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            host.update(cx, |host, cx| run(host, window, cx));
        })
    }

    fn fill(&self, menu: PopupMenu) -> PopupMenu {
        let path = self.path;
        let body = self.body.clone();
        menu.when_some(self.reply_action(), |menu, reply| {
            menu.item(self.item("chat.reply_in_thread", move |host, _, cx| {
                reply(host, path.id, cx);
            }))
        })
        .when(self.can_hold_task(), |menu| {
            menu.item(self.item("chat.make_task", move |host, window, cx| {
                // The menu disappears, so the form needs a lasting place to
                // return the keyboard to.
                host.focus_composer(window, cx);
                V::ask(Ask::MakeTask(path), cx);
            }))
            .item(self.item("attach.action", move |host, window, cx| {
                // The menu disappears, like above.
                host.focus_composer(window, cx);
                V::ask(Ask::Attach(path), cx);
            }))
        })
        .when_some(self.detachable(), |menu, key| {
            let label = text_with("attach.detach", "key", key);
            menu.item(self.named_item(label, move |_, _, cx| V::ask(Ask::Detach(path), cx)))
        })
        .when(self.can_ask(), |menu| {
            menu.item(self.item("approval.ask", move |host, window, cx| {
                // The menu disappears, like above.
                host.focus_composer(window, cx);
                V::ask(Ask::AskApproval(path), cx);
            }))
        })
        .when_some(self.is_pinned, |menu, is_pinned| {
            let label = if is_pinned { "keep.unpin" } else { "keep.pin" };
            menu.item(self.item(label, move |host, _, cx| host.toggle_pin(path, cx)))
        })
        .when_some(self.is_saved(), |menu, is_saved| {
            let label = if is_saved { "keep.unsave" } else { "keep.save" };
            menu.item(self.item(label, move |host, _, cx| host.toggle_saved(path, cx)))
        })
        .when(self.can_forward(), |menu| {
            menu.item(self.item("forward.action", move |host, window, cx| {
                // The menu disappears, like above.
                host.focus_composer(window, cx);
                V::ask(Ask::Forward(path), cx);
            }))
        })
        .when_some(self.unread_action(), |menu, mark| {
            menu.item(self.item("chat.unread_from", move |host, _, cx| {
                mark(host, path.id, cx);
            }))
        })
        .item(self.item("chat.copy_text", move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(body.to_string()));
        }))
        .when(self.reach == Reach::Change, |menu| {
            menu.separator()
                .item(self.item("chat.edit", move |host, window, cx| {
                    host.edit(path, window, cx);
                }))
        })
        .when(self.reach >= Reach::Delete, |menu| {
            menu.when(self.reach == Reach::Delete, PopupMenu::separator)
                .item(self.item("chat.delete", move |host, window, cx| {
                    host.delete(path, window, cx);
                }))
        })
    }

    fn listen(&self, block: Stateful<Div>) -> Stateful<Div> {
        let path = self.path;
        block
            .when_some(self.reply_action(), |block, reply| {
                let host = self.host.clone();
                block.on_action(move |_: &ReplyInThread, _, cx| {
                    host.update(cx, |host, cx| reply(host, path.id, cx));
                })
            })
            .when_some(self.unread_action(), |block, mark| {
                let host = self.host.clone();
                block.on_action(move |_: &MarkUnread, _, cx| {
                    host.update(cx, |host, cx| mark(host, path.id, cx));
                })
            })
            .when(self.can_hold_task(), |block| {
                let (making, attaching) = (self.host.clone(), self.host.clone());
                block
                    .on_action(move |_: &MakeTask, _, cx| {
                        making.update(cx, |_, cx| V::ask(Ask::MakeTask(path), cx));
                    })
                    .on_action(move |_: &AttachToTask, _, cx| {
                        attaching.update(cx, |_, cx| V::ask(Ask::Attach(path), cx));
                    })
            })
            .when(self.can_ask(), |block| {
                let host = self.host.clone();
                block.on_action(move |_: &AskApproval, _, cx| {
                    host.update(cx, |_, cx| V::ask(Ask::AskApproval(path), cx));
                })
            })
            .when(self.is_pinned.is_some(), |block| {
                let host = self.host.clone();
                block.on_action(move |_: &PinMessage, _, cx| {
                    host.update(cx, |host, cx| host.toggle_pin(path, cx));
                })
            })
            .when(self.is_saved().is_some(), |block| {
                let host = self.host.clone();
                block.on_action(move |_: &SaveMessage, _, cx| {
                    host.update(cx, |host, cx| host.toggle_saved(path, cx));
                })
            })
            .when(self.can_forward(), |block| {
                let host = self.host.clone();
                block.on_action(move |_: &ForwardMessage, _, cx| {
                    host.update(cx, |_, cx| V::ask(Ask::Forward(path), cx));
                })
            })
            .when(self.reach == Reach::Change, |block| {
                let host = self.host.clone();
                block.on_action(move |_: &EditMessage, window, cx| {
                    host.update(cx, |host, cx| host.edit(path, window, cx));
                })
            })
            .when(self.reach >= Reach::Delete, |block| {
                let host = self.host.clone();
                block.on_action(move |_: &DeleteMessage, window, cx| {
                    host.update(cx, |host, cx| host.delete(path, window, cx));
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use inupm_domain::{Destination, mock};

    use super::*;

    #[test]
    fn a_forwarded_message_without_words_still_says_that_it_was_edited() {
        let mut data = mock::workspace();
        let chat = ConversationId(1);
        let id = data.post(chat, "Stok cocok").expect("it was sent");
        let quote = data.quote_of(MessagePath::in_chat(chat, id));
        let to = Destination::Conversation(chat);
        let path = data.forward(quote.expect("it can be read"), to, "Salah");
        let path = path.expect("it was sent");
        let label = |data: &Workspace| {
            let message = data.message_at(path).expect("it is there");
            marks(message, path, data)[0].label.clone()
        };
        let edited = text("chat.edited");
        assert!(!label(&data).contains(&*edited));
        assert!(data.edit_message(path, ""));
        assert!(label(&data).contains(&*edited));
    }
}
