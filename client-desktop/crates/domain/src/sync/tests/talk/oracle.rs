//! What must be true after every step, see "Invariants" in section 20 of the
//! contract: the copy holds of every lane exactly what the server has there.

use std::{collections::HashSet, sync::Arc};

use inupm_protocol as wire;
use wire::{ConversationId, Lane, MessageId};

use super::{
    device::Device,
    server::{Data, Server, standing_meeting},
};
use crate::sync::{
    lanes::Held,
    view::{Aliases, TagAliases, View},
};

/// Compares a copy with the server as it was at its cursor.
pub fn check(device: &Device, server: &Server) {
    let replica = &device.replica;
    let is_same_history = replica.epoch == Some(server.epoch) && replica.cursor <= server.seq();
    if replica.needs_snapshot() || !is_same_history {
        return;
    }
    let then = usize::try_from(replica.cursor.0).expect("small");
    let then = Arc::clone(&server.states[then]);
    let base = &replica.base;
    let known: Vec<_> = base.chats.keys().copied().collect();
    let visible = then.chats.keys().copied();
    let visible: Vec<_> = visible
        .filter(|id| then.sees_chat(device.me, *id))
        .collect();
    assert_eq!(known, visible, "W5: conversations");
    for id in visible {
        lanes(device, &then, id);
        marks(device, &then, id);
    }
    let lines = then.messages.values().map(|it| &it.it);
    let lines = lines.filter(|it| then.sees_chat(device.me, it.conversation));
    let meetings: Vec<_> = lines.filter_map(standing_meeting).collect();
    assert!(base.meetings.values().eq(&meetings), "meetings");
    let approvals = then.asked.read_by(device.me);
    assert!(base.personal.approvals.values().eq(approvals), "approvals");
    counts(device, &then);
}

/// What someone may not read is nowhere: not on the screen, and not in a file.
pub fn check_secrets(device: &Device, server: &Server) {
    let device_knows = |text: &str| {
        let bytes = device.saved_files();
        let mut parts = bytes.windows(text.len());
        parts.any(|it| it == text.as_bytes()) || format!("{:?}", device.root).contains(text)
    };
    let asked = &server.now().asked;
    let own: Vec<_> = asked.read_by(device.me).map(|it| it.id).collect();
    for other in asked.all.values().filter(|it| !own.contains(&it.id)) {
        assert!(!device_knows(&other.title), "{:?}", other.id);
    }
}

fn lane(conversation: ConversationId, thread: Option<MessageId>) -> Lane {
    Lane {
        conversation,
        thread,
    }
}

fn lanes(device: &Device, then: &Data, id: ConversationId) {
    let chat = &device.replica.base.chats[&id];
    let mut in_lanes = HashSet::new();
    let mut held = vec![(None, chat.timeline)];
    held.extend(chat.threads.iter().map(|(id, held)| (Some(*id), *held)));
    for (thread, held) in held {
        if let (Some(floor), Some((from, to))) = (held.tail, held.island) {
            assert!(from <= to && to + 1 < floor, "W3: {held:?}");
        }
        let rows = then.rows(device.me, lane(id, thread));
        let rows = rows.unwrap_or_default().into_iter();
        let wanted: Vec<_> = rows.filter(|it| held.holds(it.position.0)).collect();
        let there = chat.messages.values().filter(|it| {
            let is_in_lane = match thread {
                Some(thread) => it.reply.is_some_and(|reply| reply.thread == thread),
                None => it.is_in_timeline(),
            };
            is_in_lane && held.holds(it.position.0)
        });
        let there: Vec<_> = there.map(|it| wire::Message::clone(it)).collect();
        assert_eq!(there, wanted, "W1: {id:?} {thread:?} {held:?}");
        in_lanes.extend(there.iter().map(|it| it.id));
    }
    let needed = device.replica.needed();
    let base = &device.replica.base;
    let mut roots: HashSet<_> = chat.threads.keys().copied().collect();
    roots.extend(
        chat.messages
            .values()
            .filter_map(|it| Some(it.reply?.thread)),
    );
    for message in chat.messages.values() {
        let has_reason = in_lanes.contains(&message.id)
            || roots.contains(&message.id)
            || chat.pins.contains_key(&message.id)
            || base.saved.contains_key(&message.id)
            || needed.contains(&message.id);
        assert!(has_reason, "W2: nobody needs {message:?}");
        let page = then.rows(device.me, lane(id, message.reply.map(|it| it.thread)));
        let page = page.unwrap_or_default();
        let wanted = page.iter().find(|it| it.id == message.id);
        assert_eq!(Some(&**message), wanted, "W2");
        if let Some(reply) = message.reply {
            assert!(base.message(reply.thread).is_some(), "W4: {message:?}");
        }
    }
}

/// Also those of messages that are not here.
fn marks(device: &Device, then: &Data, id: ConversationId) {
    let chat = &device.replica.base.chats[&id];
    let me = device.me;
    assert_eq!(chat.about.as_deref(), Some(&then.chats[&id]));
    assert_eq!(chat.seen, then.read_mark(me, id));
    let is_here = |message: MessageId| {
        let message = then.message(message);
        message.is_some_and(|it| it.conversation == id)
    };
    let pins = then.pins.values().filter(|it| is_here(it.message));
    assert!(chat.pins.values().eq(pins), "pins");
    let base = &device.replica.base;
    let saved = base.saved.values().filter(|it| it.conversation == id);
    let wanted = then.saved.iter().filter(|((who, _), _)| *who == me);
    let wanted = wanted.map(|(_, it)| it).filter(|it| is_here(it.message));
    assert!(saved.eq(wanted), "saved");
    if !then.chats[&id].members.contains(&me) {
        assert!(chat.marks.is_empty(), "threads");
        return;
    }
    let threads = then.follows.keys().filter(|(_, who)| *who == me);
    let threads = threads.filter_map(|(thread, _)| then.thread_mark(me, *thread));
    let threads: Vec<_> = threads.filter(|it| it.conversation == id).collect();
    assert!(chat.marks.values().eq(&threads), "threads");
}

/// What the application counts itself is what the server counts, whatever part
/// it holds.
fn counts(device: &Device, then: &Data) {
    let me = device.me.into();
    let view = View::of(&device.replica.base, me, Aliases::new(), TagAliases::new());
    for chat in view.chats.values() {
        let id = chat.about.id;
        let wanted = then.read_mark(device.me, id).and_then(|it| it.unread);
        let news = chat.news(me);
        assert_eq!(news.count, wanted.map_or(0, |it| it.count), "{id:?}");
        if let Some(first) = news.first {
            let line = chat.line(first).expect("in the view");
            assert_eq!(line.position(), wanted.map(|it| it.first.0));
        }
        let is_whole = |held: &Held| held.island.is_none() && held.tail == Some(1);
        assert!(!is_whole(&chat.timeline) || news.first.is_some() == wanted.is_some());
        for mark in chat.marks.values() {
            let wanted = then.thread_mark(device.me, mark.thread);
            let wanted = wanted.and_then(|it| it.unread).map_or(0, |it| it.count);
            assert_eq!(chat.thread_news(mark, me).count, wanted);
        }
    }
}

/// The screen shows one part of each lane without a hole, and nothing twice.
/// Only without anything that waits.
pub fn check_screen(device: &Device, server: &Server) {
    if device.replica.waiting() > 0 || device.replica.cursor != server.seq() {
        return;
    }
    let data = server.now();
    for shown in &device.root.conversations {
        let id = shown.id.on_wire().expect("from the server");
        let chat = &device.replica.base.chats[&id];
        let rows = data.rows(device.me, lane(id, None)).expect("in sight");
        let part = rows.iter().filter(|it| chat.timeline.shows(it.position.0));
        let part: Vec<_> = part
            .map(|it| it.reply.and_then(|it| it.echo).unwrap_or(it.id).get())
            .collect();
        let there: Vec<_> = shown.messages.iter().map(|it| it.id.0).collect();
        assert_eq!(there, part, "the timeline of {id:?}");
        for message in shown.messages.iter().chain(&shown.apart) {
            let root = message.id.on_wire().filter(|_| message.said_in.is_none());
            let Some(root) = root else {
                continue;
            };
            let record = data.rows(device.me, lane(id, None)).expect("in sight");
            let record = record.into_iter().find(|it| it.id == root);
            let count = record.and_then(|it| it.replies).map_or(0, |it| it.count);
            assert_eq!(message.reply_count(), usize::try_from(count).expect("few"));
            let window = message.reply_window();
            if window.is_start && window.is_end {
                assert_eq!(message.replies.len(), message.reply_count());
            }
        }
    }
}
