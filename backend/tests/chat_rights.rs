//! That chat between people stays between them, and that asking about it tells
//! nothing.
#![cfg(debug_assertions)]

mod common;

use common::*;
use inupm_protocol::{
    Answer, ChannelField, ChatLine, Command, ConversationId, Emoji, Load, MemberId, MessageContent,
    MessageId, NewMessage, Outcome, Position, Posting, RecordKey, RefusalReason, ServerFrame,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn sends(new: NewMessage) -> Command {
    Command::SendMessage(new)
}

/// Everything that can be tried on a place and a message in it.
fn probes(
    conversation: ConversationId,
    message: MessageId,
    open: ConversationId,
    mine: MessageId,
    me: MemberId,
) -> Vec<Command> {
    vec![
        says(message_id(), conversation, "Halo"),
        sends(replies(message_id(), conversation, message)),
        // A thread of another place.
        sends(replies(message_id(), open, message)),
        sends(passes_on(open, message)),
        sends(passes_on(conversation, mine)),
        Command::EditMessage {
            message,
            body: "Halo".to_owned(),
        },
        Command::DeleteMessage { message },
        Command::RestoreMessage { message },
        Command::MarkRead {
            conversation,
            seen: Position(1),
        },
        Command::MarkUnread {
            conversation,
            from: Position(1),
        },
        Command::MarkThreadRead {
            thread: message,
            seen: Position(1),
        },
        Command::FollowThread {
            thread: message,
            is_followed: true,
        },
        reacts(message, "👍", true),
        reacts(message, "👍", false),
        Command::PinMessage { message },
        Command::UnpinMessage { message },
        Command::SaveMessage { message },
        sets_channel(
            conversation,
            ChannelField::Name {
                value: "baru".to_owned(),
            },
        ),
        sets_channel(conversation, ChannelField::Archived { is_archived: true }),
        Command::ChangeChannel {
            conversation,
            to: ChannelField::Privacy { is_private: true },
            only_if: Some(ChannelField::Privacy { is_private: false }),
        },
        Command::SetManager {
            conversation,
            member: me,
            is_manager: true,
        },
        adds(conversation, me),
        removes(conversation, me),
    ]
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn hidden_and_missing_look_the_same(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    // Budi is asked into one place, and an open one goes on without him.
    let set_guest = "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2";
    world.sql(set_guest, budi.id).await;
    let umum = rani.channel("umum").await;
    let third = world.device().sign_in(&mailbox::address("eka")).await.0;
    let eka = third
        .join(rani.link_token().await, "Eka")
        .await
        .map(|it| third.person(&it))
        .unwrap();

    let places = [
        rani.channel("keuangan").await,
        rani.make_channel("terbuka", false, &[dewi.id]).await,
        rani.start(&[dewi.id]).await,
        rani.start(&[dewi.id, eka.id]).await,
        rani.make_channel("arsip", true, &[dewi.id]).await,
    ];
    let mut hidden = Vec::new();
    for place in places {
        let message = rani.say(place, "Rahasia").await;
        dewi.reply(place, message).await;
        dewi.act(reacts(message, "🎉", true)).await;
        rani.act(Command::PinMessage { message }).await;
        hidden.push((place, message));
    }
    let archived = ChannelField::Archived { is_archived: true };
    rani.act(sets_channel(places[4], archived)).await;
    let foreign = world.sari.channel("umum").await;
    hidden.push((foreign, world.sari.say(foreign, "Rahasia dagang").await));
    let missing = (conversation_id(), message_id());

    let mine = budi.say(umum, "Halo").await;
    let before = rani.copy().await;
    let truth = world.dump(&["conversations", "messages", "pins"]).await;
    let ask = async |(place, message)| {
        let mut answers = Vec::new();
        for command in probes(place, message, umum, mine, budi.id) {
            let sent = batch(vec![command.clone()]);
            let (status, body) = budi.post(&sent).await;
            assert_eq!(status, 200);
            let answer: Answer = serde_json::from_str(&body).unwrap();
            assert_eq!(answer.outcome, refused(UNAVAILABLE), "{command:?}");
            answers.push(body.replace(&sent.id.to_string(), ""));
        }
        // Taking a mark away that is not there does nothing, whatever it is on.
        let answer = budi
            .send(&batch(vec![Command::UnsaveMessage { message }]))
            .await;
        answers.push(format!("{:?} {:?}", answer.outcome, answer.seq));
        answers
    };
    let nothing = ask(missing).await;
    for place in &hidden {
        assert_eq!(ask(*place).await, nothing);
    }
    // An ID that is taken is as bad as any other, wherever it is.
    let (place, message) = hidden[0];
    let mut channel = new_channel("baru", true, &[]);
    channel.id = place;
    for command in [
        Command::StartChat {
            id: place,
            members: vec![rani.id],
        },
        sends(NewMessage {
            echo: Some(message),
            ..replies(message_id(), umum, mine)
        }),
    ] {
        assert_eq!(budi.try_to(command).await, refused(UNAVAILABLE));
    }
    let taken = Command::CreateChannel(channel);
    assert_eq!(eka.try_to(taken).await, refused(UNAVAILABLE));

    // The same with questions.
    let copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let mut look = async |(place, message)| {
        let mut pages = Vec::new();
        for lane in [timeline(place), thread(place, message)] {
            for load in [
                Load::Latest { lane },
                Load::Earlier {
                    lane,
                    before: Position(100),
                },
                Load::Later {
                    lane,
                    after: Position(0),
                },
                Load::Around { lane, message },
            ] {
                live.ask(load);
                let Some(ServerFrame::Page(mut page)) = live.numbered().await else {
                    panic!("no page");
                };
                page.request = 0;
                pages.push(page);
            }
        }
        live.ask(Load::Messages {
            messages: vec![message],
        });
        let Some(ServerFrame::Page(page)) = live.numbered().await else {
            panic!("no page");
        };
        assert_eq!(page.records, []);
        pages
    };
    let nothing = look(missing).await;
    assert!(
        nothing
            .iter()
            .all(|it| it.stretches.is_empty() && it.records.is_empty())
    );
    for place in &hidden {
        assert_eq!(look(*place).await, nothing);
    }

    assert_eq!(before.records, rani.copy().await.records);
    let now = world.dump(&["conversations", "messages", "pins"]).await;
    assert!(truth == now, "nothing changed");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_hidden_is_ever_sent(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;

    let place = rani.make_channel("rahasia-besar", true, &[dewi.id]).await;
    let direct = rani.start(&[dewi.id]).await;
    let mut secrets = vec![place.to_string(), direct.to_string()];
    for hidden in [place, direct] {
        let message = rani.say(hidden, "Kata rahasia").await;
        let reply = dewi.reply(hidden, message).await;
        for command in [
            reacts(message, "🦀", true),
            Command::PinMessage { message: reply },
            Command::SaveMessage { message },
            Command::MarkUnread {
                conversation: hidden,
                from: Position(1),
            },
            Command::EditMessage {
                message: reply,
                body: "Kata rahasia baru".to_owned(),
            },
            Command::DeleteMessage { message: reply },
            Command::RestoreMessage { message: reply },
        ] {
            dewi.act(command).await;
        }
        rani.act(Command::DeleteMessage { message }).await;
        secrets.extend([message.to_string(), reply.to_string()]);
    }
    // A project that belongs to one of the hidden places says nothing of it, and
    // a visible place says that it has one, not which.
    let gudang = rani.project("Gudang").await;
    let link = |value| ChannelField::Project { value };
    rani.act(sets_channel(place, link(Some(gudang)))).await;
    assert!(!live.heard.contains("ahasia"));

    // Passing on tells the words, because someone decided so, and not from
    // where to whoever is not there.
    let told = rani.say(place, "Boleh diceritakan").await;
    secrets.push(told.to_string());
    let passed = passes_on(umum, told);
    let id = passed.id;
    let last = rani.act(sends(passed)).await;
    copy.follow_to(&mut live, last).await;
    let quote = |copy: &Copy| copy.message(id).unwrap().quote.clone().unwrap();
    assert_eq!(quote(&copy).body, "Boleh diceritakan");
    assert_eq!(quote(&copy).source, None);
    let source = quote(&dewi.copy().await).source.unwrap();
    assert_eq!((source.conversation, source.message), (place, told));
    // From there on it is the original that is passed on, not the words between.
    let last = budi.act(sends(passes_on(umum, id))).await;
    copy.follow_to(&mut live, last).await;
    copy.load(
        &mut live,
        Load::Latest {
            lane: timeline(umum),
        },
    )
    .await;
    copy.load(&mut live, Load::Threads { before: None }).await;
    copy.must_match(budi).await;
    let (_, snapshot) = budi
        .get(&inupm_protocol::http::snapshot(budi.workspace))
        .await;
    for secret in &secrets {
        assert!(!live.heard.contains(secret) && !snapshot.contains(secret));
    }

    // With the place comes the origin of what is loaded from then on, and with
    // it goes everything that was held, also single messages.
    rani.act(adds(place, budi.id)).await;
    let marks = budi.act(Command::SaveMessage { message: told }).await;
    copy.follow_to(&mut live, marks).await;
    let messages = vec![told];
    copy.load(&mut live, Load::Messages { messages }).await;
    let lane = thread(place, told);
    dewi.reply(place, told).await;
    copy.load(&mut live, Load::Latest { lane }).await;
    assert!(copy.message(told).is_some());
    copy.must_match(budi).await;
    let last = rani.act(removes(place, budi.id)).await;
    copy.follow_to(&mut live, last).await;
    assert!(copy.has(inupm_protocol::Scope::Conversation { id: umum }));
    assert!(!copy.has(inupm_protocol::Scope::Conversation { id: place }));
    copy.must_match(budi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_place_left_by_a_deleted_message_says_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;

    let source = rani.say(umum, "Kata rahasia").await;
    let mut root = passes_on(umum, source);
    root.body = "Kata rahasia".to_owned();
    let root = {
        let id = root.id;
        rani.act(sends(root)).await;
        id
    };
    let first = dewi.reply(umum, root).await;
    rani.act(reacts(root, "🦀", true)).await;
    dewi.act(Command::PinMessage { message: root }).await;
    dewi.act(Command::SaveMessage { message: root }).await;
    let last = rani.act(Command::DeleteMessage { message: root }).await;
    copy.follow_to(&mut live, last).await;
    let left = copy.message(root).unwrap().clone();
    assert_eq!(left.content, MessageContent::Deleted);
    assert!(left.quote.is_none() && left.reactions.is_empty());
    assert_eq!(left.replies.as_ref().unwrap().count, 1);
    for key in [
        RecordKey::Pin { message: root },
        RecordKey::Saved { message: root },
    ] {
        assert!(!copy.records.contains_key(&key));
    }
    copy.must_match(dewi).await;
    let fresh = dewi.snapshot().await;
    let fresh = serde_json::to_string(&fresh).unwrap();
    assert_eq!(fresh.matches("Kata rahasia").count(), 1, "only the source");

    // Nothing can be done with it but answering.
    for command in [
        reacts(root, "🎉", true),
        Command::PinMessage { message: root },
        Command::SaveMessage { message: root },
        sends(passes_on(umum, root)),
    ] {
        assert_eq!(rani.try_to(command).await, refused(UNAVAILABLE));
    }
    let edit = Command::EditMessage {
        message: root,
        body: "Lagi".to_owned(),
    };
    assert_eq!(rani.try_to(edit).await, refused(UNAVAILABLE));
    let second = rani.reply(umum, root).await;

    // Its place goes with the last reply, and is back with one.
    rani.act(Command::DeleteMessage { message: second }).await;
    let last = dewi.act(Command::DeleteMessage { message: first }).await;
    copy.follow_to(&mut live, last).await;
    assert!(copy.message(root).is_none());
    let reply = sends(replies(message_id(), umum, root));
    assert_eq!(dewi.try_to(reply).await, refused(UNAVAILABLE));
    copy.must_match(dewi).await;
    let last = dewi.act(Command::RestoreMessage { message: first }).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(copy.message(root).unwrap().content, MessageContent::Deleted);
    let last = rani.act(Command::RestoreMessage { message: root }).await;
    copy.follow_to(&mut live, last).await;
    let back = copy.message(root).unwrap();
    assert!(back.quote.is_some() && back.reactions.len() == 1);
    assert!(copy.records.contains_key(&RecordKey::Pin { message: root }));
    assert!(
        copy.records
            .contains_key(&RecordKey::Saved { message: root })
    );
    copy.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn who_leads_a_channel_decides_about_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let pribadi = rani.project("Pribadi").await;
    let place = dewi.make_channel("kirim", false, &[rani.id]).await;
    let name = |value: &str| ChannelField::Name {
        value: value.to_owned(),
    };
    let describe = ChannelField::Description {
        value: "Barang keluar".to_owned(),
    };
    let every = [
        name("kirim-barang"),
        describe,
        ChannelField::Privacy { is_private: true },
        ChannelField::Posting {
            value: Posting::Managers,
        },
        ChannelField::Project {
            value: Some(gudang),
        },
        ChannelField::Archived { is_archived: true },
    ];
    // Not the owner of the company, who is in it, and nobody from outside.
    for field in &every {
        for person in [rani, budi] {
            let outcome = person.try_to(sets_channel(place, field.clone())).await;
            assert_eq!(outcome, refused(UNAVAILABLE), "{field:?}");
        }
    }
    let lead = |member, is_manager| Command::SetManager {
        conversation: place,
        member,
        is_manager,
    };
    assert_eq!(rani.try_to(lead(rani.id, true)).await, refused(UNAVAILABLE));
    // Someone who is not in it cannot lead it, and the last one cannot stop.
    assert_eq!(dewi.try_to(lead(budi.id, true)).await, refused(UNAVAILABLE));
    let stop = dewi.try_to(lead(dewi.id, false)).await;
    assert_eq!(stop, refused(UNAVAILABLE));
    // A private project is nobody else's.
    let private = ChannelField::Project {
        value: Some(pribadi),
    };
    for person in [rani, dewi] {
        let outcome = person.try_to(sets_channel(place, private.clone())).await;
        assert_eq!(outcome, refused(UNAVAILABLE));
    }

    for field in &every {
        let first = dewi.act(sets_channel(place, field.clone())).await;
        // The same again is nothing.
        let again = dewi.act(sets_channel(place, field.clone())).await;
        assert_eq!(first, again, "{field:?}");
    }
    // Archived: only this can be taken back.
    let back = ChannelField::Archived { is_archived: false };
    for command in [
        sets_channel(place, name("lagi")),
        lead(rani.id, true),
        adds(place, budi.id),
        says(message_id(), place, "Halo"),
    ] {
        assert_eq!(dewi.try_to(command).await, refused(UNAVAILABLE));
    }
    dewi.act(sets_channel(place, back)).await;
    let undo = Command::ChangeChannel {
        conversation: place,
        to: name("kirim"),
        only_if: Some(name("kirim-lain")),
    };
    dewi.act(undo).await;

    // Only managers write in the channel itself, and everyone in threads.
    let message = dewi.say(place, "Pengumuman").await;
    let post = says(message_id(), place, "Halo");
    assert_eq!(rani.try_to(post).await, refused(UNAVAILABLE));
    rani.reply(place, message).await;
    let echoed = NewMessage {
        echo: Some(message_id()),
        ..replies(message_id(), place, message)
    };
    let echoed = sends(echoed);
    assert_eq!(rani.try_to(echoed.clone()).await, refused(UNAVAILABLE));
    dewi.act(lead(rani.id, true)).await;
    rani.act(echoed).await;

    let copy = dewi.copy().await;
    let channel = copy.conversations().find(|it| it.id == place).unwrap();
    assert_eq!(channel.name, "kirim-barang");
    assert_eq!(channel.description, "Barang keluar");
    assert_eq!(channel.managers, [dewi.id, rani.id]);
    assert_eq!(channel.project, Some(gudang));
    assert!(channel.is_private && !channel.is_archived);
    let lines = copy.messages().into_iter();
    let lines: Vec<_> = lines
        .filter(|it| it.conversation == place)
        .filter_map(|it| match &it.content {
            MessageContent::Line { line } => Some(line.clone()),
            _ => None,
        })
        .collect();
    let expected = [
        ChatLine::Joined,
        ChatLine::Added {
            members: vec![rani.id],
        },
        ChatLine::Renamed {
            from: "kirim".to_owned(),
            to: "kirim-barang".to_owned(),
        },
        ChatLine::Described,
        ChatLine::Privacy { is_private: true },
        ChatLine::Posting {
            posting: Posting::Managers,
        },
        ChatLine::Project {
            is_linked: true,
            project: Some(gudang),
        },
        ChatLine::Archived { is_archived: true },
        ChatLine::Archived { is_archived: false },
        ChatLine::Manager {
            member: rani.id,
            is_manager: true,
        },
    ];
    assert_eq!(lines, expected);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_name_tells_nothing_about_a_hidden_channel(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let taken = refused(RefusalReason::Taken);
    let name = |place, value: &str| {
        let value = value.to_owned();
        sets_channel(place, ChannelField::Name { value })
    };
    let makes = |name: &str, is_private| {
        let new = new_channel(name, is_private, &[]);
        Command::CreateChannel(new)
    };
    // "keuangan" is private, and Budi is not in it.
    for is_private in [false, true] {
        assert_eq!(rani.try_to(makes("keuangan", is_private)).await, taken);
        assert_eq!(budi.try_to(makes("umum", is_private)).await, taken);
    }
    let second = budi.make_channel("keuangan", false, &[]).await;
    let keuangan = rani.channel("keuangan").await;
    // The hidden one cannot become open under a name that is there.
    let open = |is_private| ChannelField::Privacy { is_private };
    let copy = rani.copy().await;
    let hidden = copy.conversations();
    let hidden = hidden.filter(|it| it.name == "keuangan" && it.is_private);
    let hidden = hidden.map(|it| it.id).next().unwrap();
    assert!([hidden, second].contains(&keuangan));
    assert_eq!(rani.try_to(sets_channel(hidden, open(false))).await, taken);
    rani.act(name(hidden, "uang")).await;
    let mut before = budi.copy().await;
    let mut live = budi.follow(&before).await;
    let last = rani.act(sets_channel(hidden, open(false))).await;
    before.follow_to(&mut live, last).await;
    assert!(before.conversations().any(|it| it.id == hidden));
    before.must_match(budi).await;
    // Closed again, it is gone for him, and stays for those in it.
    let last = rani.act(sets_channel(hidden, open(true))).await;
    before.follow_to(&mut live, last).await;
    assert!(!before.conversations().any(|it| it.id == hidden));
    before.must_match(budi).await;
    assert!(dewi.copy().await.conversations().any(|it| it.id == hidden));
    // An archived one keeps its name.
    let archived = ChannelField::Archived { is_archived: true };
    budi.act(sets_channel(second, archived)).await;
    assert_eq!(dewi.try_to(makes("keuangan", false)).await, taken);

    // Nothing but the name that the application makes itself.
    for bad in ["", "Umum", "dua kata", "a--b", &"x".repeat(61)] {
        assert_eq!(rani.try_to(makes(bad, false)).await, refused(INVALID));
        assert_eq!(rani.try_to(name(hidden, bad)).await, refused(INVALID));
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn between_people_nobody_else_comes_in(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let direct = dewi.start(&[budi.id]).await;
    let message = dewi.say(direct, "Hanya berdua").await;
    // Not even the owner of the company.
    assert!(!rani.copy().await.conversations().any(|it| it.id == direct));
    // Its two never change.
    for command in [
        adds(direct, rani.id),
        removes(direct, budi.id),
        removes(direct, dewi.id),
        sets_channel(direct, ChannelField::Privacy { is_private: false }),
        sets_channel(direct, ChannelField::Archived { is_archived: true }),
        Command::SetManager {
            conversation: direct,
            member: dewi.id,
            is_manager: true,
        },
    ] {
        let outcome = dewi.try_to(command.clone()).await;
        assert_eq!(outcome, refused(UNAVAILABLE), "{command:?}");
    }
    assert_eq!(budi.start(&[dewi.id]).await, direct);

    let start = |members: Vec<MemberId>| Command::StartChat {
        id: conversation_id(),
        members,
    };
    for wrong in [vec![], vec![dewi.id], vec![budi.id, budi.id]] {
        assert_eq!(dewi.try_to(start(wrong)).await, refused(INVALID));
    }
    let stranger = start(vec![world.sari.id]);
    assert_eq!(dewi.try_to(stranger).await, refused(UNAVAILABLE));

    // A group is found by its people, whoever asks and in whatever order.
    let group = dewi.start(&[budi.id, rani.id]).await;
    assert_ne!(group, direct);
    assert_eq!(rani.start(&[dewi.id, budi.id]).await, group);
    budi.act(removes(group, rani.id)).await;
    assert!(!rani.copy().await.conversations().any(|it| it.id == group));
    for member in [dewi.id, budi.id] {
        let outcome = dewi.try_to(removes(group, member)).await;
        assert_eq!(outcome, refused(UNAVAILABLE), "two stay");
    }
    assert_eq!(
        rani.try_to(adds(group, rani.id)).await,
        refused(UNAVAILABLE)
    );
    // Two in a group are not the direct conversation of both.
    assert_eq!(budi.start(&[dewi.id]).await, direct);
    let other = rani.start(&[dewi.id, budi.id]).await;
    assert_ne!(other, group);
    dewi.act(adds(group, rani.id)).await;
    // Now two groups have the same people. The older one counts.
    assert_eq!(rani.start(&[dewi.id, budi.id]).await, group.min(other));

    // Someone who left the company leaves what was said, and nobody writes to
    // them any more.
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    for command in [
        says(message_id(), direct, "Masih di sana?"),
        reacts(message, "👍", true),
        Command::DeleteMessage { message },
    ] {
        assert_eq!(dewi.try_to(command).await, refused(UNAVAILABLE));
    }
    let gone = start(vec![budi.id]);
    assert_eq!(dewi.try_to(gone).await, refused(UNAVAILABLE));
    dewi.say(group, "Kita teruskan").await;
    let copy = dewi.copy().await;
    assert!(copy.message(message).is_some());
    copy.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_batch_sent_again_counts_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let direct = dewi.start(&[rani.id]).await;
    let root = rani.say(umum, "Halo").await;
    let id = conversation_id();
    let mut reply = replies(message_id(), umum, root);
    reply.echo = Some(message_id());
    let sent = batch(vec![
        Command::StartChat {
            id,
            members: vec![dewi.id],
        },
        // Means the one that was there already.
        says(message_id(), id, "Hai"),
        sends(reply),
        reacts(root, "👍", true),
        Command::PinMessage { message: root },
        Command::SaveMessage { message: root },
        Command::CreateChannel(new_channel("baru", true, &[dewi.id])),
    ]);
    let first = rani.send(&sent).await;
    assert_eq!(first.outcome, Outcome::Accepted);
    assert_eq!(first.replaced.len(), 1);
    assert_eq!((first.replaced[0].from, first.replaced[0].to), (id, direct));
    let tables = [
        "conversations",
        "messages",
        "reactions",
        "pins",
        "saved_messages",
        "thread_marks",
        "events",
    ];
    let before = world.dump(&tables).await;
    let (again, at_once) = tokio::join!(rani.send(&sent), rani.send(&sent));
    assert_eq!((&again, &at_once), (&first, &first));
    assert_eq!(before, world.dump(&tables).await);
    let copy = dewi.copy().await;
    let texts = copy.messages().into_iter();
    assert_eq!(texts.filter(|it| it.conversation == direct).count(), 1);

    // All or nothing, also with what was made before the refused one.
    let half = batch(vec![
        Command::CreateChannel(new_channel("setengah", false, &[])),
        Command::StartChat {
            id: conversation_id(),
            members: vec![dewi.id, world.budi.id],
        },
        reacts(message_id(), "👍", true),
    ]);
    let answer = rani.send(&half).await;
    assert!(matches!(answer.outcome, Outcome::Refused(it) if it.command == 2));
    assert_eq!(answer.replaced, []);
    assert_eq!(before, world.dump(&tables).await);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_makes_no_sense_is_invalid(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let root = rani.say(umum, "Halo").await;
    let reply = rani.reply(umum, root).await;
    let plain = |text: &str| reacts(root, text, true);
    let same = message_id();
    let invalid = [
        says(message_id(), umum, " \n"),
        sends(NewMessage {
            echo: Some(message_id()),
            ..NewMessage::text(message_id(), umum, "Halo")
        }),
        sends(NewMessage {
            echo: Some(same),
            ..replies(same, umum, root)
        }),
        plain(""),
        plain("ab"),
        Command::MarkUnread {
            conversation: umum,
            from: Position(0),
        },
        Command::ChangeChannel {
            conversation: umum,
            to: ChannelField::Privacy { is_private: true },
            only_if: Some(ChannelField::Archived { is_archived: false }),
        },
        sets_channel(
            umum,
            ChannelField::Description {
                value: "x".repeat(1_001),
            },
        ),
    ];
    for command in invalid {
        let outcome = rani.try_to(command.clone()).await;
        assert_eq!(outcome, refused(INVALID), "{command:?}");
    }
    let unsupported = [
        Command::React {
            message: root,
            emoji: Emoji::Unknown,
            is_on: true,
        },
        sets_channel(umum, ChannelField::Unknown),
        Command::Unknown,
    ];
    for command in unsupported {
        let outcome = rani.try_to(command.clone()).await;
        assert_eq!(outcome, refused(RefusalReason::Unsupported), "{command:?}");
    }
    // A thread is one deep, and stays in its place.
    let keuangan = rani.channel("keuangan").await;
    for command in [
        sends(replies(message_id(), umum, reply)),
        sends(replies(message_id(), keuangan, root)),
        Command::FollowThread {
            thread: reply,
            is_followed: true,
        },
    ] {
        assert_eq!(rani.try_to(command).await, refused(UNAVAILABLE));
    }
    // The second name of a reply names nothing.
    let echo = message_id();
    let echoed = NewMessage {
        echo: Some(echo),
        ..replies(message_id(), umum, root)
    };
    rani.act(sends(echoed)).await;
    for command in [
        reacts(echo, "👍", true),
        Command::DeleteMessage { message: echo },
        says(echo, umum, "Halo"),
        sends(replies(message_id(), umum, echo)),
    ] {
        assert_eq!(rani.try_to(command).await, refused(UNAVAILABLE));
    }

    // As much as there may be, and no more.
    let full = refused(RefusalReason::Full);
    let letters = (0..50).map(|it| char::from_u32(0x1f600 + it).unwrap().to_string());
    let some: Vec<_> = letters.map(|it| plain(&it)).collect();
    assert_eq!(rani.send(&batch(some)).await.outcome, Outcome::Accepted);
    assert_eq!(dewi.try_to(plain("🦀")).await, full);
    dewi.act(plain("\u{1f600}")).await;
    let many: Vec<_> = (0..200).map(|_| message_id()).collect();
    let said = many.iter().map(|it| says(*it, umum, "Penting"));
    rani.send(&batch(said.collect())).await;
    let pins = many.iter().map(|it| Command::PinMessage { message: *it });
    let pinned = dewi.send(&batch(pins.collect())).await;
    assert_eq!(pinned.outcome, Outcome::Accepted);
    assert_eq!(
        rani.try_to(Command::PinMessage { message: root }).await,
        full
    );
    // One that is out of sight leaves room.
    rani.act(Command::DeleteMessage { message: many[0] }).await;
    rani.act(Command::PinMessage { message: root }).await;
}
