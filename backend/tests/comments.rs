//! Comments and files of tasks. Sections 36 and 43 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{files::png, work::*, *};
use inupm_protocol::{
    Command, CommentId, FileId, FilePurpose, Load, NewComment, NewDetails, Origin, Outcome,
    Position, Record, TaskId, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn says_all(new: NewComment) -> Command {
    Command::AddComment(new)
}

fn deletes(comment: CommentId) -> Command {
    Command::DeleteComment { comment }
}

fn restores(comment: CommentId) -> Command {
    Command::RestoreComment { comment }
}

fn adds_files(task: TaskId, files: &[FileId]) -> Command {
    let files = files.to_vec();
    Command::AddTaskFiles { task, files }
}

fn takes_off(task: TaskId, file: FileId) -> Command {
    Command::RemoveTaskFile { task, file }
}

fn puts_back(task: TaskId, file: FileId) -> Command {
    Command::RestoreTaskFile { task, file }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn people_talk_about_a_task(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Rak").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let load = Load::Comments { task, before: None };
    let page = copy.load(&mut live, load).await;
    assert_eq!(page.records, []);
    assert_eq!(page.comments.unwrap().from, Position(1));

    let file = dewi.task_file("ukuran.pdf").await;
    let mut new = new_comment(task, "  Sudah diukur \n", &[file]);
    let first = new.id;
    let sent = batch(vec![says_all(new.clone())]);
    let answer = dewi.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(dewi.send(&sent).await, answer, "the same batch counts once");
    dewi.refused(says_all(new.clone()), UNAVAILABLE).await;
    copy.follow_to(&mut live, answer.seq).await;
    let seen = copy.comment(first).unwrap();
    assert_eq!(seen.body, "Sudah diukur");
    assert_eq!((seen.author, seen.position), (dewi.id, Position(1)));
    assert_eq!((seen.files[0].id, seen.files.len()), (file, 1));
    assert_eq!(copy.task(task).unwrap().details.comments, 1);

    new = new_comment(task, "Terima kasih", &[]);
    new.answers = Some(first);
    let second = new.id;
    rani.act(says_all(new)).await;
    dewi.act(edits(first, "Sudah diukur ulang")).await;
    let last = dewi.act(edits(first, "Sudah diukur ulang")).await;
    assert_eq!(rani.act(likes(first, true)).await.0, last.0 + 1);
    assert_eq!(rani.act(likes(first, true)).await.0, last.0 + 1);
    let last = budi.act(likes(first, true)).await;
    copy.follow_to(&mut live, last).await;
    let seen = copy.comment(first).unwrap();
    assert!(seen.is_edited);
    assert_eq!(seen.reactions[0].by, [rani.id, budi.id]);
    assert_eq!(copy.comment(second).unwrap().answers, Some(first));
    copy.must_match(budi).await;

    // It goes with everything on it, and comes back in its place.
    let last = dewi.act(deletes(first)).await;
    assert_eq!(dewi.act(deletes(first)).await, last);
    copy.follow_to(&mut live, last).await;
    assert_eq!(copy.comments(task).len(), 1);
    assert_eq!(copy.task(task).unwrap().details.comments, 1);
    assert_eq!(copy.comment(second).unwrap().answers, Some(first));
    for command in [edits(first, "Lagi"), likes(first, true)] {
        dewi.refused(command, UNAVAILABLE).await;
    }
    let mut late = new_comment(task, "Ke yang hilang", &[]);
    late.answers = Some(first);
    rani.refused(says_all(late), UNAVAILABLE).await;
    dewi.act(restores(first)).await;
    let last = budi.act(likes(first, false)).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(copy.comment(first).unwrap().position, Position(1));
    assert_eq!(copy.comment(first).unwrap().reactions[0].by, [rani.id]);
    copy.must_match(budi).await;

    // Only whoever wrote it, not even an owner.
    for command in [edits(first, "Bukan"), deletes(first)] {
        rani.refused(command, UNAVAILABLE).await;
    }
    // Nothing of what is written is refused by the database.
    let photo = dewi.upload("a.png", FilePurpose::Message, &png(2, 2)).await;
    let mut own = new_comment(task, "Diri", &[]);
    own.answers = Some(own.id);
    let long = "x".repeat(limits::COMMENT + 1);
    let wrong = [
        (new_comment(task, " \n ", &[]), INVALID),
        (new_comment(task, &long, &[]), INVALID),
        (own, INVALID),
        (new_comment(task, "", &[photo]), UNAVAILABLE),
        (new_comment(task, "", &[file]), UNAVAILABLE),
        (new_comment(task_id(), "Mana?", &[]), UNAVAILABLE),
    ];
    for (new, reason) in wrong {
        dewi.refused(says_all(new), reason).await;
    }
    dewi.refused(edits(second, ""), UNAVAILABLE).await;
    rani.refused(edits(second, ""), INVALID).await;

    // Deleted for longer than one can take it back.
    dewi.act(deletes(first)).await;
    let old = "UPDATE comments SET deleted_at = now() - interval '31 days'
        WHERE workspace_id = $1 AND id = $2";
    world.sql(old, first).await;
    dewi.refused(restores(first), UNAVAILABLE).await;

    // There is an end to it.
    let many =
        "INSERT INTO comments (workspace_id, id, task_id, position, author_id, sent_at, body)
        SELECT t.workspace_id, n, t.id, 100 + n, t.owner_id, now(), 'Lagi'
        FROM tasks t, generate_series(1, 4999) AS n WHERE t.id = $1";
    let query = sqlx::query(many).bind(i64::from(task));
    query.execute(&world.pool).await.unwrap();
    let new = new_comment(task, "Terlalu banyak", &[]);
    rani.refused(says_all(new.clone()), FULL).await;
    rani.act(deletes(second)).await;
    rani.act(says_all(new)).await;
    rani.refused(restores(second), FULL).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn comments_come_page_by_page(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Rak").await;
    let many =
        "INSERT INTO comments (workspace_id, id, task_id, position, author_id, sent_at, body)
        SELECT t.workspace_id, n, t.id, n, t.owner_id, now(), 'Kata ' || n
        FROM tasks t, generate_series(1, 120) AS n WHERE t.id = $1";
    let query = sqlx::query(many).bind(i64::from(task));
    query.execute(&world.pool).await.unwrap();
    world
        .sql(
            "UPDATE tasks SET last_comment = 120 WHERE workspace_id = $1 AND id = $2",
            task,
        )
        .await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let load = |before| Load::Comments { task, before };
    copy.load(&mut live, load(None)).await;
    assert_eq!(copy.held[&task], Position(71));
    let fifty = CommentId::new(50).unwrap();
    // One between two pages, and one in what is not held.
    rani.act(deletes(fifty)).await;
    let page = copy.load(&mut live, load(Some(Position(71)))).await;
    assert_eq!(page.records.len(), 50);
    assert_eq!(copy.held[&task], Position(20));
    let last = rani.act(restores(fifty)).await;
    let page = copy.load(&mut live, load(Some(Position(20)))).await;
    assert_eq!(page.comments.unwrap().from, Position(1));
    assert!(copy.cursor >= last);
    assert_eq!(copy.comments(task).len(), 120);
    copy.must_match(dewi).await;

    // Single ones, of which some are not there.
    let mut comments: Vec<_> = (118..122).map(|it| CommentId::new(it).unwrap()).collect();
    let pieces = |comments| Load::CommentPieces { comments };
    let page = dewi.look_up(pieces(comments.clone())).await;
    assert_eq!(page.records.len(), 3);
    comments.extend((1..=50).map(|it| CommentId::new(it).unwrap()));
    assert_eq!(dewi.look_up(pieces(comments)).await.records, []);

    // Long ones fill a page sooner.
    world
        .run("UPDATE comments SET body = repeat('x', 20000) WHERE position <= 120")
        .await;
    let page = dewi.look_up(load(None)).await;
    let bytes = page.records.len() * 20_000;
    assert!(bytes > limits::PAGE_BYTES && bytes < limits::PAGE_BYTES + 20_001);
    let from = u64::try_from(121 - page.records.len()).unwrap();
    assert_eq!(page.comments.unwrap().from, Position(from));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn tasks_have_files(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let task = rani.plan(gudang, "Rak").await;
    let [a, b, c, d] = [
        dewi.task_file("a.pdf").await,
        dewi.task_file("b.pdf").await,
        dewi.task_file("c.pdf").await,
        dewi.task_file("d.pdf").await,
    ];
    assert!(!rani.may_read(a).await && dewi.may_read(a).await);
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    dewi.act(adds_files(task, &[b, a])).await;
    let ids = |copy: &Copy| {
        let files = &copy.task(task).unwrap().details.files;
        files.iter().map(|it| it.file.id).collect::<Vec<_>>()
    };
    let wrong = [
        (dewi, adds_files(task, &[]), INVALID),
        (dewi, adds_files(task, &[c, c]), INVALID),
        (dewi, adds_files(task, &[a]), UNAVAILABLE),
        (rani, adds_files(task, &[c]), UNAVAILABLE),
        (rani, takes_off(task, c), UNAVAILABLE),
        (rani, puts_back(task, c), UNAVAILABLE),
    ];
    for (person, command, reason) in wrong {
        person.refused(command, reason).await;
    }
    // Everyone who works there keeps them in order, as in the product.
    let last = rani.act(takes_off(task, b)).await;
    assert_eq!(rani.act(takes_off(task, b)).await, last);
    copy.follow_to(&mut live, last).await;
    assert_eq!(ids(&copy), [a]);
    assert!(rani.may_read(a).await && !rani.may_read(b).await);
    dewi.act(adds_files(task, &[c])).await;
    let last = dewi.act(puts_back(task, b)).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(ids(&copy), [b, a, c]);
    copy.must_match(budi).await;

    // A copy holds the file without another upload, until the last one lets go.
    let copies = |files: &[FileId]| {
        let details = NewDetails {
            files: files.to_vec(),
            origin: Some(Origin::Task { task }),
            ..NewDetails::default()
        };
        with(toko, "Salinan", rani.id, details)
    };
    let new = copies(&[a, c]);
    let other = new.id;
    rani.act(Command::CreateTask(new)).await;
    assert_eq!(rani.see(other).await.details.files.len(), 2);
    let twice = copies(&[a, a]);
    rani.refused(Command::CreateTask(twice), INVALID).await;
    rani.act(takes_off(task, a)).await;
    rani.act(takes_off(other, c)).await;
    assert!(budi.may_read(a).await && budi.may_read(c).await);
    rani.act(takes_off(other, a)).await;
    assert!(!budi.may_read(a).await);
    // One that was removed, one of someone else, and one in a comment.
    let said = new_comment(task, "", &[d]);
    let comment = said.id;
    dewi.act(says_all(said)).await;
    let strange = dewi.task_file("lain.pdf").await;
    for file in [a, strange, d] {
        let new = Command::CreateTask(copies(&[file]));
        rani.refused(new, UNAVAILABLE).await;
    }

    // Of a comment only whoever wrote it, and it never says nothing.
    assert!(budi.may_read(d).await);
    rani.refused(takes_off(task, d), UNAVAILABLE).await;
    dewi.refused(takes_off(task, d), UNAVAILABLE).await;
    dewi.act(edits(comment, "Lihat")).await;
    dewi.act(takes_off(task, d)).await;
    assert!(!budi.may_read(d).await);
    dewi.refused(edits(comment, ""), INVALID).await;
    dewi.act(puts_back(task, d)).await;
    dewi.act(edits(comment, "")).await;
    assert_eq!(budi.comments(task).await[0].files[0].id, d);
    dewi.act(deletes(comment)).await;
    assert!(!budi.may_read(d).await);
    dewi.refused(takes_off(task, d), UNAVAILABLE).await;
    dewi.act(restores(comment)).await;
    assert!(budi.may_read(d).await);

    // The bytes stay as long as anything can come back.
    dewi.act(Command::DeleteTask { task }).await;
    assert!(!budi.may_read(c).await && !budi.may_read(d).await);
    world
        .run("UPDATE files SET finished_at = finished_at - interval '3 days'")
        .await;
    dewi.act(Command::RestoreTask { task }).await;
    assert!(budi.may_read(c).await && budi.may_read(d).await);

    let many =
        "INSERT INTO files (workspace_id, id, uploader_id, name, size, kind, purpose, finished_at)
        SELECT m.workspace_id, n, m.id, n || '.pdf', 10, 'document', 'task', now()
        FROM members m, generate_series(1, 50) AS n WHERE m.id = $1";
    let query = sqlx::query(many).bind(i64::from(dewi.id));
    query.execute(&world.pool).await.unwrap();
    let many: Vec<_> = (1..=48).map(|it| FileId::new(it).unwrap()).collect();
    dewi.act(adds_files(task, &many)).await;
    let more = FileId::new(49).unwrap();
    dewi.refused(adds_files(task, &[more]), FULL).await;
    dewi.act(takes_off(task, b)).await;
    dewi.act(adds_files(task, &[more])).await;
    dewi.refused(puts_back(task, b), FULL).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_at_once_around_a_comment(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let task = rani.plan(gudang, "Rak").await;
    let removes = || Command::DeleteTask { task };
    let back = || Command::RestoreTask { task };

    // A comment on a task that is being deleted: it goes and comes back with
    // it, or it is refused.
    let new = new_comment(task, "Sempat", &[]);
    let first = new.id;
    let answers = at_once(&world, (dewi, says_all(new)), (rani, removes())).await;
    assert_eq!(accepted(&answers), 2);
    rani.act(back()).await;
    assert_eq!(dewi.comments(task).await[0].id, first);
    let late = says_all(new_comment(task, "Terlambat", &[]));
    let answers = at_once(&world, (rani, removes()), (dewi, late)).await;
    assert_eq!(answers[1].outcome, refused(UNAVAILABLE));
    rani.act(back()).await;

    // An answer to a comment that is being deleted.
    let answer = |to| {
        let mut new = new_comment(task, "Setuju", &[]);
        new.answers = Some(to);
        new
    };
    let new = answer(first);
    let id = new.id;
    let answers = at_once(&world, (rani, says_all(new)), (dewi, deletes(first))).await;
    assert_eq!(accepted(&answers), 2);
    let left = dewi.comments(task).await;
    assert_eq!((left[0].id, left[0].answers), (id, Some(first)));
    dewi.act(restores(first)).await;
    let late = says_all(answer(first));
    let answers = at_once(&world, (dewi, deletes(first)), (rani, late)).await;
    assert_eq!(answers[1].outcome, refused(UNAVAILABLE));

    // A task goes into Pribadi while someone writes, edits, or adds a file.
    let task = rani.plan(gudang, "Pribadi").await;
    let new = says_all(new_comment(task, "Aku ikut", &[]));
    let answers = at_once(&world, (dewi, new), (rani, moves(task, gudang, own))).await;
    assert_eq!(answers[1].outcome, refused(UNAVAILABLE), "it is hers too");
    let task = rani.plan(gudang, "Pribadi").await;
    let new = says_all(new_comment(task, "Aku ikut", &[]));
    let answers = at_once(&world, (rani, moves(task, gudang, own)), (dewi, new)).await;
    assert_eq!(answers[1].outcome, refused(UNAVAILABLE), "it is gone");
    let task = rani.plan(gudang, "Berkas").await;
    let file = dewi.task_file("a.pdf").await;
    let adds = adds_files(task, &[file]);
    let answers = at_once(
        &world,
        (dewi, adds.clone()),
        (rani, moves(task, gudang, own)),
    )
    .await;
    assert_eq!(answers[1].outcome, refused(UNAVAILABLE));
    // What was taken back does not hold the task.
    dewi.act(takes_off(task, file)).await;
    rani.act(moves(task, gudang, own)).await;
    dewi.refused(puts_back(task, file), UNAVAILABLE).await;
    assert!(!dewi.may_read(file).await);
}

/// Whoever loses sight of a project has nothing left of what hung on it, and
/// a task that moves between two that they see takes its comments along.
#[sqlx::test(migrator = "MIGRATOR")]
async fn comments_follow_their_task(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let umum = rani.channel("umum").await;
    let acara = rani.make_channel("acara", false, &[budi.id]).await;
    let task = rani.plan(gudang, "Rak").await;
    let file = rani.task_file("a.pdf").await;
    let new = new_comment(task, "Lihat", &[file]);
    let comment = new.id;
    rani.act(says_all(new)).await;
    world.make_guest(budi).await;
    budi.refused(says_all(new_comment(task, "?", &[])), UNAVAILABLE)
        .await;
    assert!(!budi.may_read(file).await);
    assert_eq!(budi.comments(task).await, []);
    world.link(umum, gudang).await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let load = Load::Comments { task, before: None };
    copy.load(&mut live, load).await;
    assert!(budi.may_read(file).await);
    budi.comment(task, "Aku lihat").await;

    // Into a project that he gains in the same moment.
    rani.act(moves(task, gudang, toko)).await;
    let gone = budi
        .look_up(Load::CommentPieces {
            comments: vec![comment],
        })
        .await;
    assert!(gone.records.is_empty() && !budi.may_read(file).await);
    let last = rani.act(edits(comment, "Lihat ini")).await;
    copy.follow_to(&mut live, last).await;
    assert!(copy.task(task).is_none() && copy.comments(task).is_empty());
    rani.act(moves(task, toko, gudang)).await;
    let last = rani.act(edits(comment, "Lihat lagi")).await;
    copy.follow_to(&mut live, last).await;
    let load = Load::Comments { task, before: None };
    copy.load(&mut live, load).await;
    assert_eq!(copy.comments(task).len(), 2);
    drop(live);
    let project = |to| Command::ChangeChannel {
        conversation: acara,
        to: inupm_protocol::ChannelField::Project { value: Some(to) },
        only_if: None,
    };
    let all = batch(vec![
        moves(task, gudang, toko),
        edits(comment, "Pindah"),
        project(toko),
    ]);
    assert_eq!(rani.send(&all).await.outcome, Outcome::Accepted);
    let last = rani.act(edits(comment, "Pindah juga")).await;
    let mut live = budi.follow(&copy).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(copy.comments(task)[0].body, "Pindah juga");
    copy.must_match(budi).await;

    // Everything that he hears of a private one is nothing.
    let own = dewi.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let hidden = dewi.plan(own, "Hadiah").await;
    let secret = dewi.task_file("rahasia-berkas.pdf").await;
    let new = new_comment(hidden, "rahasia-kata", &[secret]);
    let said = new.id;
    dewi.act(says_all(new)).await;
    dewi.act(adds_files(
        hidden,
        &[dewi.task_file("rahasia-lain.pdf").await],
    ))
    .await;
    let last = dewi.act(likes(said, true)).await;
    copy.follow_to(&mut live, last).await;
    let page = copy
        .load(
            &mut live,
            Load::CommentPieces {
                comments: vec![said],
            },
        )
        .await;
    assert_eq!(page.records, []);
    let load = Load::Comments {
        task: hidden,
        before: None,
    };
    let page = copy.load(&mut live, load).await;
    assert!(page.comments.is_none() && page.records.is_empty());
    assert!(!rani.may_read(secret).await && !budi.may_read(secret).await);
    assert!(!live.heard.contains("rahasia"));
    let named = format!("{}", said.get());
    assert!(!live.heard.contains(&named));

    // The last sight of it goes, and with it all.
    let last = rani
        .act(Command::ChangeChannel {
            conversation: acara,
            to: inupm_protocol::ChannelField::Project { value: None },
            only_if: None,
        })
        .await;
    copy.follow_to(&mut live, last).await;
    let left = copy.records.values();
    let left = left.filter(|it| matches!(it, Record::Comment(_) | Record::Task(_)));
    let left = left.filter(|it| it.scope() == inupm_protocol::Scope::Project { id: toko });
    assert_eq!(left.count(), 0);
    assert!(!budi.may_read(file).await);
    copy.must_match(budi).await;
}
