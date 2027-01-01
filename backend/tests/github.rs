//! Pushes at GitHub that show in a channel. Sections 107 to 110 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{MALFORMED, SIGNED_OUT},
    github::*,
    *,
};
use inupm_protocol::{
    Access, AuditPage, Audited, ChannelField, ChatLine, Command, ConversationId, GithubConnected,
    HookId, MemberId, Message, MessageContent, Push,
    audit::audit,
    github::{hook_remove, hook_renew, hooks},
    limits,
};
use inupm_server::MIGRATOR;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::PgPool;

const LINES: &str = "SELECT count(*) FROM messages WHERE line ->> 'line' = 'push'";

fn pushes(copy: &Copy, channel: ConversationId) -> Vec<(MemberId, Push)> {
    let line = |it: &&Message| match &it.content {
        MessageContent::Line {
            line: ChatLine::Push { push },
        } if it.conversation == channel => Some((it.author, push.clone())),
        _ => None,
    };
    copy.messages().iter().filter_map(line).collect()
}

fn set(member: MemberId, to: Access) -> Command {
    Command::SetAccess {
        member,
        to,
        only_if: None,
    }
}

async fn change(person: &Person, path: &str) -> u16 {
    let device = person.device();
    device.raw(Method::POST, path, String::new()).await.0
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_push_shows_as_a_quiet_line(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let hook = rani.connect(umum).await;
    assert_eq!((hook.by, hook.channel), (rani.id, Some(umum)));
    assert_eq!((&hook.repository, hook.heard_at), (&None, None));
    let setup = hook.setup.unwrap();
    assert!(
        setup
            .url
            .starts_with("https://inupm.example/v1/hooks/github/")
    );

    // Only the ping tells which repository it is, and nobody else hears of it.
    let mut copy = dewi.full_copy().await;
    let mut live = dewi.follow(&copy).await;
    let before = copy.clone();
    let ping =
        json!({ "zen": "Keep it logically awesome.", "repository": { "full_name": REPOSITORY } });
    assert_eq!(tell(rani, &setup, "ping", &ping).await, 204);
    let heard = rani.hooks().await.unwrap().remove(0);
    assert_eq!(heard.repository.as_deref(), Some(REPOSITORY));
    assert!(heard.heard_at.is_some());
    assert_eq!(world.number(LINES).await, 0);

    assert_eq!(
        tell(rani, &setup, "push", &pushed(3, "  Perbaiki\tstruk ")).await,
        204
    );
    copy.apply(live.delivery().await);
    let expected = Push {
        repository: REPOSITORY.to_owned(),
        branch: "main".to_owned(),
        commits: 3,
        head: HEAD.to_owned(),
        title: "Perbaiki struk".to_owned(),
        by: "sari-dev".to_owned(),
    };
    assert_eq!(pushes(&copy, umum), [(rani.id, expected)]);
    // Quiet: nothing but the line and the end of the channel has changed, so
    // nobody has something unread or a notice.
    let changed = copy
        .records
        .iter()
        .filter(|(key, it)| before.records.get(key) != Some(it));
    assert!(changed.count() <= 2, "only the line and its channel");
    copy.must_match(dewi).await;

    // Whoever connected it may leave. It goes on.
    rani.act(set(dewi.id, Access::Admin)).await;
    let other = dewi.connect(umum).await.setup.unwrap();
    rani.act(Command::DeactivateMember { member: dewi.id })
        .await;
    assert_eq!(push(rani, &other, "Setelah pergi").await, 204);
    let copy = rani.full_copy().await;
    assert_eq!(pushes(&copy, umum).last().unwrap().0, dewi.id);
}

/// GitHub sends the same again when somebody asks it to, or both at once.
#[sqlx::test(migrator = "MIGRATOR")]
async fn the_same_body_counts_once(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let setup = rani
        .connect(rani.channel("umum").await)
        .await
        .setup
        .unwrap();
    let body = pushed(1, "Sekali");
    let once = || tell(rani, &setup, "push", &body);
    assert_eq!(tokio::join!(once(), once(), once()), (204, 204, 204));
    assert_eq!(world.number(LINES).await, 1);
    assert_eq!(push(rani, &setup, "Lain").await, 204);
    assert_eq!(world.number(LINES).await, 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_commits_on_a_branch_make_a_line(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let setup = rani
        .connect(rani.channel("umum").await)
        .await
        .setup
        .unwrap();
    let with = |name: &str, value: Value| {
        let mut body = pushed(1, "Apa saja");
        body[name] = value;
        body
    };
    let quiet = [
        ("push", with("ref", json!("refs/tags/v1"))),
        ("push", with("deleted", json!(true))),
        ("push", pushed(0, "")),
        ("push", with("head_commit", Value::Null)),
        ("issues", with("action", json!("opened"))),
        ("", pushed(1, "Tanpa nama")),
    ];
    for (event, body) in quiet {
        assert_eq!(
            tell(rani, &setup, event, &body).await,
            204,
            "{event} {body}"
        );
    }
    let wrong = [
        with("repository", json!({ "full_name": "https://evil.test/x" })),
        with("commits", json!("viele")),
        with("head_commit", json!({ "id": "../../x", "message": "" })),
        json!([]),
    ];
    for body in wrong {
        assert_eq!(tell(rani, &setup, "push", &body).await, 400, "{body}");
    }
    assert_eq!(world.number(LINES).await, 0);
}

/// Words from outside are shown to people, so they are only words.
#[sqlx::test(migrator = "MIGRATOR")]
async fn hostile_words_stay_one_short_line(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let setup = rani.connect(umum).await.setup.unwrap();
    let mut body = pushed(
        1,
        &format!("<b>@Rani</b>\u{202e}\u{0}\u{7} {}", "x".repeat(5000)),
    );
    body["ref"] = json!(format!("refs/heads/{}", "b/".repeat(1000)));
    body["sender"]["login"] = json!("a\nb\u{2066}");
    assert_eq!(tell(rani, &setup, "push", &body).await, 204);
    let (_, push) = pushes(&rani.full_copy().await, umum).remove(0);
    assert!(push.title.starts_with("<b>@Rani</b> xxx"), "{push:?}");
    assert_eq!(push.title.chars().count(), limits::COMMIT_TITLE);
    assert_eq!(push.branch.chars().count(), limits::BRANCH);
    assert_eq!(push.by, "a b");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_managers_learn_of_connections(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let keuangan = rani.channel("keuangan").await;
    let hook = rani.connect(keuangan).await;
    let own = rani.workspace;
    let paths = [
        (Method::GET, hooks(own)),
        (Method::POST, hooks(own)),
        (Method::POST, hook_renew(own, hook.id)),
        (Method::POST, hook_remove(own, hook.id)),
    ];
    for (method, path) in paths {
        let missing = path.replace(&own.to_string(), "2999999999");
        let hidden = dewi
            .device()
            .raw(method.clone(), &path, "{".to_owned())
            .await;
        assert_eq!(hidden.0, 404, "{path}");
        for (device, path) in [(dewi.device(), &missing), (sari.device(), &path)] {
            assert_eq!(
                device.raw(method.clone(), path, "{".to_owned()).await,
                hidden
            );
        }
        let stranger = world.device().raw(method, &path, String::new()).await;
        assert_eq!(stranger.0, 401);
    }
    assert_eq!(
        world.device().get::<Value>(&hooks(own)).await,
        Err(SIGNED_OUT)
    );

    // Another manager is not in the private channel: they may only end it.
    rani.act(set(budi.id, Access::Admin)).await;
    assert_eq!(
        push(rani, hook.setup.as_ref().unwrap(), "Rahasia").await,
        204
    );
    let (_, body) = budi.get(&hooks(own)).await;
    for hidden in ["setup", "secret", "url", REPOSITORY, &keuangan.to_string()] {
        assert!(!body.contains(hidden), "{hidden} in {body}");
    }
    assert_eq!(
        pushes(&budi.full_copy().await, keuangan),
        [] as [(MemberId, Push); 0]
    );
    assert_eq!(
        budi.try_connect(keuangan).await,
        Ok(GithubConnected::NoChannel)
    );
    assert_eq!(change(budi, &hook_renew(own, hook.id)).await, 404);
    assert_eq!(
        rani.hooks().await.unwrap()[0].setup,
        hook.setup,
        "still the same"
    );
    assert_eq!(change(budi, &hook_remove(own, hook.id)).await, 200);
    assert_eq!(push(rani, &hook.setup.unwrap(), "Lagi").await, 404);

    // What was noted hides the channel as well.
    let noted = async |person: &Person| {
        let page: AuditPage = person.device().get(&audit(own, None)).await.unwrap();
        let entries = page.entries.into_iter().map(|it| it.what);
        entries
            .filter(|it| !matches!(it, Audited::Access { .. }))
            .collect::<Vec<_>>()
    };
    let all = |channel| {
        [
            Audited::GithubRemoved { channel },
            Audited::GithubConnected { channel },
        ]
    };
    assert_eq!(noted(rani).await, all(Some(keuangan)));
    assert_eq!(noted(budi).await, all(None));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_channel_must_be_open_to_whoever_connects_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, sari) = (&world.rani, &world.sari);
    let umum = rani.channel("umum").await;
    let chat = rani.start(&[world.dewi.id]).await;
    let theirs = sari.channel("umum").await;
    for closed in [chat, theirs, conversation_id()] {
        let answer = rani.try_connect(closed).await;
        assert_eq!(answer, Ok(GithubConnected::NoChannel));
    }
    let bad = rani
        .device()
        .post::<Value>(&hooks(rani.workspace), &json!({}))
        .await;
    assert_eq!(bad, Err(MALFORMED));
    for _ in 0..limits::HOOKS {
        rani.connect(umum).await;
    }
    assert_eq!(rani.try_connect(umum).await, Ok(GithubConnected::Full));
    let hooks = rani.hooks().await.unwrap();
    assert!(hooks.is_sorted_by(|a, b| a.id > b.id), "newest first");
    // Another company has places of its own, and no way to these.
    sari.connect(theirs).await;
    let path = hook_remove(sari.workspace, hooks[0].id);
    assert_eq!(change(sari, &path).await, 200);
    assert_eq!(rani.hooks().await.unwrap().len(), limits::HOOKS);

    // An archived channel takes nothing.
    let setup = hooks[0].setup.as_ref().unwrap();
    let is_archived = true;
    rani.act(sets_channel(umum, ChannelField::Archived { is_archived }))
        .await;
    assert_eq!(push(rani, setup, "Arsip").await, 404);
    assert_eq!(rani.try_connect(umum).await, Ok(GithubConnected::NoChannel));
    let is_archived = false;
    rani.act(sets_channel(umum, ChannelField::Archived { is_archived }))
        .await;
    assert_eq!(push(rani, setup, "Kembali").await, 204);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn another_secret_ends_the_old_one(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let hook = rani.connect(rani.channel("umum").await).await;
    let old = hook.setup.unwrap();
    assert_eq!(push(&rani, &old, "Satu").await, 204);
    assert_eq!(
        change(&rani, &hook_renew(rani.workspace, hook.id)).await,
        200
    );
    let renewed = rani.hooks().await.unwrap().remove(0);
    assert_eq!(renewed.heard_at, None, "it waits for GitHub again");
    let new = renewed.setup.unwrap();
    // Only the secret has to be entered again.
    assert_eq!(new.url, old.url);
    assert_ne!(new.secret, old.secret);
    assert_eq!(push(&rani, &old, "Dua").await, 404);
    assert_eq!(push(&rani, &new, "Dua").await, 204);
    let gone = HookId::new(u64::from(u32::MAX)).unwrap();
    assert_eq!(change(&rani, &hook_renew(rani.workspace, gone)).await, 404);

    // The same server tells the same again, and another one nothing of it.
    world.restart().await;
    let rani = world.rani.clone();
    assert_eq!(rani.hooks().await.unwrap()[0].setup, Some(new.clone()));
    world.change(
        "INUPM_SECRET",
        "1b0f2c94d1e7a35882c6194ebd70f35a1746e9032bd8c57f60a41e93dc285b7f",
    );
    world.restart().await;
    assert_eq!(push(&world.rani, &new, "Tiga").await, 404);
    assert_ne!(world.rani.hooks().await.unwrap()[0].setup, Some(new));
}

/// Only what may come again is kept, and no company keeps it for another.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_arrived_long_ago_is_forgotten(pool: PgPool) {
    const KEPT: &str = "SELECT count(*) FROM github_pushes";
    let mut world = World::new(pool).await;
    for person in [&world.rani, &world.sari] {
        let umum = person.channel("umum").await;
        let setup = person.connect(umum).await.setup.unwrap();
        assert_eq!(push(person, &setup, "Lama").await, 204);
        assert_eq!(push(person, &setup, "Baru").await, 204);
    }
    world
        .run(
            "UPDATE github_pushes SET at = at - interval '31 days'
             WHERE (workspace_id, body_hash) IN
                 (SELECT workspace_id, min(body_hash) FROM github_pushes GROUP BY 1)",
        )
        .await;
    assert_eq!(world.number(KEPT).await, 4);
    world.restart().await;
    let cleaned = async {
        while world.number(KEPT).await > 2 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(PATIENCE, cleaned).await.unwrap();
    assert_eq!(world.number(LINES).await, 4, "the lines stay");
}
