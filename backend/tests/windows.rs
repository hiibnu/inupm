//! That the parts of a history that an application holds are always what the
//! server has there. The rules are in section 20 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use std::collections::BTreeSet;

use common::*;
use inupm_protocol::{
    Access, ChannelField, Command, ConversationId, GoodbyeReason, Lane, Load, MemberId, MessageId,
    NewMessage, Outcome, Position, Record, Scope, Seq, ServerFrame, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// Compares with the rows themselves, without any code of the server.
async fn must_hold_the_rows(copy: &Copy, pool: &PgPool) {
    let tails = copy.tails.iter().map(|(lane, from)| (*lane, *from, None));
    let islands = copy.islands.iter();
    let islands = islands.map(|(lane, (from, to))| (*lane, *from, Some(*to)));
    let mut count = 0;
    for (lane, from, to) in tails.chain(islands) {
        let rows = "
            SELECT id FROM messages m WHERE conversation_id = $1 AND position BETWEEN $2 AND $3
                AND CASE WHEN $4::bigint IS NULL
                    THEN (thread_id IS NULL OR echo_id IS NOT NULL) AND (deleted_at IS NULL
                        OR EXISTS (SELECT 1 FROM messages r WHERE r.thread_id = m.id
                            AND r.workspace_id = m.workspace_id AND r.deleted_at IS NULL))
                    ELSE thread_id = $4 AND deleted_at IS NULL END
            ORDER BY position
        ";
        let query = sqlx::query_scalar::<_, i64>(rows);
        let query = query.bind(i64::from(lane.conversation));
        let query = query.bind(i64::try_from(from.0).unwrap());
        let query = query.bind(to.map_or(i64::MAX, |it| i64::try_from(it.0).unwrap()));
        let query = query.bind(lane.thread.map(i64::from));
        let rows = query.fetch_all(pool).await.unwrap();
        let held = copy.messages().into_iter().filter(|it| {
            let is_in_lane = match lane.thread {
                None => it.conversation == lane.conversation && it.is_in_timeline(),
                Some(thread) => it.reply.is_some_and(|it| it.thread == thread),
            };
            is_in_lane && it.position >= from && to.is_none_or(|to| it.position <= to)
        });
        let held: Vec<_> = held.map(|it| i64::from(it.id)).collect();
        assert_eq!(held, rows, "{lane:?} from {from:?} to {to:?}");
        count += rows.len();
    }
    for record in copy.records.values() {
        // Counted once more in the most simple way.
        let unread = "
            SELECT count(*), min(position) FROM messages
            WHERE conversation_id = $1 AND position > $2 AND author_id <> $3
                AND deleted_at IS NULL AND body IS NOT NULL
                AND CASE WHEN $4::bigint IS NULL
                    THEN thread_id IS NULL OR echo_id IS NOT NULL ELSE thread_id = $4 END
        ";
        let (lane, seen, told) = match record {
            Record::ReadMark(it) => (timeline(it.conversation), it.seen, it.unread),
            Record::ThreadMark(it) => (thread(it.conversation, it.thread), it.seen, it.unread),
            _ => continue,
        };
        let query = sqlx::query_as::<_, (i64, Option<i64>)>(unread);
        let query = query.bind(i64::from(lane.conversation));
        let query = query.bind(i64::try_from(seen.0).unwrap());
        let query = query
            .bind(i64::from(copy.me))
            .bind(lane.thread.map(i64::from));
        let (count, first) = query.fetch_one(pool).await.unwrap();
        let told = told.map(|it| (i64::from(it.count), i64::try_from(it.first.0).unwrap()));
        assert_eq!(told, first.map(|first| (count, first)), "{lane:?}");
    }
    // The head of every reply is there too.
    for message in copy.messages() {
        if let Some(reply) = message.reply {
            assert!(copy.message(reply.thread).is_some());
        }
    }
    assert!(count > 0 || copy.conversations().count() == 0);
}

/// Something that a person could change about what they see.
fn anything(dice: &mut Dice, copy: &Copy, people: &[MemberId]) -> Command {
    let places: Vec<_> = copy.conversations().map(|it| it.id).collect();
    let messages: Vec<MessageId> = copy.messages().iter().map(|it| it.id).collect();
    let mine = copy
        .messages()
        .into_iter()
        .filter(|it| it.author == copy.me);
    let mine: Vec<MessageId> = mine.map(|it| it.id).collect();
    let roots = copy.messages().into_iter().filter(|it| it.reply.is_none());
    let roots: Vec<_> = roots.map(|it| (it.conversation, it.id)).collect();
    let place = dice.pick(&places).unwrap_or_else(conversation_id);
    let person = dice.pick(people).unwrap();
    let message = dice.pick(&messages).unwrap_or_else(message_id);
    let own = dice.pick(&mine).unwrap_or_else(message_id);
    let root = dice.pick(&roots).unwrap_or_else(|| (place, message_id()));
    let position = Position(1 + dice.roll(150) as u64);
    match dice.roll(44) {
        0..=5 => says(message_id(), place, "Kata @Budi"),
        6..=11 => {
            let mut reply = replies(message_id(), root.0, root.1);
            reply.echo = (dice.roll(3) == 0).then(message_id);
            Command::SendMessage(reply)
        }
        12 | 13 => Command::SendMessage(passes_on(place, message)),
        14..=16 => Command::EditMessage {
            message: own,
            body: format!("Kata {}", dice.roll(1000)),
        },
        17..=20 => Command::DeleteMessage { message: own },
        // Whoever deleted it does not see it any more, so any old one will do.
        21..=23 => Command::RestoreMessage { message: own },
        24..=26 => reacts(message, ["👍", "🎉"][dice.roll(2)], dice.roll(3) > 0),
        27 => Command::PinMessage { message },
        28 => Command::UnpinMessage { message },
        29 => Command::SaveMessage { message },
        30 => Command::UnsaveMessage { message },
        31 => Command::MarkRead {
            conversation: place,
            seen: position,
        },
        32 => Command::MarkUnread {
            conversation: place,
            from: position,
        },
        33 => Command::MarkThreadRead {
            thread: root.1,
            seen: position,
        },
        34 => Command::FollowThread {
            thread: root.1,
            is_followed: dice.roll(2) == 0,
        },
        35 | 36 => removes(place, person),
        37..=39 => adds(place, person),
        40 => sets_channel(
            place,
            ChannelField::Privacy {
                is_private: dice.roll(2) == 0,
            },
        ),
        41 => sets_channel(
            place,
            ChannelField::Archived {
                is_archived: dice.roll(3) == 0,
            },
        ),
        42 => Command::SetAccess {
            member: person,
            to: [Access::Member, Access::Guest][dice.roll(2)],
            only_if: None,
        },
        _ => Command::StartChat {
            id: conversation_id(),
            members: vec![person],
        },
    }
}

/// Somewhere that a person could look next.
/// Somebody can also follow a link to one of the `old` ones.
fn any_load(dice: &mut Dice, copy: &Copy, old: &[(ConversationId, MessageId)]) -> Option<Load> {
    let roots = copy
        .messages()
        .into_iter()
        .filter(|it| it.replies.is_some());
    let roots: Vec<_> = roots.map(|it| thread(it.conversation, it.id)).collect();
    let tails: Vec<_> = copy.tails.iter().map(|(lane, it)| (*lane, *it)).collect();
    let islands: Vec<_> = copy.islands.iter().map(|(lane, it)| (*lane, *it)).collect();
    Some(match dice.roll(10) {
        0 | 1 => {
            let (lane, before) = dice.pick(&tails)?;
            Load::Earlier { lane, before }
        }
        2 => Load::Latest {
            lane: dice.pick(&roots)?,
        },
        3 => {
            let (lane, (before, _)) = dice.pick(&islands)?;
            Load::Earlier { lane, before }
        }
        4 | 5 => {
            let (lane, (_, after)) = dice.pick(&islands)?;
            Load::Later { lane, after }
        }
        6 | 7 => {
            let (conversation, message) = dice.pick(old)?;
            let lane = timeline(conversation);
            Load::Around { lane, message }
        }
        8 => {
            let lane = dice.pick(&roots)?;
            let (_, message) = dice.pick(old)?;
            Load::Around { lane, message }
        }
        _ => {
            let marks = copy.records.values().filter_map(|it| match it {
                Record::Pin(it) => Some(it.message),
                Record::Saved(it) => Some(it.message),
                _ => None,
            });
            Load::Messages {
                messages: marks.take(limits::PIECES).collect(),
            }
        }
    })
}

/// More than a page in the channel and in one thread. Gives back what is there.
async fn fill(world: &World, umum: ConversationId) -> Vec<(ConversationId, MessageId)> {
    let root = world.rani.say(umum, "Awal").await;
    let mut old = Vec::new();
    for (person, count) in [(&world.dewi, 200), (&world.budi, 200)] {
        let many = (0..count).map(|nth| {
            let mut new = NewMessage::text(message_id(), umum, "Lama");
            old.push((umum, new.id));
            new.thread = (nth % 3 == 0).then_some(root);
            new.echo = (nth % 9 == 0).then(message_id);
            Command::SendMessage(new)
        });
        let answer = person.send(&batch(many.collect())).await;
        assert_eq!(answer.outcome, Outcome::Accepted);
    }
    old
}

/// Three people, one step after the other, each of whom hears of the others
/// whenever the dice say so.
async fn walk(pool: PgPool, seed: u64) {
    let world = World::new(pool).await;
    let people = [&world.rani, &world.dewi, &world.budi];
    let ids = people.map(|it| it.id);
    let umum = world.rani.channel("umum").await;
    let old = fill(&world, umum).await;
    let mut dice = Dice(seed);
    let mut copies = Vec::new();
    for person in people {
        let copy = person.copy().await;
        let live = person.follow(&copy).await;
        copies.push((copy, live));
    }
    let mut last = Seq(0);
    let mut deleted = Vec::new();
    let mut tally = [0; 4];
    for turn in 0..500 {
        let who = dice.roll(3);
        // A question that is on its way while others go on.
        let asked = if dice.roll(3) == 0 {
            let (copy, live) = &mut copies[who];
            any_load(&mut dice, copy, &old).map(|load| (live.ask(load.clone()), load))
        } else {
            None
        };
        for _ in 0..=dice.roll(3) {
            let who = dice.roll(3);
            let mut command = anything(&mut dice, &copies[who].0, &ids);
            if let Command::RestoreMessage { message } = &mut command
                && let Some(gone) = dice.pick(&deleted)
            {
                *message = gone;
            }
            let gone = match command {
                Command::DeleteMessage { message } => Some(message),
                _ => None,
            };
            let answer = people[who].send(&batch(vec![command])).await;
            if answer.outcome == Outcome::Accepted {
                last = last.max(answer.seq);
                deleted.extend(gone);
                tally[0] += 1;
            }
        }
        if let Some((request, load)) = asked {
            let (copy, live) = &mut copies[who];
            let page = copy.answer(live, request, &load).await;
            tally[1] += usize::from(!page.stretches.is_empty());
        }

        let who = dice.roll(3);
        let (copy, live) = &mut copies[who];
        match dice.roll(20) {
            // The cable is cut, and later everything goes on from there.
            0 | 1 => *live = people[who].follow(copy).await,
            2 => {
                *copy = people[who].copy().await;
                *live = people[who].follow(copy).await;
            }
            3 | 4 => {
                let tails: Vec<_> = copy.tails.iter().map(|(lane, it)| (*lane, *it)).collect();
                if let Some((lane, from)) = dice.pick(&tails) {
                    copy.trim(lane, Position(from.0 + dice.roll(30) as u64));
                }
            }
            5 => {
                let lanes: Vec<Lane> = copy
                    .tails
                    .keys()
                    .chain(copy.islands.keys())
                    .copied()
                    .collect();
                if let Some(lane) = dice.pick(&lanes) {
                    copy.close(lane);
                }
            }
            _ => {}
        }
        if turn % 5 == 0 {
            copy.follow_to(live, last).await;
            copy.must_match(people[who]).await;
            must_hold_the_rows(copy, &world.pool).await;
            tally[2] += copy.islands.len();
            tally[3] += copy.tails.keys().filter(|it| it.thread.is_some()).count();
        }
    }
    assert!(
        tally.iter().all(|it| *it > 10),
        "enough happened: {tally:?}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_held_is_what_is_there(pool: PgPool) {
    walk(pool, 11).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_held_is_what_is_there_in_another_order(pool: PgPool) {
    walk(pool, 2_026).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_long_history_comes_in_pages(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let lane = timeline(umum);
    let ids: Vec<_> = (0..120).map(|_| message_id()).collect();
    let said = ids.iter().map(|it| says(*it, umum, "Halo"));
    rani.send(&batch(said.collect())).await;

    // First only the end, and it says so.
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    assert_eq!(copy.tails[&lane], Position(71));
    assert_eq!(copy.messages().len(), 50);
    let before = Position(71);
    let page = copy.load(&mut live, Load::Earlier { lane, before }).await;
    assert_eq!(
        (page.stretches[0].from, page.stretches[0].to),
        (Position(21), Some(Position(70)))
    );
    let before = Position(21);
    copy.load(&mut live, Load::Earlier { lane, before }).await;
    assert_eq!(
        (copy.tails[&lane], copy.messages().len()),
        (Position(1), 120)
    );

    // Around an old one, and down from there until both parts meet.
    let mut copy = dewi.copy().await;
    let message = ids[9];
    copy.load(&mut live, Load::Around { lane, message }).await;
    assert_eq!(copy.islands[&lane], (Position(1), Position(35)));
    copy.must_match(dewi).await;
    let after = Position(35);
    copy.load(&mut live, Load::Later { lane, after }).await;
    assert!(copy.islands.is_empty());
    assert_eq!(
        (copy.tails[&lane], copy.messages().len()),
        (Position(1), 120)
    );

    // What makes no sense proves nothing.
    for load in [
        Load::Earlier {
            lane,
            before: Position(0),
        },
        Load::Later {
            lane,
            after: Position(121),
        },
        Load::Later {
            lane,
            after: Position(u64::MAX),
        },
        Load::Around {
            lane,
            message: message_id(),
        },
        Load::Latest {
            lane: thread(umum, message_id()),
        },
        Load::Messages {
            messages: ids[..51].to_vec(),
        },
        Load::Unknown,
    ] {
        let page = copy.load(&mut live, load.clone()).await;
        assert!(
            page.stretches.is_empty() && page.records.is_empty(),
            "{load:?}"
        );
    }
    let before = Position(u64::MAX);
    let page = copy.load(&mut live, Load::Earlier { lane, before }).await;
    assert_eq!(page.stretches[0].from, Position(71));
    let after = Position(120);
    let page = copy.load(&mut live, Load::Later { lane, after }).await;
    assert_eq!((page.stretches[0].to, page.records.len()), (None, 0));

    // Long texts end a page early, and nothing is left out.
    let long = "\u{1f34a}".repeat(limits::MESSAGE);
    let many = (0..20).map(|_| says(message_id(), umum, &long));
    let last = rani.send(&batch(many.collect())).await.seq;
    copy.follow_to(&mut live, last).await;
    let fresh = dewi.copy().await;
    assert_eq!(fresh.tails[&lane], Position(134));
    copy.must_match(dewi).await;

    // Someone who is not in it reads it the same way.
    dewi.act(removes(umum, dewi.id)).await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    assert!(copy.messages().is_empty() && copy.has(Scope::Conversation { id: umum }));
    let floor = copy.tails[&lane];
    let page = copy
        .load(
            &mut live,
            Load::Earlier {
                lane,
                before: floor,
            },
        )
        .await;
    assert_eq!(page.stretches[0].to, Some(Position(floor.0 - 1)));
    // Joining brings nothing that is not asked for, and loses nothing.
    let last = dewi.act(adds(umum, dewi.id)).await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(dewi).await;
    must_hold_the_rows(&copy, &world.pool).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn threads_come_with_their_end(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let mut roots = Vec::new();
    for nth in 0..20 {
        let root = dewi.say(umum, "Tanya").await;
        for _ in 0..=nth % 5 {
            rani.reply(umum, root).await;
        }
        roots.push(root);
    }
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let page = copy.load(&mut live, Load::Threads { before: None }).await;
    assert_eq!(page.stretches.len(), limits::THREADS);
    let first = page.stretches.iter().map(|it| it.lane.thread.unwrap());
    let mut found: Vec<_> = first.collect();
    // The last one has five replies, of which three come.
    let lane = thread(umum, roots[19]);
    let count = copy.messages().into_iter();
    let count = count.filter(|it| it.reply.is_some_and(|it| it.thread == roots[19]));
    assert_eq!(count.count(), limits::THREAD_REPLIES);
    assert!(copy.tails[&lane] > Position(1));
    let page = copy
        .load(&mut live, Load::Threads { before: page.next })
        .await;
    assert_eq!((page.stretches.len(), page.next), (5, None));
    found.extend(page.stretches.iter().map(|it| it.lane.thread.unwrap()));
    roots.reverse();
    assert_eq!(
        found, roots,
        "the last one replied to first, and none twice"
    );
    copy.must_match(dewi).await;
    must_hold_the_rows(&copy, &world.pool).await;

    // One that she does not follow any more is not in the list.
    let unfollow = Command::FollowThread {
        thread: roots[0],
        is_followed: false,
    };
    dewi.act(unfollow).await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let page = copy.load(&mut live, Load::Threads { before: None }).await;
    assert_eq!(page.stretches[0].lane.thread, Some(roots[1]));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_asks_too_much_is_sent_away(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.dewi.channel("umum").await;
    let lane = timeline(umum);
    let copy = world.dewi.copy().await;
    let mut live = world.dewi.follow(&copy).await;
    // Eight wait their turn and all are answered, in order.
    for _ in 0..limits::LOADS {
        live.ask(Load::Latest { lane });
    }
    for nth in 1..=limits::LOADS {
        let Some(ServerFrame::Page(page)) = live.numbered().await else {
            panic!("no page");
        };
        assert_eq!(page.request as usize, nth);
    }
    // The database is slow, and somebody does not wait.
    let other = world.budi.copy().await;
    let mut calm = world.budi.follow(&other).await;
    let mut held = Vec::new();
    for _ in 0..world.pool.options().get_max_connections() {
        held.push(world.pool.acquire().await.unwrap());
    }
    for _ in 0..12 {
        live.ask(Load::Latest { lane });
    }
    let last = async {
        while let Some(frame) = live.numbered().await {
            if let ServerFrame::Goodbye { reason } = frame {
                return Some(reason);
            }
        }
        None
    };
    assert_eq!(last.await, Some(GoodbyeReason::ComeBack));
    drop(held);
    calm.ask(Load::Latest { lane });
    assert!(matches!(calm.numbered().await, Some(ServerFrame::Page(_))));
}

/// Without a doubt about what a conversation holds that nobody wrote in.
#[sqlx::test(migrator = "MIGRATOR")]
async fn an_empty_place_is_known_to_be_empty(pool: PgPool) {
    let world = World::new(pool).await;
    let direct: ConversationId = world.rani.start(&[world.dewi.id]).await;
    let copy = world.dewi.copy().await;
    assert_eq!(copy.tails[&timeline(direct)], Position(1));
    let all: BTreeSet<_> = copy.tails.keys().map(|it| it.conversation).collect();
    assert_eq!(all.len(), copy.conversations().count());
}
