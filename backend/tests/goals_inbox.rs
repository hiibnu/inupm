//! Who hears that somebody said how a goal goes, and what becomes of it.
//! Section 97 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{
    approvals::Everyone, device::known, goals::*, inbox::*, mailbox::address, own::*, work::*, *,
};
use inupm_protocol::{
    Access, Command, GoalChange, GoalId, InboxCount, InboxFilter, InboxReason, InboxSource,
    InvitationKey,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

async fn joined(world: &World, key: InvitationKey, name: &str) -> Person {
    let device = known(world, &address(&name.to_lowercase())).await;
    device.person(&device.join(key, name).await.unwrap())
}

/// Who has an item about the last check-in.
async fn told(world: &World) -> Vec<String> {
    let told = "SELECT m.name FROM inbox_items i
        JOIN members m ON m.workspace_id = i.workspace_id AND m.id = i.member_id
        WHERE i.check_in_id = (SELECT max(id) FROM check_ins) ORDER BY m.name";
    let query = sqlx::query_scalar(told).fetch_all(&world.pool);
    query.await.unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everyone_who_has_a_part_in_it_hears(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let lama = rani.make_project("Lama", "LM").await;
    let key = rani.link_token().await;
    let mut more = Vec::new();
    for name in [
        "Direct", "Finished", "Deleted", "Private", "Silent", "Guest", "Archived", "Gone",
        "Nobody", "Unlinked", "Helper",
    ] {
        more.push(joined(&world, key, name).await);
    }
    let [
        direct,
        finished,
        deleted,
        private,
        silent,
        guest,
        archived,
        gone,
        nobody,
        unlinked,
        helper,
    ] = &more[..]
    else {
        unreachable!();
    };
    world.link(umum, kantor).await;
    let planned = async |project, owner: &Person| {
        let new = new_task(project, "Tugas", owner.id);
        let id = new.id;
        rani.act(Command::CreateTask(new)).await;
        id
    };
    let goal = rani.begin_goal(rani.id, &[shared("Hasil")]).await;
    // By itself, in a project that is not linked.
    for person in [direct, guest, archived] {
        let project = if person.id == archived.id {
            lama
        } else {
            gudang
        };
        let task = planned(project, person).await;
        rani.act(links_task(goal, task, true)).await;
    }
    rani.act(archives(lama, true)).await;
    let task = private.plan(gudang, "Milikku").await;
    rani.act(links_task(goal, task, true)).await;
    let own = private.project("Pribadi").await;
    private.act(moves(task, gudang, own)).await;
    let task = planned(gudang, unlinked).await;
    rani.act(links_task(goal, task, true)).await;
    rani.act(links_task(goal, task, false)).await;
    // By its project.
    let done = planned(kantor, finished).await;
    rani.act(helps(done, helper.id, true)).await;
    rani.finish(done).await;
    planned(kantor, guest).await;
    planned(kantor, gone).await;
    let task = planned(kantor, deleted).await;
    rani.act(Command::DeleteTask { task }).await;
    let to = GoalChange {
        projects: vec![kantor],
        ..GoalChange::default()
    };
    rani.act(changes_goal(goal, to)).await;
    // Said something before, and took it back.
    budi.check_in(goal, &[]).await;
    let said = silent.check_in(goal, &[]).await;
    silent.act(unsays(said)).await;
    rani.act(gives(guest.id, Access::Guest)).await;
    rani.act(Command::DeactivateMember { member: gone.id })
        .await;

    let mut all = Everyone::new(&world).await;
    let before = all.copy(rani).items_of_goal(goal).len();
    let said = dewi.check_in(goal, &[]).await;
    // Nobody who has none of it, and not whoever says it.
    let expected = ["Archived", "Budi", "Direct", "Finished", "Rani"];
    assert_eq!(told(&world).await, expected);
    all.now().await;
    let items = all.copy(rani).items_of_goal(goal);
    assert_eq!(items.len(), before + 1);
    let item = items.iter().max_by_key(|it| it.id).unwrap();
    assert_eq!((item.reason, item.from), (InboxReason::CheckIn, dewi.id));
    let source = InboxSource::CheckIn {
        goal,
        check_in: said,
    };
    assert_eq!(item.source, source);
    assert!(!item.is_read && !item.is_cleared && item.later.is_none());
    assert_eq!(item.at, all.copy(rani).check_in(said).unwrap().at);
    for person in [nobody, guest, private] {
        let (copy, _) = person.inbox().await;
        assert_eq!(copy.items_of_goal(goal), Vec::<&_>::new());
    }

    // Who has a part is decided when it is said: later changes add nobody, and
    // take nothing away.
    let was = world.number("SELECT count(*) FROM inbox_items").await;
    rani.act(owned_by(goal, nobody.id)).await;
    rani.act(links_task(goal, done, true)).await;
    assert_eq!(world.number("SELECT count(*) FROM inbox_items").await, was);
    budi.check_in(goal, &[]).await;
    // Rani owns it no longer, and never said anything.
    let expected = ["Archived", "Dewi", "Direct", "Finished", "Nobody"];
    assert_eq!(told(&world).await, expected);
    all.now().await;
}

fn count(rows: u32, unread: u32) -> InboxCount {
    InboxCount { rows, unread }
}

/// A goal of Rani, and what Dewi and Budi said about it, one after the other.
async fn with_two(world: &World) -> (GoalId, [inupm_protocol::CheckInId; 2]) {
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let goal = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
    let first = dewi.check_in(goal, &[]).await;
    (goal, [first, budi.check_in(goal, &[]).await])
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn all_about_a_goal_is_one_row(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let (goal, [first, second]) = with_two(&world).await;
    let other = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
    dewi.check_in(other, &[]).await;
    let mut all = Everyone::new(&world).await;
    all.now().await;
    let counts = all.copy(rani).counts();
    assert_eq!((counts.all, counts.tasks), (count(2, 2), count(0, 0)));
    assert_eq!((counts.mentions, counts.later), (count(0, 0), count(0, 0)));
    let rows = all.copy(rani).rows(InboxFilter::All);
    assert_eq!(rows[1].about, about_goal(goal));
    assert_eq!(rows[1].items.len(), 2);
    assert_eq!(all.copy(rani).rows(InboxFilter::Tasks), []);
    assert_eq!(all.copy(dewi).counts().all, count(1, 1));
    assert_eq!(all.copy(budi).counts().all, count(0, 0));

    // One is read, and one is cleared. Nothing that happens later raises them.
    let item = |all: &Everyone, check_in| {
        let items = all.copy(rani).items_of_goal(goal);
        let about = InboxSource::CheckIn { goal, check_in };
        items
            .iter()
            .find(|it| it.source == about)
            .map(|it| (*it).clone())
    };
    let up_to = all.copy(rani).cursor;
    let [one, two] = [first, second].map(|it| item(&all, it).unwrap());
    rani.act(marks(&[one.id], true, up_to)).await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().all, count(2, 2));
    rani.act(clears(&[two.id], true, up_to)).await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().all, count(2, 1));
    let was = [item(&all, first), item(&all, second)];
    assert!(was[0].as_ref().unwrap().is_read && was[1].as_ref().unwrap().is_cleared);

    for (gone, back, left, rows) in [
        (unsays(first), says_again(first), [None, was[1].clone()], 1),
        (deletes_goal(goal), restores_goal(goal), [None, None], 1),
    ] {
        dewi.act(gone).await;
        all.now().await;
        assert_eq!([item(&all, first), item(&all, second)], left);
        assert_eq!(all.copy(rani).counts().all.rows, rows);
        dewi.act(back).await;
        all.now().await;
        assert_eq!([item(&all, first), item(&all, second)], was);
        assert_eq!(all.copy(rani).counts().all, count(2, 1));
    }
    // One that was taken back stays gone when its goal comes back.
    dewi.do_all(vec![unsays(first), deletes_goal(goal), restores_goal(goal)])
        .await;
    all.now().await;
    assert_eq!(
        [item(&all, first), item(&all, second)],
        [None, was[1].clone()]
    );
    dewi.act(says_again(first)).await;
    dewi.act(names_goal(goal, "Lain")).await;
    all.now().await;
    assert_eq!([item(&all, first), item(&all, second)], was);

    // A new one is a new item, and the row is unread again. It brings what is
    // beside it to an application that never loaded a page.
    let mut bare = rani.copy().await;
    let mut live = rani.follow(&bare).await;
    let third = dewi.check_in(goal, &[]).await;
    bare.follow_to(&mut live, rani.snapshot().await.seq).await;
    assert_eq!(bare.items_of_goal(goal).len(), 3);
    all.now().await;
    assert_eq!(all.copy(rani).counts().all, count(2, 2));
    assert_eq!([item(&all, first), item(&all, second)], was);
    assert!(!item(&all, third).unwrap().is_read);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_row_is_read_by_its_goal(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let (goal, _) = with_two(&world).await;
    let mut all = Everyone::new(&world).await;
    let early = all.copy(rani).cursor;
    dewi.check_in(goal, &[]).await;
    all.now().await;
    let unread = |all: &Everyone| {
        let items = all.copy(rani).items_of_goal(goal);
        items.iter().filter(|it| !it.is_read).count()
    };
    assert_eq!(unread(&all), 3);
    // Whatever came after what was on the screen stays unread.
    rani.act(reads(about_goal(goal), early)).await;
    all.now().await;
    assert_eq!(unread(&all), 1);
    assert_eq!(all.copy(rani).counts().all, count(1, 1));
    // That of another person, of another goal, or of none does nothing.
    let up_to = all.copy(rani).cursor;
    budi.act(reads(about_goal(goal), up_to)).await;
    rani.act(reads(about_goal(goal_id()), up_to)).await;
    all.now().await;
    assert_eq!(unread(&all), 1);
    rani.act(reads(about_goal(goal), up_to)).await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().all, count(1, 0));
    assert_eq!(all.copy(dewi).counts().all, count(1, 1));

    // Put off it is in the other list, and comes back unread.
    let items: Vec<_> = all
        .copy(rani)
        .items_of_goal(goal)
        .iter()
        .map(|it| it.id)
        .collect();
    let later = ahead(DAY);
    let up_to = all.copy(rani).cursor;
    rani.act(puts_off(&items, Some(later), up_to)).await;
    all.now().await;
    let counts = all.copy(rani).counts();
    assert_eq!((counts.all, counts.later), (count(0, 0), count(1, 1)));
    due_at(&world.pool, later).await;
    // The other worker tells nobody, so this does.
    rani.act(names_goal(goal, "Lain")).await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().all, count(1, 1));

    let up_to = all.copy(rani).cursor;
    rani.act(clears(&items, true, up_to)).await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().all, count(0, 0));
    assert_eq!(all.copy(rani).rows(InboxFilter::All), []);
    rani.act(clears(&items, false, up_to)).await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().all, count(1, 1));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_guest_cannot_touch_what_they_had(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let goal = rani.begin_goal(budi.id, &[counted("Hasil")]).await;
    for _ in 0..2 {
        dewi.check_in(goal, &[]).await;
    }
    let (had, _) = budi.inbox().await;
    let items: Vec<_> = had
        .items_of_goal(goal)
        .iter()
        .map(|it| (*it).clone())
        .collect();
    let ids: Vec<_> = items.iter().map(|it| it.id).collect();
    let up_to = had.cursor;
    let later = ahead(DAY);
    budi.act(puts_off(&ids[..1], Some(later), up_to)).await;
    rani.act(gives(budi.id, Access::Guest)).await;
    let stored = "SELECT count(*) FROM inbox_items WHERE NOT is_read AND NOT is_cleared";
    for command in [
        reads(about_goal(goal), up_to),
        marks(&ids, true, up_to),
        clears(&ids, true, up_to),
        puts_off(&ids, Some(later), up_to),
    ] {
        budi.act(command).await;
        assert_eq!(world.number(stored).await, 2);
    }
    // One comes back while they see nothing of it, and nobody is told.
    let (mut copy, mut live) = budi.inbox().await;
    assert_eq!(copy.counts().later, count(0, 0));
    due_at(&world.pool, later).await;
    let seq = rani.say_seq(rani.channel("umum").await).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;
    assert_eq!(copy.counts().all, count(0, 0));
    assert!(!live.heard.contains("check_in"), "{}", live.heard);
    rani.act(gives(budi.id, Access::Member)).await;
    let (copy, _) = budi.inbox().await;
    assert_eq!(copy.counts().all, count(1, 1));
    let mut found = copy.items_of_goal(goal);
    found.sort_by_key(|it| it.id);
    assert_eq!(*found[1], items[1]);
    assert_eq!((found[0].shown_at, found[0].later), (later, None));
}
