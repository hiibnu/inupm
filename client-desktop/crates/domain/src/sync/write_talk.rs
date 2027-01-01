//! The part of a write that is about conversations and what is in them.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::MessageContent;

use super::{
    convert::{self, Sources},
    lanes::Held,
    talk::{Chat, Layout, Line, Loading},
    view::View,
    write::{Here, put, put_text},
    write_docs::write_shared,
};
use crate::{
    AskedFor, ChatLine, Conversation, ConversationId, ConversationKind, Delivery, Member, MemberId,
    Message, MessageId, MessagePath, Moment, Pin, Reaction, Saved, SharedTask, TalkPlace, Thread,
    Window, Workspace,
    chat_changes::{ChatLog, Fact, Value},
    threads::{ThreadMark, Told},
};

pub(super) fn write_chats(screen: &mut Workspace, view: &View, here: &Here<'_>) -> bool {
    let gone = screen.conversations.iter().map(|chat| chat.id);
    let gone: Vec<_> = gone.filter(|id| !view.chats.contains_key(id)).collect();
    let mut is_changed = !gone.is_empty();
    for id in gone {
        screen.conversations.retain(|chat| chat.id != id);
        screen.arrangement.remove(id);
    }
    let mut new = None;
    let mut taken = HashSet::new();
    for (id, chat) in &view.chats {
        let kind = convert::kind(&chat.about, view.me);
        if screen.conversation(*id).is_none() {
            screen.start(Conversation::new(*id, kind, "", Vec::new()));
            is_changed = true;
        }
        let name = name_of(screen, kind, &chat.about);
        let mut shown = screen.conversations.iter_mut();
        let Some(shown) = shown.find(|shown| shown.id == *id) else {
            continue;
        };
        is_changed |= put(&mut shown.kind, kind);
        is_changed |= name.is_some_and(|name| put_text(&mut shown.name, &name));
        is_changed |= write_facts(shown, &chat.about, &mut screen.chat_log);
        let was_unread = shown.first_unread;
        let write = Write {
            chat,
            layout: chat.layout(),
            view,
            taken: RefCell::default(),
            me: view.me,
            utc_offset: screen.utc_offset,
            loading: here.loading,
            files: here.files,
        };
        is_changed |= write.messages(shown);
        taken.extend(write.taken.into_inner());
        is_changed |= write_unread(shown, chat, view.me);
        is_changed |= write_pins(shown, chat);
        if was_unread.is_none() && shown.first_unread.is_some() {
            new = shown.first_unread.map(|message| (*id, message));
        }
    }
    if let Some((chat, message)) = new {
        // Whoever looks at the conversation has read it, see `see_fresh`.
        screen.company.fresh = Some((TalkPlace::Chat(chat), Some(message)));
    }
    screen.forget_claims(&taken);
    is_changed |= write_saved(screen, view);
    is_changed | write_thread_marks(screen, view)
}

/// Only channels have a name of their own.
fn name_of(
    screen: &Workspace,
    kind: ConversationKind,
    about: &wire::Conversation,
) -> Option<String> {
    match kind {
        ConversationKind::Channel => None,
        ConversationKind::Direct(other) => {
            let other = screen.member(other);
            Some(other.map_or_default(|it: &Member| it.name.to_string()))
        }
        ConversationKind::Group => Some(screen.group_name(&convert::people(&about.members))),
    }
}

fn write_facts(shown: &mut Conversation, about: &wire::Conversation, log: &mut ChatLog) -> bool {
    let mut wanted = Vec::new();
    if shown.is_channel() && *shown.name != *about.name {
        wanted.push((Fact::Name, Value::Text(about.name.as_str().into())));
    }
    if *shown.description != *about.description {
        let purpose = about.description.as_str().into();
        wanted.push((Fact::Purpose, Value::Text(purpose)));
    }
    let project = about.project.map(Into::into);
    wanted.extend([
        (Fact::IsPrivate, Value::Is(about.is_private)),
        (Fact::IsArchived, Value::Is(about.is_archived)),
        (
            Fact::Posting,
            Value::Posting(convert::posting(about.posting)),
        ),
        (Fact::Project, Value::Project(project)),
    ]);
    // One after the other, because the ledger knows people one by one.
    let mut people = |shown: &[MemberId], wanted_ids: &[wire::MemberId], fact: fn(_) -> Fact| {
        if convert::are_same(shown, wanted_ids) {
            return;
        }
        let ids = convert::people(wanted_ids);
        let gone = shown.iter().filter(|id| !ids.contains(id));
        wanted.extend(gone.map(|id| (fact(*id), Value::Is(false))));
        let new = ids.iter().filter(|id| !shown.contains(id));
        wanted.extend(new.map(|id| (fact(*id), Value::Is(true))));
    };
    people(&shown.members, &about.members, Fact::Member);
    people(&shown.managers, &about.managers, Fact::Manager);

    let mut is_changed = false;
    for (fact, value) in wanted {
        let before = shown.value(fact);
        if before == value {
            continue;
        }
        is_changed = true;
        let of = (shown.id, fact);
        shown.set_value(fact, value.clone(), usize::MAX);
        // So that taking back an older change does not undo this one.
        if log.knows(of) {
            log.note(of, before, value);
        }
    }
    if !convert::are_same(&shown.members, &about.members) {
        shown.members = convert::people(&about.members);
        is_changed = true;
    }
    if !convert::are_same(&shown.managers, &about.managers) {
        shown.managers = convert::people(&about.managers);
        is_changed = true;
    }
    is_changed
}

fn write_unread(shown: &mut Conversation, chat: &Chat, me: MemberId) -> bool {
    let news = chat.news(me);
    let count = usize::try_from(news.count).unwrap_or(usize::MAX);
    let had_news = shown.unread > 0;
    let mut is_changed = put(&mut shown.unread, count);
    if had_news && count == 0 {
        // Read on another device since it was marked here, and the last one
        // counts.
        is_changed |= put(&mut shown.mine.is_kept_unread, false);
    }
    if shown.mine.is_kept_unread {
        let is_there = |id| shown.messages.iter().rev().any(|it| it.id == id);
        if shown.first_unread.is_none_or(is_there) {
            return is_changed;
        }
        // The message with the mark is gone.
        let last = shown.messages.last().map(|message| message.id);
        return is_changed | put(&mut shown.first_unread, news.first.or(last));
    }
    is_changed |= put(&mut shown.first_unread, news.first);
    is_changed
}

// Marks

/// Where a message is on the screen. Without the message nobody knows whether
/// it is a reply.
pub(super) fn path_of(
    chat: ConversationId,
    id: wire::MessageId,
    line: Option<&Line>,
) -> MessagePath {
    MessagePath {
        chat,
        parent: line.and_then(Line::thread).map(Into::into),
        id: id.into(),
    }
}

fn write_pins(shown: &mut Conversation, chat: &Chat) -> bool {
    let id = shown.id;
    let pins = chat.pins.iter().zip(1..).map(|(pin, order)| Pin {
        path: path_of(id, pin.message, chat.line(pin.message.into())),
        by: pin.by.into(),
        order,
    });
    if shown.pins.iter().copied().eq(pins.clone()) {
        return false;
    }
    shown.pins = pins.collect();
    true
}

fn write_saved(screen: &mut Workspace, view: &View) -> bool {
    let saved = view.saved.iter().zip(1..).map(|(saved, order)| {
        let chat = saved.conversation.into();
        let line = view.chats.get(&chat);
        let line = line.and_then(|chat| chat.line(saved.message.into()));
        Saved {
            path: path_of(chat, saved.message, line),
            order,
        }
    });
    let saved: Vec<_> = saved.collect();
    let pins = screen.conversations.iter().map(|chat| chat.pins.len());
    // What is kept from now on comes after all of these.
    let last = pins.max().unwrap_or(0).max(saved.len());
    let last = u64::try_from(last).unwrap_or(u64::MAX);
    screen.next_keep = screen.next_keep.max(last);
    put(&mut screen.saved, saved)
}

fn write_thread_marks(screen: &mut Workspace, view: &View) -> bool {
    let mut wanted = Vec::with_capacity(screen.thread_marks.len());
    for (id, chat) in &view.chats {
        wanted.extend(chat.marks.values().map(|mark| ThreadMark {
            chat: *id,
            parent: mark.thread.into(),
            is_followed: mark.choice,
            seen: None,
            told: Some(Told {
                is_involved: mark.is_involved,
                unread:
                    usize::try_from(chat.thread_news(mark, view.me).count).unwrap_or(usize::MAX),
                last_at: mark.last_at.map(|at| Moment::of(at, screen.utc_offset)),
            }),
        }));
    }
    put(&mut screen.thread_marks, wanted)
}

// Messages

/// In which way a message stands somewhere.
#[derive(Clone, Copy)]
enum Place {
    /// By itself, or among the replies to one.
    Itself,
    /// A reply that also stands in the conversation.
    Echo,
    /// A reply without its thread.
    Stray,
}

struct Write<'a> {
    chat: &'a Chat,
    view: &'a View,
    /// Messages that others made about another task, or about none.
    taken: RefCell<HashSet<MessageId>>,
    layout: Layout<'a>,
    me: MemberId,
    utc_offset: i64,
    loading: &'a Loading,
    files: &'a Sources,
}

impl Write<'_> {
    fn messages(&self, shown: &mut Conversation) -> bool {
        let chat = shown.id;
        let timeline = self.layout.timeline.iter().map(|line| {
            let is_reply = line.thread().is_some();
            (*line, if is_reply { Place::Echo } else { Place::Itself })
        });
        let apart = self.layout.apart.iter().map(|line| {
            let is_reply = line.thread().is_some();
            (
                *line,
                if is_reply {
                    Place::Stray
                } else {
                    Place::Itself
                },
            )
        });
        let window = self.window(&self.chat.timeline, None);
        put(&mut shown.window, Some(window))
            | self.row(&mut shown.messages, chat, timeline)
            | self.row(&mut shown.apart, chat, apart)
    }

    fn window(&self, held: &Held, thread: Option<wire::MessageId>) -> Window {
        let lane = wire::Lane {
            conversation: self.chat.about.id,
            thread,
        };
        Window {
            is_start: held.in_view().0 <= 1,
            is_end: held.tail.is_some() && held.island.is_none(),
            is_loading: self.loading.lanes.contains(&lane),
        }
    }

    fn row<'b>(
        &self,
        shown: &mut Vec<Message>,
        chat: ConversationId,
        mut wanted: impl Iterator<Item = (&'b Line, Place)>,
    ) -> bool {
        let id_of = |(line, place): &(&Line, Place)| match place {
            Place::Echo => line.echo().unwrap_or(line.id),
            Place::Itself | Place::Stray => line.id,
        };
        let mut is_changed = false;
        let mut ix = 0;
        let mut missing = None;
        for line in wanted.by_ref() {
            let message = shown.get_mut(ix).filter(|shown| shown.id == id_of(&line));
            let Some(message) = message else {
                missing = Some(line);
                break;
            };
            is_changed |= self.message(message, chat, line);
            ix += 1;
        }
        if missing.is_none() && ix == shown.len() {
            return is_changed;
        }
        let known = shown.drain(ix..).map(|message| (message.id, message));
        let mut known: HashMap<MessageId, Message> = known.collect();
        for line in missing.into_iter().chain(wanted) {
            let id = id_of(&line);
            let message = known.remove(&id);
            let mut message =
                message.unwrap_or_else(|| Message::new(id, self.me, Moment::new(0, 0, 0), ""));
            self.message(&mut message, chat, line);
            shown.push(message);
        }
        true
    }

    fn message(
        &self,
        shown: &mut Message,
        chat: ConversationId,
        (line, place): (&Line, Place),
    ) -> bool {
        let record = &line.record;
        let is_waiting = line.is_waiting() && line.is_by(self.me);
        let delivery = if is_waiting {
            Delivery::Sending
        } else {
            Delivery::Sent
        };
        let author = convert::actor(record.author, record.rule.as_ref());
        let mut is_changed = put(&mut shown.author, author);
        is_changed |= put(&mut shown.at, Moment::of(record.at, self.utc_offset));
        is_changed |= put(&mut shown.position, line.position());
        is_changed |= put(&mut shown.delivery, delivery);
        let said_in = match place {
            Place::Itself => None,
            Place::Echo | Place::Stray => Some(path_of(chat, record.id, Some(line))),
        };
        is_changed |= put(&mut shown.said_in, said_in);
        let (body, is_edited) = match &record.content {
            MessageContent::Text { body, is_edited } => (body.as_str(), *is_edited),
            _ => ("", false),
        };
        is_changed |= put_text(&mut shown.body, body);
        is_changed |= put(&mut shown.is_edited, is_edited);
        let is_deleted = record.content == MessageContent::Deleted;
        is_changed |= put(&mut shown.is_deleted, is_deleted);
        let event = match &record.content {
            MessageContent::Line { line } => convert::line(line),
            _ => None,
        };
        is_changed |= write_event(shown, event);
        is_changed |= self.write_quote(shown, record.quote.as_ref());
        if !shown.files.is_empty() || !record.files.is_empty() {
            let files = convert::files(&record.files, self.files);
            is_changed |= put(&mut shown.files, files);
        }
        is_changed |= write_reactions(&mut shown.reactions, &record.reactions);
        is_changed |= self.write_task(shown, record);
        is_changed |= self.write_asked(shown, record);
        is_changed |= write_shared(&mut shown.doc, record, self.view);
        is_changed | self.write_thread(shown, chat, (line, place))
    }

    /// The task that it is about. A card of one that is gone or out of sight
    /// stays, because the message may have no words.
    fn write_task(&self, shown: &mut Message, record: &wire::Message) -> bool {
        let task = self.view.task_of(record).map(Into::into);
        let is_other = shown.task != task;
        if is_other {
            shown.task = task;
            self.taken.borrow_mut().insert(shown.id);
        }
        if !record.shares_task {
            return shown.shared.take().is_some() || is_other;
        }
        let link = record.task.as_ref();
        let known = link.and_then(|it| self.view.tasks.get(&it.task.into()));
        let prefix = known.and_then(|it| self.view.projects.get(&it.project.into()));
        let was = link.and_then(|it| it.was.as_ref());
        let wanted = match (known.zip(prefix), was) {
            (Some((task, project)), _) => SharedTask {
                key: format!("{}-{}", project.prefix, task.number).into(),
                title: task.title.as_str().into(),
            },
            (None, Some(was)) => SharedTask {
                key: was.key.as_str().into(),
                title: was.title.as_str().into(),
            },
            (None, None) => SharedTask::unseen(),
        };
        if shown.shared.as_deref() == Some(&wanted) {
            return is_other;
        }
        shown.shared = Some(Arc::new(wanted));
        true
    }

    /// What a card asks for comes from the request, which only whoever asked and
    /// the approvers have.
    fn write_asked(&self, shown: &mut Message, record: &wire::Message) -> bool {
        if !record.asks_approval {
            return shown.asked.take().is_some();
        }
        let mut approvals = self.view.personal.approvals.values();
        let approval = approvals.find(|it| it.card == Some(record.id));
        let id = approval.map_or(AskedFor::unseen().id, |it| it.id.into());
        let title = approval.map_or("", |it| it.title.as_str());
        let is_right = |it: &AskedFor| (it.id, &*it.title) == (id, title);
        if shown.asked.as_deref().is_some_and(is_right) {
            return false;
        }
        let title = title.into();
        shown.asked = Some(Arc::new(AskedFor { id, title }));
        true
    }

    fn write_quote(&self, shown: &mut Message, wanted: Option<&wire::Quote>) -> bool {
        if shown.quote.is_none() && wanted.is_none() {
            return false;
        }
        let wanted = wanted.map(|quote| convert::quote(quote, self.files, self.utc_offset));
        if shown.quote.as_deref() == wanted.as_ref() {
            return false;
        }
        shown.quote = wanted.map(Arc::new);
        true
    }

    fn write_thread(
        &self,
        shown: &mut Message,
        chat: ConversationId,
        (line, place): (&Line, Place),
    ) -> bool {
        let id = line.record.id;
        let replies = match place {
            Place::Itself => self.layout.threads.get(&id),
            Place::Echo | Place::Stray => None,
        };
        let replies = replies.into_iter().flatten();
        let replies = replies.map(|line| (*line, Place::Itself));
        let mut is_changed = self.row(&mut shown.replies, chat, replies);
        let record = line.record.replies.as_ref();
        let thread = record.map(|record| {
            let held = self.chat.thread(id).unwrap_or_default();
            Box::new(Thread {
                count: usize::try_from(record.count).unwrap_or(usize::MAX),
                last_at: Moment::of(record.last_at, self.utc_offset),
                authors: convert::people(&record.authors),
                window: self.window(&held, Some(id)),
            })
        });
        is_changed |= put(&mut shown.thread, thread);
        is_changed
    }
}

fn write_event(shown: &mut Message, wanted: Option<ChatLine>) -> bool {
    if shown.event.as_deref() == wanted.as_ref() {
        return false;
    }
    shown.event = wanted.map(Arc::new);
    true
}

pub(super) fn write_reactions(shown: &mut Vec<Reaction>, wanted: &[wire::Reaction]) -> bool {
    if shown.is_empty() && wanted.is_empty() {
        return false;
    }
    let wanted = wanted.iter().filter_map(|it| {
        Some(Reaction {
            kind: convert::reaction(&it.emoji)?,
            by: convert::people(&it.by),
        })
    });
    put(shown, wanted.collect())
}
