//! Tags, which two people can make at once, and which only one person may know
//! of. Section 34 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    Command, Happened, LabelField, NewDetails, Outcome, Scope, TagFate, TagId, TaskId, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn merges(tag: TagId, into: TagId) -> Command {
    Command::MergeTag { tag, into }
}

fn deletes(tag: TagId) -> Command {
    Command::DeleteTag { tag }
}

fn restores(tag: TagId, from: Option<TagId>) -> Command {
    Command::RestoreTag { tag, from }
}

async fn fate(person: &Person, tag: TagId) -> Option<TagFate> {
    person.sees_tag(tag).await.expect("they see it").fate
}

async fn tags_on(person: &Person, task: TaskId) -> Vec<TagId> {
    person.see(task).await.details.tags
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_word_means_one_tag(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let rak = rani.make_tag("Rak", None).await;
    // Offline, Dewi made the same one and put it on a task in the same batch.
    let mine = tag_id();
    let mut new = new_task(gudang, "Pesan rak", dewi.id);
    new.details.tags = vec![mine];
    let task = new.id;
    let renamed = LabelField::Color { value: 3 };
    let sent = batch(vec![
        creates_tag(mine, " rak ", None),
        Command::CreateTask(new),
        Command::ChangeTag {
            tag: mine,
            to: renamed,
            only_if: None,
        },
    ]);
    let answer = dewi.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    let replaced: Vec<_> = answer
        .replaced_tags
        .iter()
        .map(|it| (it.from, it.to))
        .collect();
    assert_eq!(replaced, [(mine, rak)]);
    assert_eq!(dewi.send(&sent).await, answer, "the same answer again");
    assert_eq!(tags_on(rani, task).await, [rak]);
    let seen = rani.sees_tag(rak).await.unwrap();
    assert_eq!((seen.name.as_str(), seen.color), ("Rak", 3));
    assert!(rani.sees_tag(mine).await.is_none());

    for (name, reason) in [
        ("  ", INVALID),
        (&*"x".repeat(limits::LABEL_NAME + 1), INVALID),
    ] {
        rani.refused(creates_tag(tag_id(), name, None), reason)
            .await;
    }
    rani.refused(creates_tag(rak, "Lain", None), UNAVAILABLE)
        .await;
    let laci = rani.make_tag("Laci", None).await;
    rani.refused(renames_tag(laci, "RAK"), TAKEN).await;
    // What only the database calls the same.
    rani.act(renames_tag(laci, "\u{39f}\u{394}\u{39f}\u{3a3}"))
        .await;
    let greek = dewi.make_tag("\u{3bf}\u{3b4}\u{3bf}\u{3c2}", None).await;
    assert_eq!(greek, laci);

    world.make_guest(budi).await;
    let umum = rani.channel("umum").await;
    world.link(umum, gudang).await;
    for command in [
        creates_tag(tag_id(), "Tamu", None),
        renames_tag(rak, "Tamu"),
        merges(rak, laci),
        deletes(rak),
        restores(rak, None),
    ] {
        budi.refused(command, UNAVAILABLE).await;
    }
    // Nor does a guest put one on a task.
    budi.refused(tags(task, laci, true), UNAVAILABLE).await;
    assert_eq!(tags_on(rani, task).await, [rak]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn merging_and_deleting_touch_no_task(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let a = rani.make_tag("A", None).await;
    let b = rani.make_tag("B", None).await;
    let c = rani.make_tag("C", None).await;
    let task = rani.plan(gudang, "Pesan rak").await;
    rani.act(tags(task, a, true)).await;
    rani.act(tags(task, a, true)).await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;

    rani.act(merges(a, b)).await;
    dewi.act(merges(a, b)).await;
    let delivery = live.delivery().await;
    assert_eq!((delivery.records.len(), delivery.removed.len()), (1, 0));
    copy.apply(delivery);
    copy.must_match(dewi).await;
    assert_eq!(fate(dewi, a).await, Some(TagFate::MergedInto { tag: b }));
    rani.refused(merges(b, a), UNAVAILABLE).await;
    rani.refused(merges(a, c), UNAVAILABLE).await;
    rani.refused(merges(a, a), INVALID).await;
    rani.refused(deletes(a), UNAVAILABLE).await;
    rani.refused(renames_tag(a, "Z"), UNAVAILABLE).await;

    // Taken back only if it is still so.
    rani.act(restores(a, Some(c))).await;
    rani.act(restores(a, None)).await;
    assert!(fate(rani, a).await.is_some());
    rani.act(restores(a, Some(b))).await;
    assert_eq!(fate(rani, a).await, None);
    assert_eq!(tags_on(dewi, task).await, [a]);

    rani.act(deletes(a)).await;
    rani.act(deletes(a)).await;
    let other = rani.plan(gudang, "Lain").await;
    rani.refused(tags(other, a, true), UNAVAILABLE).await;
    // Someone made the same word anew: both mean it from then on.
    let again = dewi.make_tag("a", None).await;
    assert_ne!(again, a);
    rani.act(restores(a, None)).await;
    let merged = Some(TagFate::MergedInto { tag: again });
    assert_eq!(fate(rani, a).await, merged);

    rani.act(deletes(b)).await;
    world
        .run("UPDATE tags SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL")
        .await;
    rani.refused(restores(b, None), UNAVAILABLE).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn tags_have_an_order_on_a_task(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let a = rani.make_tag("A", None).await;
    let b = rani.make_tag("B", None).await;
    let c = rani.make_tag("C", None).await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let before = |tag, before| Command::TagTask {
        task,
        tag,
        is_on: true,
        before: Some(before),
    };
    rani.act(tags(task, a, true)).await;
    dewi.act(tags(task, b, true)).await;
    rani.act(before(c, a)).await;
    assert_eq!(tags_on(rani, task).await, [c, a, b]);
    // One that is there moves only if a place is named.
    rani.act(tags(task, c, true)).await;
    assert_eq!(tags_on(rani, task).await, [c, a, b]);
    rani.act(before(b, a)).await;
    rani.act(before(b, a)).await;
    assert_eq!(tags_on(rani, task).await, [c, b, a]);
    rani.act(before(c, tag_id())).await;
    assert_eq!(tags_on(rani, task).await, [b, a, c]);
    rani.refused(before(c, c), INVALID).await;
    // Again and again into the same gap.
    for _ in 0..40 {
        rani.act(before(c, a)).await;
        rani.act(before(b, a)).await;
    }
    assert_eq!(tags_on(rani, task).await, [c, b, a]);
    rani.act(tags(task, b, false)).await;
    rani.act(tags(task, b, false)).await;
    assert_eq!(tags_on(rani, task).await, [c, a]);

    // The history says what they meant, and nothing if that did not change.
    let known = |it: Vec<Happened>| {
        let entries = it.into_iter().filter_map(|it| match it {
            Happened::Tagged { tag, name } => Some((true, tag, name)),
            Happened::Untagged { tag, name } => Some((false, tag, name)),
            _ => None,
        });
        entries.collect::<Vec<_>>()
    };
    let other = rani.plan(gudang, "Lain").await;
    rani.act(tags(other, a, true)).await;
    rani.act(merges(b, a)).await;
    rani.act(tags(other, b, true)).await;
    rani.act(tags(other, a, false)).await;
    let said = known(world.history(other).await);
    assert_eq!(said, [(true, a, "A".to_owned())]);
    world.let_time_pass().await;
    rani.act(tags(other, b, false)).await;
    let said = known(world.history(other).await);
    assert_eq!(said[1], (false, a, "A".to_owned()));

    let many = (0..limits::TASK_TAGS).map(|nth| (tag_id(), format!("T{nth}")));
    let many: Vec<_> = many.collect();
    let made = many.iter().map(|(id, name)| creates_tag(*id, name, None));
    let sent = batch(made.collect());
    assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
    let on = many.iter().map(|(id, _)| tags(other, *id, true));
    let sent = batch(on.collect());
    assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
    rani.refused(tags(other, c, true), FULL).await;
}

/// The second rule for tags: the name of a private one reaches nobody else,
/// until its keeper puts it where others are.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_hears_of_a_private_tag(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let [gudang, pribadi] = [rani.project("Gudang").await, rani.project("Pribadi").await];
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let hadiah = rani.make_tag("Hadiah", Some(pribadi)).await;
    let own = rani.plan(pribadi, "Kado Dewi").await;
    rani.act(tags(own, hadiah, true)).await;
    rani.act(renames_tag(hadiah, "Rahasia")).await;
    for person in [dewi, sari] {
        for command in [
            renames_tag(hadiah, "x"),
            deletes(hadiah),
            restores(hadiah, None),
            merges(hadiah, tag_id()),
        ] {
            person.refused(command, UNAVAILABLE).await;
        }
    }
    let shared = dewi.plan(gudang, "Pesan rak").await;
    dewi.refused(tags(shared, hadiah, true), UNAVAILABLE).await;
    // Her private project is no place for the tags of someone else.
    dewi.refused(creates_tag(tag_id(), "x", Some(pribadi)), UNAVAILABLE)
        .await;
    dewi.refused(creates_tag(tag_id(), "x", Some(gudang)), UNAVAILABLE)
        .await;
    let kantor = dewi.make_tag("Kantor", None).await;
    rani.refused(merges(kantor, hadiah), UNAVAILABLE).await;

    // Dewi makes the same word for everyone. She hears of no other one, and
    // Rani sees one living tag with it.
    let rahasia = dewi.make_tag("rahasia", None).await;
    assert_ne!(rahasia, hadiah);
    let merged = Some(TagFate::MergedInto { tag: rahasia });
    assert_eq!(fate(rani, hadiah).await, merged);
    // As soon as that word is free again, hers is back.
    dewi.act(renames_tag(rahasia, "Biasa")).await;
    assert_eq!(fate(rani, hadiah).await, None);
    dewi.act(renames_tag(rahasia, "RAHASIA")).await;
    assert_eq!(fate(rani, hadiah).await, merged);
    let seq = dewi.act(deletes(rahasia)).await;
    assert_eq!(fate(rani, hadiah).await, None);

    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    for word in ["Hadiah", "Rahasia", "Kado", &hadiah.get().to_string()] {
        assert!(!live.heard.contains(word), "{word}");
    }

    // Put where others are, it is everyone's, and stays so.
    rani.act(tags(shared, hadiah, true)).await;
    let seq = rani.act(tags(shared, hadiah, false)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    let known = copy.tag(hadiah).unwrap();
    assert_eq!((known.name.as_str(), known.private_in), ("Rahasia", None));
    dewi.act(renames_tag(hadiah, "Terbuka")).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn several_people_can_have_the_same_private_word(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let mut private = Vec::new();
    for person in [rani, dewi] {
        let copy = person.copy().await;
        let own = copy.projects().find(|it| it.is_private).unwrap().id;
        let tag = person.make_tag("Pribadi", Some(own)).await;
        let task = person.plan(own, "Milikku").await;
        person.act(tags(task, tag, true)).await;
        private.push((tag, own, task));
    }
    let [(rani_tag, rani_own, _), (dewi_tag, dewi_own, _)] = private[..] else {
        panic!("not two");
    };
    assert_eq!(rani.make_tag("PRIBADI", Some(rani_own)).await, rani_tag);
    // Made anew after it was deleted, and then the old one back.
    rani.act(deletes(rani_tag)).await;
    let second = rani.make_tag("Pribadi", Some(rani_own)).await;
    rani.act(restores(rani_tag, None)).await;
    let merged = Some(TagFate::MergedInto { tag: second });
    assert_eq!(fate(rani, rani_tag).await, merged);
    // Rani shares hers. That of Dewi means it from now on.
    let shared = rani.plan(gudang, "Pesan rak").await;
    rani.act(tags(shared, rani_tag, true)).await;
    assert_eq!(tags_on(budi, shared).await, [second]);
    assert!(budi.sees_tag(rani_tag).await.is_none());
    assert_eq!(fate(dewi, dewi_tag).await, merged);
    // On a shared task hers stands as the shared one.
    let other = dewi.plan(gudang, "Lain").await;
    dewi.act(tags(other, dewi_tag, true)).await;
    assert_eq!(tags_on(budi, other).await, [second]);
    dewi.act(tags(other, dewi_tag, false)).await;
    assert_eq!(tags_on(budi, other).await.len(), 0);
    // On a private one it stands as itself.
    let own = NewDetails {
        tags: vec![dewi_tag, second],
        ..NewDetails::default()
    };
    let own = with(dewi_own, "Lagi", dewi.id, own);
    let id = own.id;
    dewi.act(Command::CreateTask(own)).await;
    assert_eq!(tags_on(dewi, id).await, [dewi_tag, second]);
    budi.act(deletes(second)).await;
    assert_eq!(fate(dewi, dewi_tag).await, None);
}

/// The table of races in section 34.
#[sqlx::test(migrator = "MIGRATOR")]
async fn two_mean_the_same_word_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let make = |name| creates_tag(tag_id(), name, None);
    let first = (rani, make("rak"));
    let answers = at_once(&world, first, (dewi, make("Rak"))).await;
    assert_eq!(accepted(&answers), 2);
    let replaced: Vec<_> = answers.iter().flat_map(|it| &it.replaced_tags).collect();
    assert_eq!(replaced.len(), 1, "one of them is told");
    let living = "SELECT count(*) FROM tags";
    assert_eq!(world.number(living).await, 1);

    for is_first in [true, false] {
        let [a, b] = [
            rani.make_tag(&format!("A{is_first}"), None).await,
            rani.make_tag(&format!("B{is_first}"), None).await,
        ];
        let task = dewi.plan(gudang, "Pesan rak").await;
        // Merged against put on a task: it shows the other one either way.
        let put = (dewi, tags(task, a, true));
        let merge = (rani, merges(a, b));
        let answers = if is_first {
            at_once(&world, merge, put).await
        } else {
            at_once(&world, put, merge).await
        };
        assert_eq!(accepted(&answers), 2);
        assert_eq!(tags_on(rani, task).await, [a]);
        rani.act(restores(a, Some(b))).await;

        // Each into the other.
        let first = (rani, merges(a, b));
        let answers = at_once(&world, first, (dewi, merges(b, a))).await;
        assert_eq!(accepted(&answers), 1);
        for (tag, from) in [(a, b), (b, a)] {
            rani.act(restores(tag, Some(from))).await;
        }

        // Deleted against put on a task.
        let task = dewi.plan(gudang, "Lain").await;
        let put = (dewi, tags(task, a, true));
        let delete = (rani, deletes(a));
        let answers = if is_first {
            at_once(&world, delete, put).await
        } else {
            at_once(&world, put, delete).await
        };
        assert_eq!(accepted(&answers), if is_first { 1 } else { 2 });
        assert_eq!(tags_on(rani, task).await.len(), usize::from(!is_first));

        // Two different ones for one task.
        let c = rani.make_tag(&format!("C{is_first}"), None).await;
        let task = dewi.plan(gudang, "Dua tag").await;
        let first = (rani, tags(task, b, true));
        let answers = at_once(&world, first, (dewi, tags(task, c, true))).await;
        assert_eq!(accepted(&answers), 2);
        assert_eq!(tags_on(rani, task).await.len(), 2);
    }
    let private = "SELECT count(*) FROM tags WHERE keeper_id IS NOT NULL";
    assert_eq!(world.number(private).await, 0);
    assert!(!dewi.copy().await.has(Scope::Unknown));
}
