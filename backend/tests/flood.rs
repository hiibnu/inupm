//! One member who fills the inboxes of everyone else. Section 49 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use std::time::{Duration, Instant};

use common::{own::*, work::*, *};
use inupm_protocol::{Command, ConversationId, TaskField, http::ErrorBody};
use inupm_server::MIGRATOR;
use sqlx::PgPool;
use tokio::time::sleep;

/// As many as make 500 with Rani, Dewi, and Budi, all in `umum`.
async fn five_hundred(world: &World) -> ConversationId {
    let umum = world.rani.channel("umum").await;
    let add = "
        WITH people AS (
            INSERT INTO accounts (email, name)
            SELECT 'a' || nth || '@many.test', 'Orang ' || nth
            FROM generate_series(1, 497) AS nth RETURNING id, name
        ), members AS (
            INSERT INTO members (workspace_id, account_id, name, access)
            SELECT $1, id, name, 'member' FROM people RETURNING id
        )
        INSERT INTO conversation_members (workspace_id, conversation_id, member_id, place)
        SELECT $1, $2, id, 1000 + row_number() OVER () FROM members
    ";
    world.sql(add, umum).await;
    umum
}

const ITEMS: &str = "SELECT count(*) FROM inbox_items";

/// Whatever `next` makes, as fast as the server takes it, for a minute. Returns
/// how many commands were accepted.
async fn for_a_minute(who: &Person, mut next: impl FnMut() -> Command) -> usize {
    let began = Instant::now();
    let left = || Duration::from_mins(1).saturating_sub(began.elapsed());
    let mut done = 0;
    while !left().is_zero() {
        let sent = batch((0..50).map(|_| next()).collect());
        loop {
            let (status, body) = who.post(&sent).await;
            if status == 200 {
                assert!(body.contains("accepted"), "{body}");
                done += sent.commands.len();
                break;
            }
            assert_eq!(status, 429, "{body}");
            let error: ErrorBody = serde_json::from_str(&body).unwrap();
            let wait = Duration::from_secs(error.wait.unwrap().into());
            sleep(wait.min(left())).await;
            if left().is_zero() {
                break;
            }
        }
    }
    done
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "only measures"]
async fn how_much_one_member_makes_in_a_minute(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = five_hundred(&world).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let task = rani.plan(rani.project("Gudang").await, "Bolak-balik").await;
    let words = dewi.say(umum, "Halo").await;
    let mut turn = 0_u32;
    let kind = std::env::var("FLOOD").unwrap_or_else(|_| "calls".to_owned());
    let root = if kind == "replies" {
        let root = dewi.say(umum, "@kanal rapat").await;
        dewi.reply(umum, root).await;
        Some(root)
    } else {
        None
    };
    let before = world.number(ITEMS).await;
    let began = Instant::now();
    let done = for_a_minute(rani, || {
        turn += 1;
        match kind.as_str() {
            "calls" => says(message_id(), umum, "@kanal"),
            "replies" => Command::SendMessage(replies(message_id(), umum, root.unwrap())),
            "reactions" => reacts(words, "👍", turn % 2 == 1),
            "tasks" => {
                let value = if turn % 2 == 1 { dewi.id } else { budi.id };
                sets(task, TaskField::Owner { value })
            }
            other => panic!("{other}"),
        }
    })
    .await;
    let made = world.number(ITEMS).await - before;
    let raised = "SELECT count(DISTINCT raised) FROM inbox_items";
    println!(
        "{kind}: {done} commands, {made} new rows, {} numbers, in {:?}",
        world.number(raised).await,
        began.elapsed()
    );
}

/// Seconds until someone may tell others something again, after a batch of which
/// nothing is left.
async fn refused_for(world: &World, who: &Person, commands: Vec<Command>) -> u32 {
    let rows = "SELECT (SELECT count(*) FROM inbox_items) + (SELECT count(*) FROM thread_marks)
        + (SELECT count(*) FROM messages) + (SELECT count(*) FROM comments)";
    let before = world.number(rows).await;
    let sent = batch(commands);
    loop {
        let (status, body) = who.post(&sent).await;
        assert_eq!(status, 429, "{body}");
        let error: ErrorBody = serde_json::from_str(&body).unwrap();
        let wait = error.wait.unwrap();
        // Shorter ones are because of the time that the calls took.
        if wait > 600 {
            assert_eq!(world.number(rows).await, before);
            return wait;
        }
        sleep(Duration::from_secs(wait.into())).await;
    }
}

/// A hundred times everyone is fine. Then whatever makes an item has to wait,
/// in every way, and everything else goes on.
#[sqlx::test(migrator = "MIGRATOR")]
async fn calls_end_and_everything_else_goes_on(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = five_hundred(&world).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Rak").await;
    let comment = rani.comment(task, "Halo").await;
    let theirs = dewi.say(umum, "Halo").await;
    let followed = dewi.say(umum, "@kanal rapat").await;
    let own = rani.say(umum, "Halo").await;
    rani.make_team("gudang", &[dewi.id, budi.id]).await;
    let word = "stok".to_owned();
    dewi.act(Command::AddKeyword { word, place: None }).await;
    let before = world.number(ITEMS).await;
    // One batch goes on to its end, so that it never fails because of itself.
    for count in [60, 60] {
        let calls = (0..count).map(|_| says(message_id(), umum, "@kanal"));
        rani.send(&batch(calls.collect())).await;
    }
    assert_eq!(world.number(ITEMS).await - before, 120 * 499);

    let reply = |body: &str| {
        let mut reply = replies(message_id(), umum, followed);
        body.clone_into(&mut reply.body);
        Command::SendMessage(reply)
    };
    let edit = |body: &str| Command::EditMessage {
        message: own,
        body: body.to_owned(),
    };
    let owner = TaskField::Owner { value: dewi.id };
    for command in [
        says(message_id(), umum, "@kanal"),
        says(message_id(), umum, "@sini"),
        says(message_id(), umum, "@Dewi"),
        says(message_id(), umum, "@gudang"),
        says(message_id(), umum, "Hitung stok"),
        reply("Ya"),
        reply("@kanal"),
        edit("@Budi"),
        edits(comment, "@Budi"),
        Command::AddComment(new_comment(task, "@Dewi", &[])),
        Command::CreateTask(new_task(gudang, "Untuk Dewi", dewi.id)),
        sets(task, owner),
        reacts(theirs, "👍", true),
    ] {
        let name = format!("{command:?}");
        // What came before it in the batch goes as well.
        let plain = says(message_id(), umum, "Halo");
        let wait = refused_for(&world, rani, vec![plain, command]).await;
        assert!(wait < 1_100, "{name}: {wait}");
    }
    // Nobody is told anything here.
    rani.say(umum, "Halo").await;
    rani.act(edit("Halo semua")).await;
    rani.comment(task, "Catatan").await;
    rani.act(sets(task, title("Rak tiga"))).await;
    // Others have their own.
    dewi.say(umum, "@kanal").await;

    // A planned one waits as well, and then goes out.
    let said = "SELECT count(*) FROM messages WHERE body = '@kanal nanti'";
    let planned = rani.plan_words(umum, "@kanal nanti").await;
    world
        .run("UPDATE jobs SET next_at = now(), due_at = now() WHERE kind = 'send'")
        .await;
    // Wakes the worker.
    rani.plan_words(umum, "Lain").await;
    let waits = "SELECT count(*) FROM jobs
        WHERE kind = 'send' AND tries = 1 AND next_at > now() + interval '5 minutes'
            AND due_at <= now()";
    world.until(waits, 1).await;
    assert_eq!(world.number(said).await, 0);
    inupm_server::run_due(&world.pool, moment(ahead(DAY / 24)))
        .await
        .unwrap();
    assert_eq!(world.number(said).await, 1);
    let called = "SELECT count(*) FROM inbox_items WHERE message_id = $1";
    let query = sqlx::query_scalar::<_, i64>(called).bind(i64::from(planned));
    assert_eq!(query.fetch_one(&world.pool).await.unwrap(), 499);
}

/// Switching a reaction on and off is news a few times, and then only there or
/// not. Whoever else reacts is still news.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_reaction_does_not_come_up_without_end(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let task = dewi.plan(rani.project("Gudang").await, "Rak").await;
    let words = dewi.say(umum, "Halo").await;
    let comment = dewi.comment(task, "Halo").await;
    let on = |is_on| vec![reacts(words, "👍", is_on), likes(comment, is_on)];
    let shown = "SELECT count(*) FROM inbox_items WHERE NOT is_cleared AND from_id = $1";
    let cleared = "SELECT count(*) FROM inbox_items WHERE is_cleared AND from_id = $1";
    let count = async |which: &'static str, who: &Person| {
        let query = sqlx::query_scalar::<_, i64>(which).bind(i64::from(who.id));
        query.fetch_one(&world.pool).await.unwrap()
    };
    let clear = "UPDATE inbox_items SET is_cleared = true";
    for nth in 0..10 {
        rani.do_all(on(true)).await;
        // Only the first times it is there again after it was cleared.
        let which = if nth < 3 { shown } else { cleared };
        assert_eq!(count(which, rani).await, 2, "{nth}");
        world.run(clear).await;
        rani.do_all(on(false)).await;
    }
    budi.do_all(on(true)).await;
    assert_eq!(count(shown, budi).await, 2);
    assert_eq!(dewi.news().await.len(), 2);
    world.run(clear).await;
    // The last one is named, as long as it is there.
    rani.do_all(on(true)).await;
    assert_eq!(count(cleared, rani).await, 2);
    rani.do_all(on(false)).await;
    assert_eq!(count(cleared, budi).await, 2);
}

/// Whoever reacts while they have to wait is asked again and again. Those tries
/// are no news, so the one that goes through still is.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_reaction_that_had_to_wait_is_news(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = five_hundred(&world).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let words = dewi.say(umum, "Halo").await;
    let calls = (0..100).map(|_| says(message_id(), umum, "@kanal"));
    rani.send(&batch(calls.collect())).await;
    // Two items each, until there is a debt of a few seconds.
    loop {
        let calls = (0..50).map(|_| says(message_id(), umum, "@Dewi @Budi"));
        let (status, body) = rani.post(&batch(calls.collect())).await;
        if status == 429 {
            let error: ErrorBody = serde_json::from_str(&body).unwrap();
            if error.wait.unwrap() > 3 {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    }
    let reaction = batch(vec![reacts(words, "👍", true)]);
    for _ in 0..4 {
        assert_eq!(rani.post(&reaction).await.0, 429);
    }
    rani.send(&reaction).await;
    let told = "SELECT count(*) FROM inbox_items WHERE class = 'reaction'";
    assert_eq!(world.number(told).await, 1);
}
