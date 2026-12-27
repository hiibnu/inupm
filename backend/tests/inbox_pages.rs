//! The lists of an inbox page by page, and items that go for good. Section 51 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{inbox::*, own::*, *};
use inupm_protocol::{Command, InboxFilter, InboxSource, Load, NewMessage, limits};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_inbox_comes_in_pages(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let root = dewi.say(umum, "Tanya").await;
    let mut roots = Vec::new();
    // Rows of one and of three items, that change places with each other.
    for nth in 0..40 {
        let said = rani.say(umum, &format!("@Dewi {nth}")).await;
        roots.push(said);
        if nth % 4 == 0 {
            rani.reply(umum, root).await;
        }
        if nth % 5 == 0 {
            let new = new_task(gudang, "Rak", dewi.id);
            let task = new.id;
            rani.act(Command::CreateTask(new)).await;
            rani.comment(task, "Sudah?").await;
        }
    }
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    assert_eq!(copy.counts().all.rows, 49);
    copy.load_list(&mut live, InboxFilter::All).await;
    let shown = copy.rows(InboxFilter::All);
    assert_eq!(shown.len(), limits::INBOX_ROWS);
    assert!(shown.iter().any(|it| it.items.len() == 10));
    copy.must_match(dewi).await;

    // A row from below the page comes up, together with what it had before.
    let oldest = roots[0];
    assert!(!shown.iter().any(|it| it.about == about_thread(oldest)));
    let new = NewMessage {
        thread: Some(oldest),
        ..NewMessage::text(message_id(), umum, "@Dewi lagi")
    };
    let seq = rani.act(Command::SendMessage(new)).await;
    copy.follow_to(&mut live, seq).await;
    let row = copy.rows(InboxFilter::All).remove(0);
    assert_eq!((row.about, row.items.len()), (about_thread(oldest), 2));
    copy.must_match(dewi).await;

    // The next page fits to it.
    copy.load_list(&mut live, InboxFilter::All).await;
    assert_eq!(copy.rows(InboxFilter::All).len(), 49);
    copy.must_match(dewi).await;
    for filter in LISTS {
        copy.load_list(&mut live, filter).await;
    }
    copy.must_match(dewi).await;
    assert!(matches!(
        shown[0].items[0].source,
        InboxSource::Message { .. }
    ));
    // A word that this server does not know is an empty page.
    let load = Load::Inbox {
        filter: InboxFilter::Unknown,
        before: None,
    };
    let page = copy.load(&mut live, load).await;
    assert_eq!(page.records, []);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn old_items_and_too_many_go_for_good(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    let mut said = Vec::new();
    for nth in 0..6 {
        said.push(rani.say(umum, &format!("@Dewi {nth}")).await);
    }
    let (mut copy, live) = dewi.inbox().await;
    drop(live);
    let ids: Vec<_> = said
        .iter()
        .map(|id| {
            let mut items = copy.items();
            let item = items.find(|it| subject(it.source) == about_thread(*id));
            item.unwrap().id
        })
        .collect();
    let up_to = copy.cursor;
    dewi.act(puts_off(&ids[..1], Some(ahead(DAY)), up_to)).await;
    world.stop().await;
    let age = "UPDATE inbox_items SET shown_at = now() - $3 * interval '1 day'
        WHERE workspace_id = $1 AND id = $2";
    for (id, days) in [(ids[0], 200), (ids[1], 91), (ids[2], 89)] {
        let query = sqlx::query(age).bind(i64::from(rani.workspace));
        let query = query.bind(i64::from(id)).bind(days);
        query.execute(&world.pool).await.unwrap();
    }
    world.server_again().await;
    let dewi = world.dewi.clone();
    let count = "SELECT count(*) FROM inbox_items";
    world.until(count, 5).await;
    let mut live = dewi.follow(&copy).await;
    copy.follow_to(&mut live, dewi.snapshot().await.seq).await;
    assert_eq!(copy.item(ids[1]), None);
    let seq = dewi.snapshot().await.seq;
    assert_eq!(dewi.act(marks(&ids[1..2], true, seq)).await, seq);
    // What was put off waits, however old it is.
    assert!(copy.item(ids[0]).unwrap().later.is_some());
    assert_eq!(copy.counts().all.rows, 4);
    drop(live);

    // Above the limit those go that were shown the longest ago.
    world.stop().await;
    let many = "
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
        SELECT c.workspace_id, 700000 + n, c.id, 100 + n, m.id, now(), 'Banyak'
        FROM conversations c JOIN members m ON m.workspace_id = c.workspace_id AND m.name = 'Rani',
            generate_series(1, 1600) AS n WHERE c.name = 'umum'";
    world.run(many).await;
    let last = "
        UPDATE conversations c SET last_position = 1700 WHERE EXISTS (
            SELECT 1 FROM messages m
            WHERE m.workspace_id = c.workspace_id AND m.conversation_id = c.id)";
    world.run(last).await;
    let items = "
        INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, from_id, at, raised,
            shown_at)
        SELECT m.workspace_id, d.id, 'mention', m.id, m.author_id, now(), 1,
            now() - (1700 - m.position) * interval '1 minute'
        FROM messages m JOIN members d ON d.workspace_id = m.workspace_id AND d.name = 'Dewi'
        WHERE m.body = 'Banyak'";
    world.run(items).await;
    world.server_again().await;
    let kept = i64::try_from(limits::INBOX_KEPT).unwrap();
    world.until(count, kept).await;
    let first = "SELECT count(*) FROM inbox_items WHERE later_until IS NOT NULL";
    assert_eq!(world.number(first).await, 1);
    let old = "SELECT count(*) FROM inbox_items WHERE later_until IS NULL
        AND shown_at < now() - interval '30 days'";
    assert_eq!(world.number(old).await, 0);
    // The newest are all there.
    let newest = "SELECT count(*) FROM inbox_items i JOIN messages m ON m.id = i.message_id
        WHERE m.body = 'Banyak' AND m.position > 704";
    assert_eq!(world.number(newest).await, 996);
    let events = "SELECT count(*) FROM events WHERE kind = 'inbox_item' AND after_kind IS NULL";
    assert_eq!(world.number(events).await, 1 + 1605 - kept);
    let (copy, _live) = world.dewi.inbox().await;
    copy.must_match(&world.dewi).await;
}
