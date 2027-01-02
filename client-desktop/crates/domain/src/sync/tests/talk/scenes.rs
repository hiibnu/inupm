//! Single stories, one for each promise.

use std::{path::Path, time::UNIX_EPOCH};

use inupm_protocol as wire;
use wire::{Batch, CommandId, NewMessage, RefusalReason, Seq};

use super::{
    device::{Device, member},
    oracle,
    server::Server,
};
use crate::{
    ChannelDraft, ConversationId, DraftPlace, MemberId, MessagePath, OnScreen, Presence,
    ReactionKind, SavedFile, TalkPlace, Workspace,
    sync::{Replica, lanes::KEPT_LINES},
};

const RANI: u64 = 1;
const DEWI: u64 = 2;
const BUDI: u64 = 3;

fn office(page: usize) -> Server {
    Server::new(&[(RANI, "Rani"), (DEWI, "Dewi"), (BUDI, "Budi")], page)
}

fn draft(name: &str, members: &[u64]) -> ChannelDraft {
    ChannelDraft {
        name: name.into(),
        members: members.iter().map(|id| MemberId(*id)).collect(),
        ..ChannelDraft::default()
    }
}

/// Rani and Dewi in one channel.
fn two(page: usize) -> (Server, Device, Device, ConversationId) {
    let mut server = office(page);
    let mut rani = Device::new(RANI, 1, &server);
    let mut dewi = Device::new(DEWI, 2, &server);
    let id = rani.act(|it| it.create_channel(&draft("umum", &[DEWI])).expect("free"));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    (server, rani, dewi, id)
}

/// Says many things at once, as another device of someone would.
fn say(server: &mut Server, who: u64, chat: ConversationId, texts: std::ops::Range<u32>) {
    for n in texts {
        let id = wire::MessageId::new(900_000 + u64::from(n)).expect("small");
        let chat = chat.on_wire().expect("on the server");
        let message = NewMessage::text(id, chat, format!("baris {n}"));
        let bits = (u128::from(n) + 1) << 40;
        let batch = Batch {
            id: CommandId::from_bytes(bits.to_be_bytes()),
            commands: vec![wire::Command::SendMessage(message)],
        };
        let answer = server.take(member(who), &batch);
        assert_eq!(answer.outcome, wire::Outcome::Accepted);
    }
}

fn unread(data: &Workspace, id: ConversationId) -> usize {
    data.conversation(id).expect("in sight").unread
}

#[test]
fn a_long_history_comes_in_parts_and_goes_again() {
    let (mut server, _, mut dewi, id) = two(50);
    dewi.look(vec![OnScreen::Chat(id)]);
    say(&mut server, RANI, id, 0..700);
    dewi.settle(&mut server);
    let here = |dewi: &Device| dewi.chat(id).messages.len();
    assert!(here(&dewi) >= 700, "it is on the screen");
    dewi.look(Vec::new());
    assert_eq!(here(&dewi), KEPT_LINES);
    dewi.look(vec![OnScreen::Chat(id)]);
    oracle::check(&dewi, &server);
    while dewi.act(|it| it.load_earlier((id, None))) {
        assert!(dewi.chat(id).messages_here().is_loading);
        assert!(!dewi.act(|it| it.load_earlier((id, None))), "only once");
        dewi.settle(&mut server);
        oracle::check(&dewi, &server);
    }
    assert!(dewi.chat(id).messages_here().is_start);
    assert_eq!(dewi.texts(id).len(), 700);
    dewi.look(Vec::new());
    assert_eq!(here(&dewi), KEPT_LINES);
    oracle::check(&dewi, &server);

    // An old one, with a hole behind it.
    let old = wire::MessageId::new(900_100).expect("small");
    let path = MessagePath::in_chat(id, old.into());
    dewi.look(vec![OnScreen::Chat(id)]);
    dewi.act(|it| it.go_to(path));
    dewi.settle(&mut server);
    let window = dewi.chat(id).messages_here();
    assert!(!window.is_start && !window.is_end);
    assert_eq!(dewi.message(path).body.as_ref(), "baris 100");
    assert_eq!(here(&dewi), 50);
    // What is said meanwhile counts, and does not jump into the old part.
    say(&mut server, RANI, id, 700..703);
    dewi.settle(&mut server);
    assert_eq!(here(&dewi), 50);
    // Whoever writes goes to the end.
    dewi.act(|it| it.post(id, "di akhir"));
    let texts = dewi.texts(id);
    assert_eq!(texts.last().map(String::as_str), Some("di akhir"));
    assert_eq!(texts[texts.len() - 2], "baris 702");
    dewi.settle(&mut server);
    oracle::check(&dewi, &server);
}

/// The last one to arrive counts, also over a mark made by hand.
#[test]
fn what_was_read_elsewhere_is_no_longer_kept_unread() {
    let (mut server, _, mut dewi, id) = two(50);
    let mut other = Device::new(DEWI, 7, &server);
    say(&mut server, RANI, id, 0..5);
    dewi.settle(&mut server);
    dewi.act(|it| it.mark_read(id));
    let from = wire::MessageId::new(900_003).expect("small").into();
    dewi.act(|it| assert!(it.mark_unread_from(id, from)));
    for device in [&mut dewi, &mut other] {
        device.settle(&mut server);
        assert_eq!(unread(&device.root, id), 2);
    }
    other.act(|it| it.mark_read(id));
    other.settle(&mut server);
    dewi.settle(&mut server);
    assert!(!dewi.chat(id).is_unread());
    oracle::check(&dewi, &server);

    // A mark without a message is only here, so nothing elsewhere ends it.
    dewi.act(|it| assert!(it.mark_unread(id)));
    say(&mut server, RANI, id, 5..6);
    dewi.settle(&mut server);
    assert!(dewi.chat(id).is_unread());
}

#[test]
fn the_number_of_new_ones_is_right_whatever_is_here() {
    let (mut server, _, mut dewi, id) = two(10);
    let mut other = Device::new(DEWI, 7, &server);
    dewi.cut();
    say(&mut server, RANI, id, 0..85);
    // Comes back with an old copy, and starts with a new one.
    for device in [&mut dewi, &mut other] {
        device.settle(&mut server);
        assert_eq!(unread(&device.root, id), 85);
    }
    let mut late = Device::new(DEWI, 8, &server);
    assert_eq!(late.texts(id).len(), 10);
    assert_eq!(unread(&late.root, id), 85);
    assert_eq!(late.chat(id).first_unread, None, "it is not here");
    late.act(|it| it.mark_read(id));
    assert_eq!(unread(&late.root, id), 0);
    for device in [&mut late, &mut dewi, &mut other] {
        device.settle(&mut server);
        assert_eq!(unread(&device.root, id), 0);
    }
    let from = wire::MessageId::new(900_080).expect("small").into();
    dewi.act(|it| assert!(it.mark_unread_from(id, from)));
    for device in [&mut dewi, &mut late, &mut other] {
        device.settle(&mut server);
        assert_eq!(unread(&device.root, id), 5);
        assert_eq!(device.chat(id).first_unread, Some(from));
    }
}

#[test]
fn a_reply_that_comes_before_its_answer_counts_once() {
    let (mut server, mut rani, mut dewi, id) = two(5);
    let root = dewi.act(|it| it.post(id, "Kapan buka?").expect("a message"));
    dewi.act(|it| it.reply(id, root, "Hari ini?"))
        .expect("a reply");
    dewi.settle(&mut server);
    rani.settle(&mut server);
    // The thread is not held here, only what its message says about it.
    let mut late = Device::new(RANI, 9, &server);
    let count = |device: &Device| device.message(MessagePath::in_chat(id, root)).reply_count();
    late.connect(&server);
    late.act(|it| it.reply(id, root, "Jam 8")).expect("a reply");
    assert_eq!(count(&late), 2);
    late.save();
    assert!(late.send());
    late.reach(&mut server);
    late.stream(&server);
    while late.receive() {}
    assert_eq!(count(&late), 2);
    late.save();
    late.restart();
    assert_eq!(count(&late), 2);
    late.settle(&mut server);
    assert_eq!(count(&late), 2);
}

#[test]
fn a_thread_counts_for_itself() {
    let (mut server, mut rani, mut dewi, id) = two(5);
    let root = dewi.act(|it| it.post(id, "Kapan buka?").expect("a message"));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    rani.act(|it| {
        for n in 0..12 {
            it.reply(id, root, &format!("jawaban {n}"))
                .expect("a reply");
        }
    });
    rani.settle(&mut server);
    dewi.settle(&mut server);
    let mut late = Device::new(DEWI, 9, &server);
    for device in [&dewi, &late] {
        assert_eq!(device.root.unread_replies(id, root), 12);
        assert_eq!(unread(&device.root, id), 0, "none is in the channel");
        assert!(device.root.follows(id, root));
        let path = MessagePath::in_chat(id, root);
        assert_eq!(device.message(path).reply_count(), 12);
    }
    late.look(vec![OnScreen::Thread(id, root)]);
    late.settle(&mut server);
    assert_eq!(late.replies(id, root).len(), 5);
    while late.act(|it| it.load_earlier((id, Some(root)))) {
        late.settle(&mut server);
    }
    assert_eq!(late.replies(id, root).len(), 12);
    late.act(|it| assert!(it.read_thread(id, root)));
    late.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(dewi.root.unread_replies(id, root), 0);

    // One message in two places.
    let sent = rani.act(|it| it.reply_with(id, root, "Jam 8 di toko", Vec::new(), true));
    assert!(sent.is_some());
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(unread(&dewi.root, id), 1);
    assert_eq!(dewi.root.unread_replies(id, root), 1);
    assert_eq!(
        dewi.texts(id).last().map(String::as_str),
        Some("Jam 8 di toko")
    );

    // What others answer to stays as a place.
    dewi.act(|it| it.delete_message(MessagePath::in_chat(id, root)));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    let place = rani.message(MessagePath::in_chat(id, root));
    assert!(place.is_deleted);
    assert_eq!(place.reply_count(), 13);
}

#[test]
fn everything_made_without_a_connection_arrives_once_and_in_order() {
    let (mut server, mut rani, mut dewi, id) = two(50);
    let old = rani.act(|it| it.post(id, "Sudah lama").expect("a message"));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    rani.cut();
    let old = MessagePath::in_chat(id, old);
    let toko = rani.act(|it| it.create_channel(&draft("toko", &[DEWI])).expect("free"));
    let first = rani.act(|it| it.post(toko, "Satu").expect("a message"));
    rani.act(|it| it.reply(toko, first, "Balasan").expect("a reply"));
    rani.act(|it| it.post(toko, "Dua").expect("a message"));
    rani.act(|it| assert!(it.toggle_reaction(old, &ReactionKind::Agree)));
    rani.act(|it| it.edit_message(old, "Sudah baru"));
    rani.act(|it| it.pin(old));
    let chat = rani.act(|it| it.start_chat(&[MemberId(DEWI)]).expect("a chat"));
    rani.act(|it| it.post(chat, "Hanya untukmu").expect("a message"));
    // One batch after the other, and the application dies in the middle.
    rani.save();
    let mut count = 0;
    while rani.replica.waiting() > 0 && count < 40 {
        rani.connect(&server);
        rani.send();
        rani.reach(&mut server);
        if count % 2 == 0 {
            // The answer is lost.
            rani.restart();
        } else {
            rani.hear();
            rani.save();
            rani.cut();
        }
        count += 1;
        let seen = server.commands_seen();
        rani.connect(&server);
        rani.send();
        rani.reach(&mut server);
        assert!(server.commands_seen() <= seen + 1);
        rani.hear();
        rani.stream(&server);
        while rani.receive() {}
        rani.save();
        rani.cut();
    }
    assert_eq!(rani.replica.waiting(), 0);
    assert!(rani.refused.is_empty(), "{:?}", rani.refused);
    dewi.settle(&mut server);
    assert_eq!(dewi.texts(toko), ["Satu", "Dua"]);
    assert_eq!(dewi.texts(chat), ["Hanya untukmu"]);
    let first = dewi
        .chat(toko)
        .messages
        .iter()
        .find(|it| &*it.body == "Satu");
    let first = first.expect("it");
    assert_eq!(first.reply_count(), 1);
    assert_eq!(dewi.message(old).reactions.len(), 1);
    assert_eq!(&*dewi.message(old).body, "Sudah baru");
    assert!(dewi.root.pin_of(old).is_some());
    oracle::check(&dewi, &server);
}

#[test]
fn a_refused_channel_takes_along_what_was_in_it_and_keeps_the_words() {
    let (mut server, mut rani, mut dewi, id) = two(50);
    rani.cut();
    let mut new = draft("toko", &[DEWI]);
    new.description = "Jadwal toko".into();
    let mine = rani.act(|it| it.create_channel(&new).expect("free as far as it knows"));
    let first = rani.act(|it| it.post(mine, "Satu").expect("a message"));
    rani.act(|it| it.reply(mine, first, "Balasan").expect("a reply"));
    rani.act(|it| it.post(id, "Di tempat lain").expect("a message"));
    dewi.act(|it| it.create_channel(&draft("toko", &[])).expect("free"));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    assert_eq!(rani.refused.len(), 1, "told once");
    assert_eq!(rani.refused[0].reason, RefusalReason::Taken);
    let texts: Vec<_> = rani.replica.unsent().iter().map(|it| &*it.text).collect();
    assert_eq!(texts, ["Jadwal toko", "Satu", "Balasan"]);
    assert!(rani.root.conversation(mine).is_none());
    assert_eq!(rani.texts(id), ["Di tempat lain"], "the rest goes on");
    rani.restart();
    assert_eq!(rani.replica.unsent().len(), 3);
}

#[test]
fn nothing_stays_of_a_place_that_someone_lost() {
    let (mut server, mut rani, mut dewi, id) = two(50);
    let secret = rani.act(|it| {
        let mut new = draft("gaji", &[DEWI, BUDI]);
        new.is_private = true;
        let secret = it.create_channel(&new).expect("free");
        let root = it.post(secret, "Rahasia besar").expect("a message");
        it.reply(secret, root, "Rahasia kecil").expect("a reply");
        secret
    });
    rani.settle(&mut server);
    rani.act(|it| {
        let root = it.conversation(secret).expect("it").messages.last();
        let path = MessagePath::in_chat(secret, root.expect("a message").id);
        assert!(it.pin(path));
        let quote = it.quote_of(path).expect("a quote");
        let to = crate::Destination::Conversation(id);
        it.forward(quote, to, "Lihat").expect("a message");
    });
    rani.settle(&mut server);
    dewi.settle(&mut server);
    let root = dewi
        .chat(secret)
        .messages
        .iter()
        .find(|it| it.event.is_none());
    let root = root.expect("it").id;
    dewi.act(|it| {
        it.save(MessagePath::in_chat(secret, root));
        it.set_draft(DraftPlace::Chat(secret), "Tentang rahasia");
    });
    dewi.look(vec![OnScreen::Thread(secret, root)]);
    dewi.settle(&mut server);
    let holds = |device: &Device, text: &str| {
        let files = device.saved_files();
        files.windows(text.len()).any(|it| it == text.as_bytes())
    };
    assert!(holds(&dewi, "Rahasia kecil"));
    let quote = |device: &Device| {
        let messages = device.chat(id).messages.iter();
        let mut quotes = messages.filter_map(|it| it.quote.as_ref()?.source());
        quotes.next()
    };
    assert!(quote(&dewi).is_some());

    rani.act(|it| it.remove_person(secret, MemberId(DEWI)).expect("a change"));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert!(dewi.root.conversation(secret).is_none());
    assert!(dewi.root.saved().next().is_none());
    assert_eq!(dewi.root.followed_threads(), []);
    assert!(!holds(&dewi, "Rahasia kecil"));
    assert_eq!(dewi.root.drafts().count(), 0);
    // The words that someone passed on stay, without a way back.
    assert_eq!(quote(&dewi), None);
    oracle::check(&dewi, &server);
}

#[test]
fn two_who_start_the_same_chat_end_up_in_one() {
    let (mut server, mut rani, mut dewi, _) = two(50);
    rani.cut();
    dewi.cut();
    let hers = rani.act(|it| {
        let chat = it.start_chat(&[MemberId(DEWI)]).expect("a chat");
        it.post(chat, "Dari Rani").expect("a message");
        it.set_draft(DraftPlace::Chat(chat), "Belum selesai");
        chat
    });
    let own = dewi.act(|it| {
        let chat = it.start_chat(&[MemberId(RANI)]).expect("a chat");
        it.post(chat, "Dari Dewi").expect("a message");
        chat
    });
    assert_ne!(hers, own);
    dewi.settle(&mut server);
    rani.save();
    rani.restart();
    rani.look(vec![OnScreen::Chat(hers)]);
    rani.settle(&mut server);
    assert_eq!(rani.moved, [(hers, own)], "whoever has it open follows");
    assert_eq!(rani.refused, []);
    assert_eq!(rani.texts(own), ["Dari Dewi", "Dari Rani"]);
    assert!(rani.root.conversation(hers).is_none());
    let kept = rani
        .root
        .draft(DraftPlace::Chat(own))
        .expect("it moved too");
    assert_eq!(&*kept.text, "Belum selesai");
    // A name from before still leads there after a new start.
    rani.restart();
    assert_eq!(rani.texts(own), ["Dari Dewi", "Dari Rani"]);
    dewi.settle(&mut server);
    assert_eq!(dewi.texts(own), ["Dari Dewi", "Dari Rani"]);

    // The same for more than two, and it is one more conversation.
    let group = [MemberId(RANI), MemberId(BUDI)];
    let first = dewi.act(|it| it.start_chat(&group).expect("a group"));
    let second = rani.act(|it| it.start_chat(&[MemberId(DEWI), MemberId(BUDI)]));
    assert_ne!(Some(first), second);
    dewi.settle(&mut server);
    rani.settle(&mut server);
    assert_eq!(rani.moved.last(), Some(&(second.expect("a group"), first)));
    assert!(rani.root.conversation(first).is_some());
}

#[test]
fn who_is_there_is_never_written_down_and_ends_by_itself() {
    let (mut server, mut rani, mut dewi, id) = two(50);
    let there = MemberId(RANI);
    assert_eq!(dewi.root.presence_of(there), None, "nobody said yet");
    dewi.settle(&mut server);
    let before = (dewi.saved_files(), dewi.replica.revision());
    let hear = |dewi: &mut Device, came: &[u64], left: &[u64], is_whole| {
        let people = |ids: &[u64]| ids.iter().map(|id| member(*id)).collect::<Vec<_>>();
        let (came, left) = (people(came), people(left));
        dewi.replica
            .hear_presence(&mut dewi.root, is_whole, &came, &left);
        dewi.check();
    };
    hear(&mut dewi, &[RANI, DEWI], &[], true);
    assert_eq!(dewi.root.presence_of(there), Some(Presence::Open));
    assert_eq!(
        dewi.root.presence_of(MemberId(BUDI)),
        Some(Presence::Offline)
    );

    let place = TalkPlace::Chat(id);
    let lane = rani.replica.typing(place).expect("a place on the server");
    let who = member(RANI);
    let typing = |dewi: &mut Device| dewi.replica.hear_typing(&mut dewi.root, lane, who);
    assert!(typing(&mut dewi));
    assert_eq!(dewi.root.typing_in(place), Some(there));
    // Nothing of it is in a file.
    dewi.save();
    assert_eq!((dewi.saved_files(), dewi.replica.revision()), before);
    // Long enough ago.
    let until = dewi.root.typing_until().expect("a time");
    assert!(
        !dewi
            .root
            .forget_typing(Some(wire::Timestamp::from_unix_millis(
                until.unix_millis() - 1
            )))
    );
    assert!(dewi.root.forget_typing(Some(until)));
    assert_eq!(dewi.root.typing_in(place), None);
    // What they wrote is here.
    assert!(typing(&mut dewi));
    rani.act(|it| it.post(id, "Selesai"));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(dewi.root.typing_in(place), None);
    // The frame took longer than the message that it was about.
    let now = crate::clock::real_time().unix_millis();
    // Not at the edge of a second, which a fast computer would miss.
    server.set_clock(now - 500);
    rani.act(|it| it.post(id, "Sekarang"));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert!(!typing(&mut dewi));
    server.set_clock(now - 5000);
    rani.act(|it| it.post(id, "Tadi"));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    // They went away.
    assert!(typing(&mut dewi));
    hear(&mut dewi, &[], &[RANI], false);
    assert_eq!(dewi.root.typing_in(place), None);
    assert_eq!(dewi.root.presence_of(there), Some(Presence::Offline));
    // The connection is gone, so nobody knows.
    hear(&mut dewi, &[RANI], &[], false);
    assert!(typing(&mut dewi));
    dewi.cut();
    assert_eq!(dewi.root.presence_of(there), None);
    assert_eq!(dewi.root.typing_in(place), None);
}

/// Written by the application of step 2, with two messages that wait.
const STEP_2: &[u8] = include_bytes!("step_2.json");

#[test]
fn a_copy_of_step_2_is_loaded_again_and_loses_nothing_unsent() {
    let mut server = office(50);
    let mut rani = Device::new(RANI, 1, &server);
    // The ID that the old copy knows it by.
    let id = wire::ConversationId::new(1).expect("small");
    let new = wire::NewChannel {
        id,
        name: "umum".into(),
        description: String::new(),
        is_private: false,
        members: vec![member(DEWI)],
    };
    let batch = Batch {
        id: CommandId::from_bytes([9; 16]),
        commands: vec![wire::Command::CreateChannel(new)],
    };
    server.take(member(RANI), &batch);

    let mut dewi = Device::new(DEWI, 2, &server);
    dewi.replica = Replica::read(STEP_2).expect("it is readable");
    assert!(dewi.replica.needs_snapshot());
    assert_eq!(dewi.replica.waiting(), 1);
    // The file of the workspace holds its place in the list of all of them.
    let bytes = dewi.root.snapshot(Path::new("")).to_bytes(UNIX_EPOCH, &[]);
    let file = SavedFile::read(&bytes, Path::new("")).expect("a good file");
    dewi.root = file.resume(UNIX_EPOCH).0;
    dewi.settle(&mut server);
    assert!(dewi.replica.cursor > Seq(0));
    rani.settle(&mut server);
    let texts = ["ditulis di langkah 2", "dan satu lagi"];
    assert_eq!(rani.texts(id.into()), texts);
    assert_eq!(dewi.texts(id.into()), texts);
    oracle::check(&dewi, &server);
}

#[test]
fn taking_back_two_names_of_a_channel_overwrites_nothing_that_someone_else_chose() {
    let (mut server, mut rani, mut dewi, chat) = two(50);
    let rename = |device: &mut Device, name: &str| {
        let mut settings = device.root.channel_settings(chat).expect("a channel");
        settings.name = name.into();
        let change = device.act(|it| it.edit_channel(chat, &settings));
        change.expect("ok").expect("changed")
    };
    rani.act(|it| it.set_manager(chat, crate::MemberId(DEWI), true))
        .expect("hers");
    let changes = ["satu", "dua"].map(|name| rename(&mut rani, name));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    rename(&mut dewi, "tiga");
    dewi.settle(&mut server);
    // Rani does not know that yet.
    for change in changes.iter().rev() {
        assert!(rani.act(|it| it.undo_chat_change(change)));
    }
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(&*dewi.chat(chat).name, "tiga");
    assert_eq!(&*rani.chat(chat).name, "tiga");
}
