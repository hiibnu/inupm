//! What two people do in chat at the same moment.
#![cfg(debug_assertions)]

mod common;

use common::*;
use inupm_protocol::{
    Answer, ChannelField, Command, MessageContent, NewMessage, Outcome, RecordKey, RefusalReason,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// Both wait for the same lock, so that neither knows of the other. The first
/// one waits longer, so it mostly runs first.
async fn at_once(
    world: &World,
    first: (&Person, Command),
    second: (&Person, Command),
) -> [Answer; 2] {
    let held = world.hold().await;
    let mut waiting = Vec::new();
    for (person, command) in [first, second] {
        let person = person.clone();
        let sent = batch(vec![command]);
        waiting.push(tokio::spawn(async move { person.send(&sent).await }));
        let count = i64::try_from(waiting.len()).unwrap();
        world.wait_for_blocked(count).await;
    }
    held.commit().await.unwrap();
    let [first, second] = waiting.try_into().ok().unwrap();
    [first.await.unwrap(), second.await.unwrap()]
}

fn accepted(answers: &[Answer]) -> usize {
    let accepted = answers.iter();
    accepted
        .filter(|it| it.outcome == Outcome::Accepted)
        .count()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_begin_the_same_conversation(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let start = |members: &[inupm_protocol::MemberId]| Command::StartChat {
        id: conversation_id(),
        members: members.to_vec(),
    };
    let direct = (start(&[dewi.id]), start(&[rani.id]));
    let group = (start(&[dewi.id, budi.id]), start(&[budi.id, rani.id]));
    for (first, second) in [direct, group] {
        let answers = at_once(&world, (rani, first), (dewi, second)).await;
        assert_eq!(accepted(&answers), 2);
        let replaced: Vec<_> = answers.iter().flat_map(|it| &it.replaced).collect();
        assert_eq!(replaced.len(), 1, "one of them is told");
        let kept = replaced[0].to;
        assert_ne!(replaced[0].from, kept);
        for person in [rani, dewi] {
            let copy = person.copy().await;
            assert!(copy.conversations().any(|it| it.id == kept));
            assert!(!copy.conversations().any(|it| it.id == replaced[0].from));
        }
    }
    let count = "SELECT count(*) FROM conversations WHERE kind <> 'channel'";
    assert_eq!(world.number(count).await, 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_choose_the_same(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let make = |is_private| Command::CreateChannel(new_channel("baru", is_private, &[]));
    let answers = at_once(&world, (rani, make(false)), (dewi, make(false))).await;
    assert_eq!(accepted(&answers), 1);
    let taken = refused(RefusalReason::Taken);
    assert!(answers.iter().any(|it| it.outcome == taken));

    // The same reaction of two people is one, and that of one person counts once.
    let message = rani.say(umum, "Halo").await;
    let react = || reacts(message, "👍", true);
    let answers = at_once(&world, (rani, react()), (dewi, react())).await;
    assert_eq!(accepted(&answers), 2);
    let answers = at_once(&world, (rani, react()), (rani, react())).await;
    assert_eq!(accepted(&answers), 2);
    let copy = rani.copy().await;
    let reactions = &copy.message(message).unwrap().reactions;
    assert_eq!(reactions.len(), 1);
    let mut by = reactions[0].by.clone();
    by.sort_unstable();
    assert_eq!(by, [rani.id, dewi.id]);

    // Two managers who both stop: the later one stays.
    let place = rani.make_channel("berdua", false, &[dewi.id]).await;
    let lead = |member, is_manager| Command::SetManager {
        conversation: place,
        member,
        is_manager,
    };
    rani.act(lead(dewi.id, true)).await;
    let first = (rani, lead(rani.id, false));
    let answers = at_once(&world, first, (dewi, lead(dewi.id, false))).await;
    assert_eq!(accepted(&answers), 1);
    let copy = rani.copy().await;
    let channel = copy.conversations().find(|it| it.id == place).unwrap();
    assert_eq!(channel.managers.len(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn something_is_deleted_or_closed_meanwhile(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    for is_first in [true, false] {
        // The delete before or after the other one, in the order asked for.
        let both = async |delete, other| {
            let (delete, other) = ((rani, delete), (dewi, other));
            if is_first {
                at_once(&world, delete, other).await
            } else {
                let [other, delete] = at_once(&world, other, delete).await;
                [delete, other]
            }
        };
        let allowed = if is_first {
            refused(UNAVAILABLE)
        } else {
            Outcome::Accepted
        };
        let message = rani.say(umum, "Kata lama").await;
        let reply = Command::SendMessage(replies(message_id(), umum, message));
        let answers = both(Command::DeleteMessage { message }, reply).await;
        assert_eq!(answers[0].outcome, Outcome::Accepted);
        assert_eq!(answers[1].outcome, allowed);
        let copy = dewi.copy().await;
        let left = copy.message(message).map(|it| &it.content);
        assert_eq!(left, (!is_first).then_some(&MessageContent::Deleted));

        let message = rani.say(umum, "Kata lama").await;
        let passed: NewMessage = passes_on(umum, message);
        let id = passed.id;
        let forward = Command::SendMessage(passed);
        let answers = both(Command::DeleteMessage { message }, forward).await;
        assert_eq!(answers[0].outcome, Outcome::Accepted);
        assert_eq!(answers[1].outcome, allowed);
        let copy = dewi.copy().await;
        assert!(copy.message(message).is_none());
        // The copy is whole or was never made.
        let quote = copy.message(id).and_then(|it| it.quote.as_ref());
        let words = quote.map(|it| it.body.as_str());
        assert_eq!(words, (!is_first).then_some("Kata lama"));

        let name = if is_first { "tutup" } else { "tutup-lagi" };
        let place = rani.make_channel(name, false, &[dewi.id]).await;
        let archive = sets_channel(place, ChannelField::Archived { is_archived: true });
        let id = message_id();
        let answers = both(archive, says(id, place, "Sempat?")).await;
        assert_eq!(answers[0].outcome, Outcome::Accepted);
        assert_eq!(answers[1].outcome, allowed);
        let back = ChannelField::Archived { is_archived: false };
        rani.act(sets_channel(place, back)).await;
        assert_eq!(dewi.copy().await.message(id).is_some(), !is_first);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_reply_and_a_mark_meet(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let root = rani.say(umum, "Halo").await;
    dewi.reply(umum, root).await;
    // Rani chooses while someone makes her a follower: her choice wins.
    let choose = Command::FollowThread {
        thread: root,
        is_followed: false,
    };
    let reply = Command::SendMessage(replies(message_id(), umum, root));
    let answers = at_once(&world, (rani, choose), (dewi, reply)).await;
    assert_eq!(accepted(&answers), 2);
    let copy = rani.copy().await;
    let mark = copy.records.get(&RecordKey::ThreadMark { thread: root });
    let Some(inupm_protocol::Record::ThreadMark(mark)) = mark else {
        panic!("no mark");
    };
    assert!(!mark.is_followed() && mark.is_involved);
    assert_eq!(mark.unread.unwrap().count, 2);
}
