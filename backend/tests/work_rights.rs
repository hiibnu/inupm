//! That nobody does with comments, files, templates, and links what they may
//! not, and that nobody can tell what is forbidden from what is not there.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    ChannelField, Command, CommentId, FileId, Load, MemberId, MessageId, ProjectId, Repeat, TaskId,
    TemplateId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// One of each, in one project.
#[derive(Clone, Copy)]
struct Place {
    project: ProjectId,
    task: TaskId,
    comment: CommentId,
    file: FileId,
    template: TemplateId,
}

async fn fill(person: &Person, project: ProjectId) -> Place {
    let task = person.plan(project, "Isi").await;
    let file = person.task_file("isi.pdf").await;
    let template = new_template(project, "Isi", vec![plan_of("Isi", person.id)]);
    let place = Place {
        project,
        task,
        comment: person.comment(task, "Isi").await,
        file,
        template: template.id,
    };
    person
        .do_all(vec![
            Command::AddTaskFiles {
                task,
                files: vec![file],
            },
            Command::SaveTemplate(template),
        ])
        .await;
    place
}

/// Everything new that someone can do with it.
fn all(it: Place, me: MemberId, own_file: FileId, message: MessageId) -> Vec<Command> {
    let Place {
        project,
        task,
        comment,
        file,
        template,
    } = it;
    let mut answer = new_comment(task, "Aku", &[]);
    answer.answers = Some(comment);
    vec![
        Command::AddComment(new_comment(task, "Aku", &[])),
        Command::AddComment(answer),
        edits(comment, "Aku"),
        Command::DeleteComment { comment },
        Command::RestoreComment { comment },
        likes(comment, true),
        likes(comment, false),
        Command::AddTaskFiles {
            task,
            files: vec![own_file],
        },
        Command::RemoveTaskFile { task, file },
        Command::RestoreTaskFile { task, file },
        repeats(task, Some(Repeat::Day)),
        Command::SaveTemplate(new_template(project, "Aku", vec![plan_of("", me)])),
        Command::RenameTemplate {
            template,
            name: "Aku".to_owned(),
            only_if: None,
        },
        Command::DeleteTemplate { template },
        Command::RestoreTemplate { template },
        links(message, Some(task)),
    ]
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_forbidden_looks_like_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let umum = rani.channel("umum").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let shared = fill(rani, gudang).await;
    let hidden = fill(rani, own).await;
    let archived = fill(rani, toko).await;
    rani.act(archives(toko, true)).await;
    let nothing = Place {
        project: project_id(),
        task: task_id(),
        comment: comment_id(),
        file: FileId::new(1).unwrap(),
        template: template_id(),
    };
    let said = dewi.say(umum, "Halo").await;
    let there = sari.copy().await;
    let theirs = there.conversations().next().unwrap().id;
    let foreign = sari.say(theirs, "Halo").await;
    world.make_guest(budi).await;
    let files = "SELECT (SELECT count(*) FROM comments) + (SELECT count(*) FROM task_files)
        + (SELECT count(*) FROM templates) + (SELECT count(*) FROM comment_reactions)
        + (SELECT coalesce(max(seq), 0) FROM workspace_counters)";
    let mut own_files = Vec::new();
    for person in [dewi, budi, sari] {
        own_files.push(person.task_file("aku.pdf").await);
    }
    let before = world.number(files).await;
    let cases = [
        (dewi, hidden, own_files[0], said),
        (dewi, archived, own_files[0], said),
        (dewi, nothing, own_files[0], said),
        (budi, shared, own_files[1], said),
        (budi, hidden, own_files[1], said),
        (budi, nothing, own_files[1], said),
        (sari, shared, own_files[2], foreign),
        (sari, hidden, own_files[2], foreign),
    ];
    for (person, place, file, message) in cases {
        for command in all(place, person.id, file, message) {
            person.refused(command, UNAVAILABLE).await;
        }
        if place.task != archived.task {
            let shown = Command::SendMessage(shares(umum, place.task));
            person.refused(shown, UNAVAILABLE).await;
        }
    }
    // Not whoever keeps it either, while it is archived.
    for command in all(archived, rani.id, own_files[0], said) {
        rani.refused(command, UNAVAILABLE).await;
    }
    assert_eq!(world.number(files).await, before, "nothing happened at all");

    // Nor can anyone ask for it.
    for (person, place) in [
        (dewi, hidden),
        (budi, shared),
        (sari, shared),
        (dewi, nothing),
    ] {
        let Place { task, project, .. } = place;
        let loads = [
            Load::Comments { task, before: None },
            Load::CommentPieces {
                comments: vec![place.comment],
            },
            Load::History { task, before: None },
            Load::LatestChanges { project },
            Load::Talk { task, before: None },
        ];
        for load in loads {
            let page = person.look_up(load.clone()).await;
            let expected = inupm_protocol::Page {
                request: page.request,
                at: page.at,
                ..inupm_protocol::Page::default()
            };
            assert_eq!(page, expected, "{load:?}");
        }
        assert!(!person.may_read(place.file).await);
    }

    // What someone else wrote stays theirs, whatever one is.
    let their = dewi.comment(shared.task, "Milik Dewi").await;
    for command in [
        edits(their, "Aku"),
        Command::DeleteComment { comment: their },
        Command::RestoreComment { comment: their },
    ] {
        rani.refused(command, UNAVAILABLE).await;
    }
    // A guest who sees the project reads and comments, and no more.
    rani.act(sets_channel(
        umum,
        ChannelField::Project {
            value: Some(gudang),
        },
    ))
    .await;
    budi.comment(shared.task, "Aku juga").await;
    budi.refused(sets(shared.task, title("Aku")), UNAVAILABLE)
        .await;
    let task = new_task(gudang, "Aku", budi.id);
    budi.refused(Command::CreateTask(task), UNAVAILABLE).await;
    let step = adds_step(shared.task, new_step("Aku"), None);
    budi.refused(step, UNAVAILABLE).await;
    let template = new_template(gudang, "Tamu", vec![plan_of("", budi.id)]);
    budi.refused(Command::SaveTemplate(template), UNAVAILABLE)
        .await;
    let template = shared.template;
    budi.refused(Command::DeleteTemplate { template }, UNAVAILABLE)
        .await;
    // IDs that are taken look the same, wherever they are.
    let mut taken = new_comment(shared.task, "Aku", &[]);
    for id in [hidden.comment, shared.comment] {
        taken.id = id;
        dewi.refused(Command::AddComment(taken.clone()), UNAVAILABLE)
            .await;
    }
    let mut taken = new_template(gudang, "Aku", vec![plan_of("", dewi.id)]);
    for id in [hidden.template, shared.template] {
        taken.id = id;
        dewi.refused(Command::SaveTemplate(taken.clone()), UNAVAILABLE)
            .await;
    }
}

/// Everything that others had to do with keeps a task where they see it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_of_several_is_not_hidden(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let umum = rani.channel("umum").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let file = dewi.task_file("a.pdf").await;
    for nth in 0..4 {
        let task = rani.plan(gudang, "Milik siapa").await;
        rani.comment(task, "Milikku").await;
        let (touch, back) = match nth {
            0 => {
                let new = new_comment(task, "Aku ikut", &[]);
                let comment = new.id;
                (Command::AddComment(new), Command::DeleteComment { comment })
            }
            1 => (
                Command::AddTaskFiles {
                    task,
                    files: vec![file],
                },
                Command::RemoveTaskFile { task, file },
            ),
            2 => {
                let said = dewi.say(umum, "Soal itu").await;
                (links(said, Some(task)), links(said, None))
            }
            _ => {
                let shown = shares(umum, task);
                let message = shown.id;
                (
                    Command::SendMessage(shown),
                    Command::DeleteMessage { message },
                )
            }
        };
        dewi.act(touch).await;
        rani.refused(moves(task, gudang, own), UNAVAILABLE).await;
        dewi.act(back).await;
        rani.act(moves(task, gudang, own)).await;
        assert!(!dewi.sees_task(task).await);
    }
}
