//! Answers to requests for approval: where one stands, what it puts into an inbox,
//! when it goes, and that everyone ends with the same. Sections 85 to 87 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{approvals::*, inbox::*, own::*, work::*, *};
use inupm_protocol::{
    Approval, ApprovalAnswer, ApprovalId, Approver, Command, InboxCounts, InboxFilter, InboxSource,
    MemberId, Outcome, Record, Timestamp, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

#[sqlx::test(migrator = "MIGRATOR")]
async fn answers_come_one_after_the_other(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let mut all = Everyone::new(&world).await;
    let new = in_turn(&[budi.id, rani.id]);
    let sent = batch(vec![asks(&new)]);
    let answer = dewi.send(&sent).await;
    // The answer was lost.
    assert_eq!(dewi.send(&sent).await, answer);
    let id = new.id;
    all.now().await;
    let expected = Approval {
        id,
        by: dewi.id,
        rule: None,
        at: all.copy(rani).approval(id).unwrap().at,
        what: new.what,
        title: new.title.clone(),
        note: String::new(),
        files: Vec::new(),
        approvers: [budi.id, rani.id]
            .map(|member| Approver {
                member,
                answer: None,
            })
            .to_vec(),
        is_in_order: true,
        task: None,
        card: None,
        is_withdrawn: false,
    };
    for person in [rani, dewi, budi] {
        assert_eq!(all.copy(person).approval(id), Some(&expected));
    }

    // Only Budi has something to do.
    assert!(all.item(rani, id).is_none());
    assert!(!all.item(budi, id).unwrap().is_read);
    rani.cannot(yes(id)).await;
    rani.cannot(no(id, "Mahal")).await;
    // Without an answer there is nothing to take back, and nobody hears of it.
    let last = world.number(LAST).await;
    rani.act(takes_back(id)).await;
    dewi.act(withdraws(id, false)).await;
    assert_eq!(world.number(LAST).await, last);

    let sent = batch(vec![yes(id)]);
    let answer = budi.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(budi.send(&sent).await, answer);
    for again in [yes(id), no(id, "Mahal")] {
        budi.cannot(again).await;
    }
    dewi.cannot(deletes(id)).await;
    all.now().await;
    let turn = all.item(rani, id).unwrap().clone();
    assert_eq!((turn.from, turn.is_read), (dewi.id, false));
    let answered = all.item(dewi, id).unwrap().clone();
    assert_eq!((answered.from, answered.is_read), (budi.id, false));

    // Seen by both, then taken back: gone, and new again with the next yes.
    let up_to = all.copy(rani).cursor;
    rani.act(reads(about(id), up_to)).await;
    dewi.act(reads(about(id), up_to)).await;
    all.now().await;
    assert!(all.item(rani, id).unwrap().is_read);
    assert_eq!(all.copy(rani).counts().all.unread, 0);
    let hour = ahead(60 * 60 * SECOND);
    rani.act(puts_off(&[turn.id], Some(hour), up_to)).await;
    budi.act(takes_back(id)).await;
    all.now().await;
    assert!(all.item(rani, id).is_none() && all.item(dewi, id).is_none());
    assert_eq!(all.copy(rani).counts(), InboxCounts::default());
    // It does not come back because its time came.
    due_at(&world.pool, hour).await;
    dewi.say_seq(dewi.channel("umum").await).await;
    all.now().await;
    assert!(all.item(rani, id).is_none());
    rani.cannot(yes(id)).await;
    budi.act(yes(id)).await;
    all.now().await;
    let item = all.item(rani, id).unwrap();
    assert!(!item.is_read && item.later.is_none() && item.raised > turn.raised);
    assert!(!all.item(dewi, id).unwrap().is_read);

    // Not once somebody after them answered, until that is taken back.
    rani.act(yes(id)).await;
    all.now().await;
    assert_eq!(all.item(dewi, id).unwrap().from, rani.id);
    budi.cannot(takes_back(id)).await;
    dewi.cannot(withdraws(id, true)).await;
    rani.act(takes_back(id)).await;
    all.now().await;
    assert_eq!(all.item(dewi, id).unwrap().from, budi.id);
    budi.act(takes_back(id)).await;

    // The first no ends it, and it is nobody's turn any more.
    budi.act(no(id, " Mahal ")).await;
    all.now().await;
    assert!(all.item(rani, id).is_none());
    let held = all.copy(rani).approval(id).unwrap();
    assert_eq!(held.approvers[0].answer.as_ref().unwrap().reason, "Mahal");
    for command in [yes(id), no(id, "Juga")] {
        rani.cannot(command).await;
    }
    dewi.cannot(withdraws(id, true)).await;
    budi.act(takes_back(id)).await;
    all.now().await;

    // Both in one batch, there and back.
    let commands = vec![yes(id), takes_back(id), yes(id)];
    let answer = budi.send(&batch(commands)).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    all.now().await;
    assert!(all.item(rani, id).is_some());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn answers_come_all_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let mut all = Everyone::new(&world).await;
    let id = dewi.asks(new_approval(&[budi.id, rani.id])).await;
    all.now().await;
    assert!(all.item(rani, id).is_some() && all.item(budi, id).is_some());
    let counts = all.copy(rani).counts();
    assert_eq!((counts.all.rows, counts.all.unread), (1, 1));
    assert_eq!((counts.tasks.rows, counts.mentions.rows), (0, 0));

    // Whoever is second may be first, and the first may still go back.
    rani.act(yes(id)).await;
    budi.act(yes(id)).await;
    all.now().await;
    rani.cannot(yes(id)).await;
    dewi.cannot(withdraws(id, true)).await;
    let first = all.item(rani, id).unwrap().clone();
    rani.act(takes_back(id)).await;
    all.now().await;
    assert_eq!(all.item(dewi, id).unwrap().from, budi.id);
    // The item of an approver is the same as before: they were always asked.
    assert_eq!(all.item(rani, id), Some(&first));
    rani.act(no(id, "Mahal")).await;
    budi.act(takes_back(id)).await;
    all.now().await;
    // It is declined, so nothing waits for Budi.
    budi.cannot(yes(id)).await;
    rani.act(takes_back(id)).await;
    budi.act(yes(id)).await;

    // Withdrawn, nothing moves but what whoever asked does.
    dewi.act(withdraws(id, true)).await;
    all.now().await;
    assert!(all.copy(budi).approval(id).unwrap().is_withdrawn);
    for command in [yes(id), no(id, "Mahal")] {
        rani.cannot(command.clone()).await;
        budi.cannot(command).await;
    }
    budi.cannot(takes_back(id)).await;
    let last = world.number(LAST).await;
    dewi.act(withdraws(id, true)).await;
    assert_eq!(world.number(LAST).await, last);
    dewi.cannot(deletes(id)).await;
    dewi.act(withdraws(id, false)).await;
    rani.act(yes(id)).await;
    all.now().await;
    assert_eq!(world.number(STANDS_WRONG).await, 0);
    let copy = all.copy(dewi);
    assert_eq!(answers(copy.approval(id).unwrap()), [Some(true); 2]);

    // Undone before anyone answered, with its card, withdrawn or not.
    let umum = dewi.channel("umum").await;
    for is_withdrawn in [false, true] {
        let (card, new) = with_card(&[budi.id, rani.id], umum);
        let id = dewi.asks(new).await;
        dewi.act(withdraws(id, is_withdrawn)).await;
        all.now().await;
        assert!(all.item(budi, id).is_some());
        let undo = vec![deletes(id), Command::DeleteMessage { message: card }];
        let answer = dewi.send(&batch(undo)).await;
        assert_eq!(answer.outcome, Outcome::Accepted);
        all.now().await;
        for person in [rani, dewi, budi] {
            let copy = all.copy(person);
            assert!(copy.approval(id).is_none() && copy.message(card).is_none());
            assert!(copy.item_about(id).is_none());
        }
        dewi.cannot(deletes(id)).await;
        dewi.cannot(withdraws(id, false)).await;
        budi.cannot(yes(id)).await;
    }
    // After an answer that was taken back there is none.
    let (card, new) = with_card(&[budi.id], umum);
    let id = dewi.asks(new).await;
    budi.act(yes(id)).await;
    dewi.cannot(deletes(id)).await;
    budi.act(takes_back(id)).await;
    dewi.act(deletes(id)).await;
    all.now().await;
    assert!(all.copy(rani).message(card).unwrap().asks_approval);
    assert_eq!(
        world
            .number("SELECT count(*) FROM inbox_items i LEFT JOIN approvals a ON a.id = i.approval_id WHERE a.id IS NULL")
            .await,
        0
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_inbox_shows_them_beside_everything_else(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = dewi.channel("umum").await;
    let mut all = Everyone::new(&world).await;
    let one = dewi.asks(new_approval(&[rani.id])).await;
    let said = dewi.say(umum, "Halo @Rani").await;
    let two = budi.asks(new_approval(&[rani.id])).await;
    all.now().await;
    let copy = all.copy(rani);
    let subjects: Vec<_> = copy.rows(InboxFilter::All);
    let subjects: Vec<_> = subjects.iter().map(|it| it.about).collect();
    assert_eq!(subjects, [about(two), about_thread(said), about(one)]);
    assert_eq!(copy.rows(InboxFilter::Tasks), []);
    let item = copy.item_about(one).unwrap().clone();
    assert_eq!(item.source, InboxSource::Approval { approval: one });

    // Reading one is about that one, and not about what came after.
    let seen = copy.cursor;
    rani.act(reads(about(one), seen)).await;
    all.now().await;
    assert!(all.item(rani, one).unwrap().is_read);
    assert!(!all.item(rani, two).unwrap().is_read);
    assert_eq!(all.copy(rani).counts().all.unread, 2);
    rani.act(yes(two)).await;
    all.now().await;
    let before = all.copy(budi).cursor;
    rani.act(takes_back(two)).await;
    rani.act(no(two, "Mahal")).await;
    budi.act(reads(about(two), before)).await;
    all.now().await;
    assert!(!all.item(budi, two).unwrap().is_read, "it was not seen");

    // Marked, put off until later, and cleared like everything else.
    let up_to = all.copy(rani).cursor;
    let until = ahead(DAY);
    rani.act(marks(&[item.id], false, up_to)).await;
    rani.act(puts_off(&[item.id], Some(until), up_to)).await;
    all.now().await;
    let rows = all.copy(rani).rows(InboxFilter::Later);
    assert_eq!((rows.len(), rows[0].about), (1, about(one)));
    due_at(&world.pool, until).await;
    dewi.say_seq(umum).await;
    all.now().await;
    assert_eq!(all.item(rani, one).unwrap().later, None);
    let up_to = all.copy(rani).cursor;
    rani.act(clears(&[item.id], true, up_to)).await;
    all.follow().await;
    all.copy(rani).must_match(rani).await;
    assert_eq!(all.copy(rani).counts().all.rows, 2);
    // Of someone else, nobody marks anything.
    let theirs = all.item(budi, two).unwrap().id;
    let up_to = all.copy(budi).cursor;
    dewi.try_to(marks(&[theirs], true, up_to)).await;
    all.follow().await;
    all.copy(budi).must_match(budi).await;
    assert!(!all.item(budi, two).unwrap().is_read);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_and_old_ones_go(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = dewi.channel("umum").await;
    let id = dewi.asks(new_approval(&[rani.id, budi.id])).await;
    let fill = "WITH more AS (
            INSERT INTO approvals (workspace_id, id, asked_by, asked_at, kind, title, note,
                is_in_order)
            SELECT workspace_id, n, asked_by, now(), 'other', 'Isi', '', false
            FROM approvals, generate_series(1, 998) n
            RETURNING workspace_id, id
        ) INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
        SELECT more.workspace_id, more.id, member_id, place FROM more, approval_people";
    world.run(fill).await;
    let last = dewi.asks(new_approval(&[rani.id])).await;
    let was = [world.number(STORED).await, world.number(LAST).await];
    assert_eq!(limits::APPROVALS, 1_000);
    dewi.refused(asks(&with_card(&[rani.id], umum).1), FULL)
        .await;
    nothing_changed(&world, was).await;
    // Of one person, not of whoever answers them.
    rani.asks(new_approval(&[dewi.id])).await;
    let is_it = |it: &&Record| matches!(it, Record::Approval(_));
    let held = rani.copy().await;
    assert_eq!(held.records.values().filter(is_it).count(), 1_001);
    // Withdrawing makes no room as long as it is loaded, but deleting does.
    dewi.act(withdraws(last, true)).await;
    dewi.refused(asks(&new_approval(&[rani.id])), FULL).await;
    dewi.act(deletes(last)).await;
    let kept = dewi.asks(new_approval(&[rani.id])).await;

    // Old ones stay as long as they wait. One day less is not old.
    world
        .run("UPDATE approvals SET asked_at = now() - interval '366 days'")
        .await;
    sqlx::query("UPDATE approvals SET asked_at = now() - interval '364 days' WHERE id = $1")
        .bind(i64::from(kept))
        .execute(&world.pool)
        .await
        .unwrap();
    dewi.refused(asks(&new_approval(&[rani.id])), FULL).await;
    let clear = "DELETE FROM approvals WHERE title = 'Isi'";
    world.run(clear).await;
    let mut all = Everyone::new(&world).await;
    for person in [rani, dewi, budi] {
        assert!(all.copy(person).approval(id).is_some());
    }
    rani.act(yes(kept)).await;
    rani.act(yes(id)).await;
    all.now().await;
    assert!(all.copy(dewi).approval(id).is_some(), "it waits for Budi");
    budi.act(yes(id)).await;
    all.now().await;
    for person in [rani, dewi, budi] {
        assert!(all.copy(person).approval(id).is_none());
    }
    assert!(all.copy(dewi).approval(kept).is_some());
    // It is only not loaded. Whoever goes back has it again, like everyone.
    budi.act(takes_back(id)).await;
    all.now().await;
    for person in [rani, dewi, budi] {
        assert!(all.copy(person).approval(id).is_some());
    }
}

/// Section 86, once for each order in which two commands can arrive.
#[sqlx::test(migrator = "MIGRATOR")]
async fn two_people_at_the_same_moment(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let mut all = Everyone::new(&world).await;
    let people = [budi.id, rani.id];
    for is_first in [true, false] {
        // How many of the two are accepted, and what is left of it.
        let once = async |one: (&Person, Command), other: (&Person, Command)| {
            let pair = if is_first { (one, other) } else { (other, one) };
            let answers = at_once(&world, pair.0, pair.1).await;
            accepted(&answers)
        };
        let id = dewi.asks(new_approval(&people)).await;
        assert_eq!(once((budi, yes(id)), (rani, yes(id))).await, 2);
        all.now().await;
        assert!(!is_waiting(all.copy(dewi).approval(id).unwrap()));
        // Both take it back.
        assert_eq!(
            once((budi, takes_back(id)), (rani, takes_back(id))).await,
            2
        );
        all.now().await;
        assert!(all.item(dewi, id).is_none());
        // A no ends it for whoever comes later.
        assert_eq!(once((budi, no(id, "Mahal")), (rani, yes(id))).await, {
            if is_first { 1 } else { 2 }
        });
        all.now().await;

        let id = dewi.asks(in_turn(&people)).await;
        let both = once((budi, yes(id)), (rani, yes(id))).await;
        assert_eq!(both, if is_first { 2 } else { 1 });
        all.now().await;
        rani.act(takes_back(id)).await;
        // Budi goes back while Rani answers: only one of it happens.
        assert_eq!(once((budi, takes_back(id)), (rani, yes(id))).await, 1);
        all.now().await;

        let id = dewi.asks(new_approval(&people)).await;
        assert_eq!(once((dewi, deletes(id)), (rani, yes(id))).await, 1);
        all.now().await;
        assert_eq!(all.copy(budi).approval(id).is_none(), is_first);

        let id = dewi.asks(new_approval(&[rani.id])).await;
        assert_eq!(once((dewi, withdraws(id, true)), (rani, yes(id))).await, 1);
        all.now().await;
        let held = all.copy(rani).approval(id).unwrap();
        assert_eq!(held.is_withdrawn, is_first);

        // The same answer from two devices.
        let id = dewi.asks(new_approval(&people)).await;
        assert_eq!(once((rani, yes(id)), (rani, no(id, "Mahal"))).await, 1);
        all.now().await;
    }
    assert_eq!(world.number(STANDS_WRONG).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_it_names_goes_for_good(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi, budi) = (world.rani.clone(), world.dewi.clone(), world.budi.clone());
    let umum = dewi.channel("umum").await;
    let gudang = dewi.project("Gudang").await;
    let task = dewi.plan(gudang, "Rak").await;
    let (card, mut new) = with_card(&[budi.id], umum);
    new.task = Some(task);
    let id = dewi.asks(new).await;
    // This one was replied to.
    let (kept, new) = with_card(&[budi.id], umum);
    let other = dewi.asks(new).await;
    budi.reply(umum, kept).await;
    dewi.do_all(vec![
        Command::DeleteTask { task },
        Command::DeleteMessage { message: card },
        Command::DeleteMessage { message: kept },
    ])
    .await;
    world
        .run("UPDATE messages SET deleted_at = deleted_at - interval '31 days'")
        .await;
    world
        .run("UPDATE tasks SET deleted_at = deleted_at - interval '31 days'")
        .await;
    let mut all = Everyone::new(&world).await;
    let held = all.copy(&budi).approval(id).unwrap();
    assert_eq!((held.task, held.card), (Some(task), Some(card)));
    for nth in 0..3 {
        all.cut(nth);
    }
    world.restart().await;
    for (nth, person) in [&world.rani, &world.dewi, &world.budi]
        .into_iter()
        .enumerate()
    {
        all.all[nth].0 = person.clone();
        all.all[nth].2 = Some(person.follow(&all.all[nth].1).await);
    }
    let old = "SELECT (SELECT count(*) FROM tasks WHERE deleted_at IS NOT NULL)
        + (SELECT count(*) FROM messages WHERE deleted_at IS NOT NULL AND emptied_at IS NULL)";
    world.until(old, 0).await;
    // Live, without anything else happening.
    all.now().await;
    for person in [&dewi, &budi] {
        let copy = all.copy(person);
        let held = copy.approval(id).unwrap();
        assert_eq!((held.task, held.card), (None, None));
        assert_eq!(copy.approval(other).unwrap().card, Some(kept));
    }
    all.cut(0);
    assert!(!all.heard[0].contains(&id.get().to_string()));
    assert!(all.copy(&rani).approval(id).is_none());
    // It goes on without them.
    let budi = &world.budi;
    budi.act(yes(id)).await;
    all.now().await;
}

/// What section 86 says that a command does. `false` if it is refused. The time
/// of an answer is only its place among the others.
fn applies(it: &mut Approval, me: MemberId, command: &Command, now: i64) -> bool {
    let place = it.approvers.iter().position(|it| it.member == me);
    let is_mine = it.by == me;
    let is_waiting = is_waiting(it);
    match (command, place) {
        (Command::AnswerApproval { is_yes, reason, .. }, Some(place)) => {
            let is_turn = !it.is_in_order || !answers(it)[..place].contains(&None);
            if !is_waiting || !is_turn || it.approvers[place].answer.is_some() {
                return false;
            }
            it.approvers[place].answer = Some(ApprovalAnswer {
                is_yes: *is_yes,
                reason: reason.clone(),
                at: Timestamp::from_unix_millis(now),
            });
        }
        (Command::TakeBackAnswer { .. }, Some(place)) => {
            let has_later = answers(it)[place + 1..].iter().any(Option::is_some);
            if it.approvers[place].answer.is_some()
                && (it.is_withdrawn || it.is_in_order && has_later)
            {
                return false;
            }
            it.approvers[place].answer = None;
        }
        (Command::WithdrawApproval { is_withdrawn, .. }, _) if is_mine => {
            if *is_withdrawn && !it.is_withdrawn && !is_waiting {
                return false;
            }
            it.is_withdrawn = *is_withdrawn;
        }
        (Command::DeleteApproval { .. }, _) if is_mine => {
            return answers(it).iter().all(Option::is_none);
        }
        _ => return false,
    }
    true
}

/// Without the times, which only the server knows.
fn timeless(it: &Approval) -> Approval {
    let mut it = it.clone();
    let none = Timestamp::from_unix_millis(0);
    it.at = none;
    for answer in it.approvers.iter_mut().filter_map(|it| it.answer.as_mut()) {
        answer.at = none;
    }
    it
}

fn anything(dice: &mut Dice, id: ApprovalId) -> Command {
    match dice.roll(12) {
        0..=4 => yes(id),
        5 | 6 => no(id, "Mahal"),
        7..=9 => takes_back(id),
        10 => withdraws(id, dice.roll(2) == 0),
        _ => deletes(id),
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whatever_people_do_everyone_ends_the_same(pool: PgPool) {
    let seed = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    let seed = std::env::var("SEED").map_or(seed, |it| it.parse().unwrap());
    println!("seed {seed}");
    let mut dice = Dice(seed);
    let world = World::new(pool).await;
    let people = [&world.rani, &world.dewi, &world.budi];
    let umum = world.rani.channel("umum").await;
    let mut all = Everyone::new(&world).await;
    let mut known = Vec::<Approval>::new();
    let mut titles = Vec::new();
    let (mut done, mut refused) = (0, 0);
    for step in 0_i64..180 {
        let person = people[dice.roll(3)];
        if known.len() < 3 || dice.roll(8) == 0 {
            let mut others: Vec<_> = people.iter().map(|it| it.id).collect();
            others.retain(|it| *it != person.id);
            others.rotate_left(dice.roll(2));
            others.truncate(1 + dice.roll(4).min(1));
            let (_, mut new) = with_card(&others, umum);
            new.card = new.card.filter(|_| dice.roll(3) == 0);
            new.is_in_order = dice.roll(2) == 0;
            new.title = format!("{TITLE}-{step}-");
            person.act(asks(&new)).await;
            titles.push((new.title.clone(), [&[person.id][..], &others].concat()));
            known.push(Approval {
                id: new.id,
                by: person.id,
                rule: None,
                at: Timestamp::from_unix_millis(0),
                what: new.what,
                title: new.title,
                note: new.note,
                files: Vec::new(),
                approvers: others
                    .into_iter()
                    .map(|member| Approver {
                        member,
                        answer: None,
                    })
                    .collect(),
                is_in_order: new.is_in_order,
                task: None,
                card: new.card.map(|it| it.id),
                is_withdrawn: false,
            });
        } else {
            let nth = dice.roll(known.len());
            let mut approval = known[nth].clone();
            let mut commands = vec![anything(&mut dice, approval.id)];
            if dice.roll(4) == 0 && !matches!(commands[0], Command::DeleteApproval { .. }) {
                commands.push(anything(&mut dice, approval.id));
            }
            let mut may = commands.iter();
            let may = may.all(|it| applies(&mut approval, person.id, it, step));
            let is_gone = matches!(commands.last(), Some(Command::DeleteApproval { .. }));
            if is_gone && let Some(message) = approval.card {
                commands.push(Command::DeleteMessage { message });
            }
            let answer = person.send(&batch(commands.clone())).await;
            let is_accepted = answer.outcome == Outcome::Accepted;
            assert_eq!(is_accepted, may, "{commands:?} by {:?}", known[nth]);
            if !may {
                refused += 1;
                continue;
            }
            done += 1;
            if is_gone {
                known.remove(nth);
            } else {
                known[nth] = approval;
            }
        }
        let nth = dice.roll(3);
        if dice.roll(5) == 0 {
            all.cut(nth);
        } else if dice.roll(3) == 0
            && let Some(item) = all.all[nth].1.items().next().cloned()
        {
            let up_to = all.all[nth].1.cursor;
            let about = subject(item.source);
            let later = (dice.roll(2) == 0).then(|| ahead(DAY));
            let command = [
                reads(about, up_to),
                puts_off(&[item.id], later, up_to),
                marks(&[item.id], false, up_to),
            ];
            // It may be gone by now.
            people[nth].try_to(command[dice.roll(3)].clone()).await;
        }
        if step % 9 != 0 {
            continue;
        }
        all.now().await;
        for (person, copy, _) in &all.all {
            let is_known = |it: &&Approval| expected_reader(it, person.id);
            let mut expected: Vec<_> = known.iter().filter(is_known).map(timeless).collect();
            expected.sort_by_key(|it| it.id);
            let held = copy.records.values().filter_map(|it| match it {
                Record::Approval(it) => Some(timeless(it)),
                _ => None,
            });
            assert_eq!(held.collect::<Vec<_>>(), expected);
        }
    }
    all.now().await;
    assert!(done > 20 && refused > 20, "{done} and {refused}");
    assert_eq!(world.number(STANDS_WRONG).await, 0);
    for (nth, person) in people.into_iter().enumerate() {
        all.cut(nth);
        for (title, readers) in &titles {
            let is_reader = readers.contains(&person.id);
            assert!(is_reader || !all.heard[nth].contains(title), "{title}");
        }
    }
}

fn expected_reader(it: &Approval, reader: MemberId) -> bool {
    it.by == reader || it.approvers.iter().any(|it| it.member == reader)
}
