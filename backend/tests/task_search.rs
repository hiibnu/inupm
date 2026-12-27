//! Looking for comments and their files. Section 44 of the contract.
#![cfg(debug_assertions)]

mod common;

use std::time::Duration;

use common::{
    device::{MALFORMED, NOT_THERE, Refusal, TOO_MANY},
    work::*,
    *,
};
use inupm_protocol::{
    ChannelField, Command, CommentFileSearch, CommentId, CommentSearch, FileKind, FoundComments,
    FoundTaskFiles, Has, NewComment, TaskId, search,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;
use tokio::time::sleep;

async fn try_find(person: &Person, wanted: &CommentSearch) -> Result<FoundComments, Refusal> {
    let path = search::search_comments(person.workspace);
    loop {
        match person.ask_json(&path, wanted).await {
            Err(TOO_MANY) => sleep(Duration::from_millis(500)).await,
            answer => return answer,
        }
    }
}

async fn find(person: &Person, wanted: &CommentSearch) -> Vec<CommentId> {
    let found = try_find(person, wanted).await.unwrap();
    assert_eq!(found.count as usize, found.comments.len());
    found.comments.into_iter().map(|it| it.id).collect()
}

async fn find_files(person: &Person, wanted: &CommentFileSearch) -> Vec<String> {
    let path = search::search_comment_files(person.workspace);
    let found: FoundTaskFiles = loop {
        match person.ask_json(&path, wanted).await {
            Err(TOO_MANY) => sleep(Duration::from_millis(500)).await,
            answer => break answer.unwrap(),
        }
    };
    assert_eq!(found.count as usize, found.files.len());
    found.files.into_iter().map(|it| it.file.name).collect()
}

fn words(words: &str) -> CommentSearch {
    CommentSearch {
        words: words.to_owned(),
        ..CommentSearch::default()
    }
}

async fn adds(person: &Person, new: NewComment) -> CommentId {
    let id = new.id;
    person.act(Command::AddComment(new)).await;
    id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn comments_and_their_files_are_found(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let [rak, kasir, hidden]: [TaskId; 3] = [
        rani.plan(gudang, "Rak").await,
        rani.plan(toko, "Kasir").await,
        rani.plan(own, "Hadiah").await,
    ];
    let first = rani.comment(rak, "Ukuran PAPAN 100% pas").await;
    let file = dewi.task_file("Denah_Gudang.pdf").await;
    let second = adds(dewi, new_comment(rak, "Lihat https://rakit.test", &[file])).await;
    let third = rani.comment(kasir, "Papan kasir").await;
    let secret = rani.task_file("Denah rahasia.pdf").await;
    let fourth = adds(rani, new_comment(hidden, "Papan rahasia", &[secret])).await;

    assert_eq!(find(rani, &words("papan")).await, [fourth, third, first]);
    assert_eq!(find(dewi, &words("papan")).await, [third, first]);
    assert_eq!(find(dewi, &words("100%")).await, [first]);
    assert_eq!(
        find(dewi, &words("denah")).await,
        [second],
        "by the name of its file"
    );
    assert_eq!(find(&world.sari, &words("papan")).await, []);
    let by = |has, author| CommentSearch {
        has,
        author,
        ..CommentSearch::default()
    };
    assert_eq!(find(rani, &by(Some(Has::Link), None)).await, [second]);
    assert_eq!(find(dewi, &by(Some(Has::File), None)).await, [second]);
    assert_eq!(find(dewi, &by(None, Some(rani.id))).await, [third, first]);
    let at = rani.comments(rak).await[1].at;
    let days = CommentSearch {
        from: Some(at),
        ..CommentSearch::default()
    };
    assert_eq!(find(dewi, &days).await, [third, second]);
    for wrong in [words(""), words("%"), by(Some(Has::Unknown), None)] {
        assert_eq!(try_find(dewi, &wrong).await, Err(MALFORMED));
    }

    let all = CommentFileSearch::default();
    assert_eq!(
        find_files(rani, &all).await,
        ["Denah rahasia.pdf", "Denah_Gudang.pdf"]
    );
    assert_eq!(find_files(dewi, &all).await, ["Denah_Gudang.pdf"]);
    let named = |words: &str| CommentFileSearch {
        words: words.to_owned(),
        ..CommentFileSearch::default()
    };
    assert_eq!(find_files(budi, &named("dewi denah")).await.len(), 1);
    assert_eq!(find_files(budi, &named("rani denah")).await.len(), 0);
    let narrow = |project, kind, by| CommentFileSearch {
        project,
        kind,
        by,
        ..CommentFileSearch::default()
    };
    assert_eq!(
        find_files(budi, &narrow(Some(gudang), None, None))
            .await
            .len(),
        1
    );
    assert_eq!(
        find_files(budi, &narrow(Some(own), None, None)).await.len(),
        0
    );
    let kind = Some(FileKind::Picture);
    assert_eq!(find_files(budi, &narrow(None, kind, None)).await.len(), 0);
    assert_eq!(
        find_files(budi, &narrow(None, None, Some(dewi.id)))
            .await
            .len(),
        1
    );
    // Files of the task itself are in the copy, and one that was taken out of
    // a comment is nowhere.
    let direct = dewi.task_file("Denah tugas.pdf").await;
    dewi.act(Command::AddTaskFiles {
        task: rak,
        files: vec![direct],
    })
    .await;
    dewi.act(Command::RemoveTaskFile { task: rak, file }).await;
    let left = find_files(rani, &narrow(Some(gudang), None, None)).await;
    assert_eq!(left.len(), 0);
    assert_eq!(find(dewi, &words("denah")).await, []);
    dewi.act(Command::RestoreTaskFile { task: rak, file }).await;

    // Whoever loses sight finds nothing, not even a number.
    let umum = rani.channel("umum").await;
    world.make_guest(budi).await;
    assert_eq!(find(budi, &words("papan")).await, []);
    let value = Some(gudang);
    rani.act(sets_channel(umum, ChannelField::Project { value }))
        .await;
    assert_eq!(find(budi, &words("papan")).await, [first]);
    assert_eq!(find_files(budi, &all).await.len(), 1);
    // An archived project is still looked through, a deleted comment and those
    // of a deleted task are not.
    rani.act(archives(toko, true)).await;
    assert_eq!(find(dewi, &words("papan")).await, [third, first]);
    rani.act(Command::DeleteComment { comment: first }).await;
    assert_eq!(find(dewi, &words("papan")).await, [third]);
    rani.act(Command::DeleteTask { task: rak }).await;
    assert_eq!(find(dewi, &words("lihat")).await, []);
    assert_eq!(find_files(budi, &all).await.len(), 0);
    let update = "UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2";
    world.sql(update, budi.id).await;
    let gone = try_find(budi, &words("papan")).await;
    assert!(
        gone.is_err() && gone != Err(MALFORMED),
        "{gone:?} {NOT_THERE:?}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_found_comes_page_by_page(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Rak").await;
    // Several at the same moment.
    let many = "WITH said AS (
            INSERT INTO comments
                (workspace_id, id, task_id, position, author_id, sent_at, body, file_names)
            SELECT t.workspace_id, n, t.id, n, t.owner_id,
                date_trunc('second', now()) - (n / 7) * interval '1 minute', 'papan ' || n,
                n || '.pdf'
            FROM tasks t, generate_series(1, 70) AS n WHERE t.id = $1
            RETURNING workspace_id, id, task_id, author_id
        ), made AS (
            INSERT INTO files (workspace_id, id, uploader_id, name, size, kind, purpose, finished_at)
            SELECT workspace_id, id, author_id, id || '.pdf', 10, 'document', 'task', now() FROM said
            RETURNING workspace_id, id
        )
        SELECT 1 FROM made";
    let query = sqlx::query(many).bind(i64::from(task));
    query.execute(&world.pool).await.unwrap();
    world
        .run("INSERT INTO task_files (workspace_id, task_id, file_id, comment_id, place, added_by, added_at)
            SELECT workspace_id, task_id, id, id, 0, author_id, now() FROM comments")
        .await;
    let mut wanted = words("papan");
    let mut seen = Vec::new();
    loop {
        let found = try_find(dewi, &wanted).await.unwrap();
        assert_eq!(found.count, if seen.is_empty() { 70 } else { 0 });
        seen.extend(found.comments.iter().map(|it| (it.at, it.id)));
        wanted.before = found.next;
        if found.next.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 70);
    assert!(seen.is_sorted_by(|a, b| a > b));
    let path = search::search_comment_files(dewi.workspace);
    let mut wanted = CommentFileSearch::default();
    let mut seen = Vec::new();
    loop {
        let found: FoundTaskFiles = dewi.ask_json(&path, &wanted).await.unwrap();
        seen.extend(found.files.iter().map(|it| (it.at, it.comment, it.file.id)));
        wanted.before = found.next;
        if found.next.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 70);
    assert!(seen.is_sorted_by(|a, b| a > b));
}
