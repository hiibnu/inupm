//! Asking people in, and coming in.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{MALFORMED, NOT_THERE, SIGNED_OUT, TOO_MANY},
    mailbox::{self, address, mails},
    *,
};
use inupm_protocol::{
    Access, ChatLine, Command, ConversationId, Decline, Done, InvitationKey, Invitations, Invite,
    InviteId, Invited, Join, Language, LinkChange, LookAt, MessageContent, Scope, http, limits,
    workspaces::{self, DECLINE, JOIN, LOOK},
};
use inupm_server::MIGRATOR;
use reqwest::Method;
use sqlx::PgPool;

fn asks(emails: &[&str]) -> Invite {
    Invite {
        emails: emails.iter().map(|it| (*it).to_owned()).collect(),
        access: Access::Member,
        channel: None,
        language: Language::Id,
    }
}

fn asks_guest(email: &str, channel: ConversationId) -> Invite {
    Invite {
        access: Access::Guest,
        channel: Some(channel),
        ..asks(&[email])
    }
}

fn sent(answer: Result<Invited, device::Refusal>) -> Invitations {
    match answer {
        Ok(Invited::Sent(it)) => it,
        other => panic!("not sent: {other:?}"),
    }
}

/// The key in the last mail.
async fn mailed(email: &str, count: usize) -> InvitationKey {
    let token = mails(email, count).await[0].token();
    let token = token.try_into().unwrap();
    InvitationKey::Token { token }
}

async fn look(
    device: &Device,
    key: InvitationKey,
) -> Result<inupm_protocol::Invitation, device::Refusal> {
    let InvitationKey::Token { token } = key else {
        panic!("only a token is looked at");
    };
    device.post(LOOK, &LookAt { token }).await
}

/// Signs in without a mail, for tests with many people.
async fn known(world: &World, email: &str) -> Device {
    let token = [u8::try_from(fresh() % 251).unwrap(); 32].map(|it| it ^ 0x5a);
    let mut token = token;
    token[..8].copy_from_slice(&fresh().to_be_bytes());
    let token = inupm_protocol::Secret::from_bytes(token);
    let hash = <sha2::Sha256 as sha2::Digest>::digest(token.as_bytes());
    let insert = "WITH made AS (INSERT INTO accounts (email) VALUES ($1) RETURNING id)
        INSERT INTO sessions (account_id, token_hash) SELECT id, $2 FROM made";
    let query = sqlx::query(insert).bind(email).bind(&hash[..]);
    query.execute(&world.pool).await.unwrap();
    world.device().with(&token)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_invitation_is_for_one_address(pool: PgPool) {
    logs::listen();
    let world = World::new(pool).await;
    let rani = &world.rani;
    rani.act(Command::RenameWorkspace {
        name: "Rakit evil.example".to_owned(),
    })
    .await;
    let email = address("tono");
    let list = sent(rani.invite(&asks(&[&email.to_uppercase()])).await);
    assert_eq!(list.waiting.len(), 1);
    let waiting = &list.waiting[0];
    assert_eq!((&waiting.email, waiting.by), (&email, rani.id));
    assert!(waiting.is_mailed);
    let days = waiting.expires_at.unix_millis() - waiting.sent_at.unix_millis();
    assert_eq!(days, 14 * 24 * 60 * 60 * 1000);
    assert_eq!(rani.invitations().await.unwrap(), list);
    let mail = mails(&email, 1).await.remove(0);
    assert!(mail.text.contains("Rani mengundang"));
    assert!(mail.text.contains("Rakit evil example") && !mail.text.contains("evil.example"));
    let key = mailed(&email, 1).await;
    // The token is nowhere.
    let table = world.dump(&["invitations"]).await;
    assert!(!table.contains(&mail.token()));

    // Somebody else with the link of the mail, or with the number.
    let other = known(&world, &address("maling")).await;
    let by_id = InvitationKey::Id { id: waiting.id };
    assert_eq!(look(&other, key).await, Err(NOT_THERE));
    for key in [key, by_id] {
        assert_eq!(other.join(key, "Maling").await, Err(NOT_THERE));
    }
    let decline = Decline { id: waiting.id };
    assert_eq!(other.post(DECLINE, &decline).await, Ok(Done {}));
    assert_eq!(other.session().await.unwrap().invitations.len(), 0);

    // The right one finds it after signing in, sees it, and comes in once.
    let tono = known(&world, &email).await;
    let found = tono.session().await.unwrap().invitations;
    assert_eq!(found, [look(&tono, key).await.unwrap()]);
    assert_eq!((&*found[0].by, found[0].people), ("Rani", 3));
    let (one, two) = tokio::join!(tono.join(key, " Tono "), tono.join(by_id, "Tono"));
    let member = one.unwrap();
    // `people` counts those who are in when it is asked.
    assert_eq!(two.unwrap(), member);
    assert_eq!((member.access, member.people), (Access::Member, 4));
    assert_eq!(
        world
            .number("SELECT count(*) FROM members WHERE name = 'Tono'")
            .await,
        1
    );
    assert_eq!(tono.join(key, "Lain").await.unwrap(), member);
    assert_eq!(tono.session().await.unwrap().invitations.len(), 0);
    assert_eq!(look(&tono, key).await, Err(NOT_THERE));
    assert_eq!(rani.invitations().await.unwrap().waiting.len(), 0);
    // For everyone else it stays shut.
    assert_eq!(other.join(key, "Maling").await, Err(NOT_THERE));
    let page = format!("/i/{}", mail.token());
    world.device().raw(Method::GET, &page, String::new()).await;
    let log = logs::all();
    assert!(log.contains("/i/{token}"));
    for secret in [&mail.token(), &email, "Maling"] {
        assert!(!log.contains(secret), "a log tells {secret}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn joining_shows_up_live(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let umum = rani.channel("umum").await;
    rani.say(umum, "Sebelum kamu datang").await;
    let key = rani.link_token().await;
    let (mut hers, mut his) = (rani.copy().await, budi.copy().await);
    let (mut live, mut live_too) = (rani.follow(&hers).await, budi.follow(&his).await);
    let (one, two) = (
        known(&world, &address("a")).await,
        known(&world, &address("b")).await,
    );
    // Two people with one link at once.
    let (a, b) = tokio::join!(one.join(key, "Tono"), two.join(key, "Tini"));
    let people = [one.person(&a.unwrap()), two.person(&b.unwrap())];
    let seq = people[0].copy().await.cursor;
    hers.follow_to(&mut live, seq).await;
    his.follow_to(&mut live_too, seq).await;
    hers.must_match(rani).await;
    his.must_match(budi).await;
    for person in &people {
        assert_eq!(hers.access(person.id), Some(Access::Member));
        let copy = person.copy().await;
        // The open channel with all that was said, and nothing private.
        let channel = copy.conversations().next().unwrap();
        assert_eq!((copy.conversations().count(), channel.id), (1, umum));
        assert!(channel.members.contains(&person.id));
        assert!(!channel.managers.contains(&person.id));
        let joined = copy.messages().into_iter().any(|it| {
            it.author == person.id
                && it.content
                    == MessageContent::Line {
                        line: ChatLine::Joined,
                    }
        });
        assert!(joined);
        // From here on it is one like any other.
        let mut copy = copy;
        let mut live = person.follow(&copy).await;
        let seq = rani.say_seq(umum).await;
        copy.follow_to(&mut live, seq).await;
        copy.must_match(person).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_guest_sees_one_channel(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let [umum, keuangan] = [rani.channel("umum").await, rani.channel("keuangan").await];
    let email = address("tamu");
    // Only a channel that the inviter is in, and that is open.
    rani.act(Command::SetAccess {
        member: world.budi.id,
        to: Access::Admin,
        only_if: None,
    })
    .await;
    let sari_channel = world.sari.channel("umum").await;
    for channel in [keuangan, sari_channel] {
        let asked = world.budi.invite(&asks_guest(&email, channel)).await;
        assert_eq!(asked, Ok(Invited::NoChannel));
    }
    let list = sent(rani.invite(&asks_guest(&email, keuangan)).await);
    assert_eq!(list.waiting[0].channel, Some(keuangan));
    // A manager who is not in the private channel is not told of it.
    assert_eq!(
        world.budi.invitations().await.unwrap().waiting[0].channel,
        None
    );

    let device = known(&world, &email).await;
    let key = mailed(&email, 1).await;
    let shown = look(&device, key).await.unwrap();
    assert_eq!(
        (shown.access, shown.channel.as_deref()),
        (Access::Guest, Some("keuangan"))
    );
    world
        .sql(
            "UPDATE conversations SET is_archived = true WHERE workspace_id = $1 AND id = $2",
            keuangan,
        )
        .await;
    assert_eq!(look(&device, key).await, Err(NOT_THERE));
    assert_eq!(device.join(key, "Tamu").await, Err(NOT_THERE));
    assert_eq!(device.session().await.unwrap().invitations.len(), 0);
    world
        .sql(
            "UPDATE conversations SET is_archived = false WHERE workspace_id = $1 AND id = $2",
            keuangan,
        )
        .await;

    let guest = device.person(&device.join(key, "Tamu").await.unwrap());
    let copy = guest.copy().await;
    let channels: Vec<_> = copy.conversations().map(|it| it.id).collect();
    assert_eq!(channels, [keuangan]);
    // Only the one that everyone has for themselves.
    let projects: Vec<_> = copy.projects().map(|it| it.is_private).collect();
    assert_eq!(projects, [true]);
    assert!(!copy.has(Scope::Conversation { id: umum }));
    guest.say(keuangan, "Halo").await;
    assert_eq!(
        guest.try_to(says(message_id(), umum, "Halo")).await,
        refused(UNAVAILABLE)
    );
    assert_eq!(guest.invitations().await, Err(NOT_THERE));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_managers_learn_of_invitations(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let email = address("tono");
    let mut live = dewi.follow(&dewi.copy().await).await;
    let id = sent(rani.invite(&asks(&[&email])).await).waiting[0].id;
    let key = rani.link_token().await;
    let own = rani.workspace;
    let requests = [
        (Method::GET, workspaces::invitations(own), String::new()),
        // Not even that it cannot be read is told.
        (Method::POST, workspaces::invitations(own), "{".to_owned()),
        (
            Method::POST,
            workspaces::invitations(own),
            serde_json::to_string(&asks(&["a@b.test"])).unwrap(),
        ),
        (
            Method::POST,
            workspaces::invitation_link(own),
            r#"{"to":"renew"}"#.to_owned(),
        ),
        (
            Method::POST,
            workspaces::invitation_resend(own, id),
            String::new(),
        ),
        (
            Method::POST,
            workspaces::invitation_withdraw(own, id),
            String::new(),
        ),
    ];
    let nowhere = own.to_string();
    for (method, path, body) in requests {
        let missing = path.replace(&nowhere, "2999999999");
        let hidden = dewi.device().raw(method.clone(), &path, body.clone()).await;
        assert_eq!(hidden.0, 404, "{path}");
        assert_eq!(
            dewi.device()
                .raw(method.clone(), &missing, body.clone())
                .await,
            hidden
        );
        assert_eq!(
            sari.device().raw(method.clone(), &path, body.clone()).await,
            hidden
        );
        assert_eq!(world.device().raw(method, &path, body).await.0, 401);
    }
    for path in [LOOK, JOIN, DECLINE, workspaces::WORKSPACES] {
        assert_eq!(
            world.device().post::<Done>(path, &Done {}).await,
            Err(SIGNED_OUT)
        );
    }
    // Nothing of it changed anything or reached the others.
    let list = rani.invitations().await.unwrap();
    assert_eq!((list.waiting.len(), list.waiting[0].id), (1, id));
    assert_eq!(rani.link_token().await, key);
    let seq = rani.say_seq(rani.channel("umum").await).await;
    let delivery = live.delivery().await;
    // The message, and how much of the conversation is unread.
    assert_eq!((delivery.to, delivery.records.len()), (seq, 2));
    let (_, snapshot) = dewi.get(&http::snapshot(own)).await;
    assert!(!live.heard.contains(&email) && !snapshot.contains(&email));
    assert!(!snapshot.contains('@'));

    // Lowered while the request waits for the lock.
    let held = world.hold().await;
    let invite = asks(&["late@inupm.test"]);
    let lowered = async {
        world.wait_for_blocked(1).await;
        let mut held = held;
        let update =
            "UPDATE members SET access = 'member' WHERE workspace_id = $1 AND name = 'Dewi'";
        sqlx::query(update)
            .bind(i64::from(own))
            .execute(&mut *held)
            .await
            .unwrap();
        held.commit().await.unwrap();
    };
    world
        .sql(
            "UPDATE members SET access = 'admin' WHERE workspace_id = $1 AND id = $2",
            dewi.id,
        )
        .await;
    let (asked, ()) = tokio::join!(dewi.invite(&invite), lowered);
    assert_eq!(asked, Err(NOT_THERE));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_invitation_ends(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let email = address("tono");
    let tono = known(&world, &email).await;
    let first = sent(rani.invite(&asks(&[&email])).await).waiting[0].id;
    let old = mailed(&email, 1).await;
    let resend = async |id| {
        let path = workspaces::invitation_resend(rani.workspace, id);
        rani.device().post::<Invitations>(&path, &Done {}).await
    };
    let withdraw = async |id| {
        let path = workspaces::invitation_withdraw(rani.workspace, id);
        rani.device().post::<Invitations>(&path, &Done {}).await
    };
    // Sent again: the token before is worth nothing.
    assert_eq!(resend(first).await, Err(TOO_MANY));
    world
        .run("UPDATE invitations SET sent_at = sent_at - interval '61 seconds'")
        .await;
    assert!(resend(first).await.unwrap().waiting[0].is_mailed);
    let new = mailed(&email, 2).await;
    assert_eq!(tono.join(old, "Tono").await, Err(NOT_THERE));
    look(&tono, new).await.unwrap();
    // Too old, by token and by number, until it is sent once more.
    world
        .run(
            "UPDATE invitations SET sent_at = now() - interval '15 days',
        expires_at = now() - interval '1 second'",
        )
        .await;
    for key in [new, InvitationKey::Id { id: first }] {
        assert_eq!(tono.join(key, "Tono").await, Err(NOT_THERE));
    }
    assert_eq!(tono.session().await.unwrap().invitations.len(), 0);
    assert_eq!(rani.invitations().await.unwrap().waiting.len(), 1);
    // A new one takes the place of the one that is over.
    let list = sent(rani.invite(&asks(&[&email])).await);
    assert_eq!(list.waiting.len(), 1);
    let second = list.waiting[0].id;
    assert_ne!(second, first);
    let key = mailed(&email, 3).await;
    // Withdrawn.
    assert_eq!(withdraw(second).await.unwrap().waiting.len(), 0);
    assert_eq!(tono.join(key, "Tono").await, Err(NOT_THERE));
    assert_eq!(look(&tono, key).await, Err(NOT_THERE));
    // Twice, and one that never was, look the same.
    let invented = InviteId::new(InviteId::LIMIT - 1).unwrap();
    for id in [second, invented, InviteId::new(1).unwrap()] {
        assert_eq!(withdraw(id).await.unwrap().waiting.len(), 0);
        assert_eq!(resend(id).await.unwrap().waiting.len(), 0);
    }
    assert_eq!(mailbox::count(&email).await, 3);
    // Declined.
    let third = sent(rani.invite(&asks(&[&email])).await).waiting[0].id;
    let key = InvitationKey::Id { id: third };
    for _ in 0..2 {
        assert_eq!(
            tono.post(DECLINE, &Decline { id: third }).await,
            Ok(Done {})
        );
    }
    assert_eq!(tono.join(key, "Tono").await, Err(NOT_THERE));
    assert_eq!(rani.invitations().await.unwrap().waiting.len(), 0);
    // Someone in another company cannot end it.
    let fourth = sent(rani.invite(&asks(&[&email])).await).waiting[0].id;
    let path = workspaces::invitation_withdraw(world.sari.workspace, fourth);
    world
        .sari
        .device()
        .post::<Invitations>(&path, &Done {})
        .await
        .unwrap();
    // Whoever sent it may be gone.
    rani.act(Command::SetAccess {
        member: world.dewi.id,
        to: Access::Owner,
        only_if: None,
    })
    .await;
    world
        .dewi
        .act(Command::DeactivateMember { member: rani.id })
        .await;
    let key = InvitationKey::Id { id: fourth };
    tono.join(key, "Tono").await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_link_is_on_off_and_renewed(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    assert_eq!(rani.invitations().await.unwrap().link, None);
    let first = rani.link_token().await;
    assert_eq!(rani.link_token().await, first, "on leaves it as it is");
    let shown = rani.invitations().await.unwrap().link.unwrap();
    assert!(shown.url.starts_with("https://inupm.example/i/"));
    let end = shown.url.rsplit('/').next().unwrap();
    assert!(!world.dump(&["invitation_links"]).await.contains(end));
    let tono = known(&world, &address("tono")).await;
    let it = look(&tono, first).await.unwrap();
    assert_eq!((it.id, &*it.workspace, &*it.by), (None, "Rakit", "Rani"));

    let renewed = rani.link(LinkChange::Renew).await.unwrap().link.unwrap();
    let token = workspaces::read_invitation(&renewed.url).unwrap();
    let second = InvitationKey::Token { token };
    assert_eq!(tono.join(first, "Tono").await, Err(NOT_THERE));
    look(&tono, second).await.unwrap();
    assert_eq!(rani.link(LinkChange::Off).await.unwrap().link, None);
    assert_eq!(tono.join(second, "Tono").await, Err(NOT_THERE));
    let third = rani.link_token().await;
    assert_ne!(third, second);
    world
        .run("UPDATE invitation_links SET expires_at = now() - interval '1 second'")
        .await;
    assert_eq!(tono.join(third, "Tono").await, Err(NOT_THERE));
    assert_eq!(rani.invitations().await.unwrap().link, None);
    let fourth = rani.link_token().await;

    // An invitation for the same address ends when they come through the link.
    let email = tono.session().await.unwrap().account.unwrap().email;
    sent(rani.invite(&asks(&[&email])).await);
    let member = tono.join(fourth, "Tono").await.unwrap();
    assert_eq!(rani.invitations().await.unwrap().waiting.len(), 0);
    // Someone who is in stays what they are.
    rani.act(Command::SetAccess {
        member: member.member,
        to: Access::Admin,
        only_if: None,
    })
    .await;
    assert_eq!(
        tono.join(fourth, "Tono").await.unwrap().access,
        Access::Admin
    );
    let unknown = serde_json::json!({ "to": "explode" });
    let path = workspaces::invitation_link(rani.workspace);
    let answer = rani.device().post::<Invitations>(&path, &unknown).await;
    assert_eq!(answer, Err(MALFORMED));

    // Another INUPM_SECRET: it still lets people in, but cannot be shown.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut moved = rani.clone();
    moved.move_to(listener.local_addr().unwrap());
    let secret = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    let settings = accounts(&[("INUPM_SECRET", secret)]);
    let server = inupm_server::serve(
        listener,
        world.pool.clone(),
        settings,
        world.storage(),
        std::future::pending(),
    );
    let server = tokio::spawn(server);
    assert_eq!(moved.invitations().await.unwrap().link, None);
    known(&world, &address("tini"))
        .await
        .join(fourth, "Tini")
        .await
        .unwrap();
    assert_ne!(moved.link_token().await, fourth);
    server.abort();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_comes_back_by_themselves(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let link = rani.link_token().await;
    let email = address("tono");
    let waiting = sent(rani.invite(&asks(&[&email])).await).waiting[0].id;
    let accepted = InvitationKey::Id { id: waiting };
    let tono = known(&world, &email).await;
    let member = tono.join(accepted, "Tono").await.unwrap().member;
    for id in [dewi.id, member] {
        rani.act(Command::DeactivateMember { member: id }).await;
    }
    // The link they may know ended with them, for everyone.
    let (other, _) = world.device().sign_in(&address("lain")).await;
    assert_eq!(look(&other, link).await, Err(NOT_THERE));
    let link = rani.link_token().await;
    look(&other, link).await.unwrap();
    // Neither the new link, nor the invitation they once accepted, nor another.
    for device in [&dewi.device(), &tono] {
        assert_eq!(look(device, link).await, Err(NOT_THERE));
        assert_eq!(device.join(link, "Aku").await, Err(NOT_THERE));
    }
    assert_eq!(tono.join(accepted, "Tono").await, Err(NOT_THERE));
    for email in [&dewi.email, &email] {
        let email = email.clone();
        let known = Invited::Member {
            email: email.clone(),
        };
        assert_eq!(rani.invite(&asks(&[&email])).await, Ok(known));
    }
    assert_eq!(tono.session().await.unwrap().memberships.len(), 0);
    rani.act(Command::RestoreMember { member }).await;
    assert_eq!(tono.session().await.unwrap().memberships.len(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn inviting_is_all_or_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, sari) = (&world.rani, &world.sari);
    let [new, waiting] = ["baru", "menunggu"].map(address);
    // Two managers at once: one of them is told.
    let asked = asks(&[&waiting]);
    world
        .sql(
            "UPDATE members SET access = 'admin' WHERE workspace_id = $1 AND id = $2",
            world.dewi.id,
        )
        .await;
    let (one, two) = tokio::join!(rani.invite(&asked), world.dewi.invite(&asked));
    let told = Ok(Invited::Waiting {
        email: waiting.clone(),
    });
    assert_ne!(one == told, two == told);
    assert_eq!(rani.invite(&asks(&[&new, &waiting])).await, told);
    let known = Invited::Member {
        email: world.budi.email.clone(),
    };
    assert_eq!(
        rani.invite(&asks(&[&new, &world.budi.email])).await,
        Ok(known)
    );
    assert_eq!(rani.invitations().await.unwrap().waiting.len(), 1);

    let too_many: Vec<_> = (0..=limits::INVITED_AT_ONCE)
        .map(|it| format!("a{it}@inupm.test"))
        .collect();
    let too_many: Vec<_> = too_many.iter().map(String::as_str).collect();
    let umum = rani.channel("umum").await;
    let wrong = [
        asks(&[]),
        asks(&["bukan alamat"]),
        asks(&[&new, "a@b"]),
        asks(&too_many),
        Invite {
            access: Access::Owner,
            ..asks(&[&new])
        },
        Invite {
            access: Access::Guest,
            ..asks(&[&new])
        },
        Invite {
            channel: Some(umum),
            ..asks(&[&new])
        },
    ];
    for invite in wrong {
        assert_eq!(rani.invite(&invite).await, Err(MALFORMED));
    }

    // That an address is known elsewhere or invited by others is never told.
    let told = |list: Invitations| {
        list.waiting
            .into_iter()
            .map(|it| (it.email, it.is_mailed))
            .collect::<Vec<_>>()
    };
    let answer = told(sent(sari.invite(&asks(&[&world.budi.email])).await));
    assert_eq!(answer, [(world.budi.email.clone(), true)]);
    let answer = told(sent(sari.invite(&asks(&[&waiting])).await));
    assert!(answer.contains(&(waiting.clone(), true)));

    // Above the limit of an address one is still invited, but without a mail.
    world
        .run("UPDATE daily_counts SET count = 5 WHERE kind = 'invite_address'")
        .await;
    let path = workspaces::invitation_withdraw(
        sari.workspace,
        sari.invitations().await.unwrap().waiting[0].id,
    );
    sari.device()
        .post::<Invitations>(&path, &Done {})
        .await
        .unwrap();
    let mailed = mailbox::count(&waiting).await;
    let answer = told(sent(sari.invite(&asks(&[&waiting])).await));
    assert!(answer.contains(&(waiting.clone(), false)));
    assert_eq!(mailbox::count(&waiting).await, mailed);
    // The others refuse, and then nothing is there. Now Rani has a row in each.
    sent(rani.invite(&asks(&[&address("lain")])).await);
    for kind in [
        "UPDATE daily_counts SET count = 200 WHERE kind = 'invite_workspace'",
        "UPDATE daily_counts SET count = 100 WHERE kind = 'invite_account'",
        "UPDATE daily_counts SET count = 5000 WHERE kind = 'invite_total'",
    ] {
        world.run(kind).await;
        assert_eq!(rani.invite(&asks(&[&new])).await, Err(TOO_MANY));
        world.run("UPDATE daily_counts SET count = 1").await;
    }
    assert_eq!(rani.invitations().await.unwrap().waiting.len(), 2);
    assert_eq!(mailbox::count(&new).await, 0);
    world
        .sql(
            "INSERT INTO invitations (workspace_id, email, access, invited_by, token_hash)
        SELECT $1, 'n' || nth || '@inupm.test', 'member', $2, sha256(int4send(nth))
        FROM generate_series(1, 499) AS nth",
            rani.id,
        )
        .await;
    assert_eq!(rani.invite(&asks(&[&new])).await, Err(TOO_MANY));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_invitation_counts_without_its_mail(pool: PgPool) {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let smtp = format!("smtp://{}", free.local_addr().unwrap());
    drop(free);
    let world = World::with(pool, &[("INUPM_SMTP_URL", &smtp)]).await;
    let email = address("tono");
    let list = sent(world.rani.invite(&asks(&[&email])).await);
    assert!(!list.waiting[0].is_mailed);
    let tono = known(&world, &email).await;
    let found = tono.session().await.unwrap().invitations;
    let key = InvitationKey::Id {
        id: found[0].id.unwrap(),
    };
    tono.join(key, "Tono").await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_page_of_a_link_tells_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let InvitationKey::Token { token } = world.rani.link_token().await else {
        panic!("a link has a token");
    };
    let http = world.device().http;
    let mut pages = Vec::new();
    for token in [token.reveal(), "f".repeat(64), "x".to_owned()] {
        let url = format!("http://{}/i/{token}", world.address);
        let page = http.get(url).send().await.unwrap();
        assert_eq!(page.status(), 200);
        assert_eq!(page.headers()["x-robots-tag"], "noindex");
        assert_eq!(page.headers()["referrer-policy"], "no-referrer");
        assert_eq!(page.headers()["cache-control"], "no-store");
        let policy = page.headers()["content-security-policy"].to_str().unwrap();
        assert!(policy.starts_with("default-src 'none'"));
        pages.push(page.text().await.unwrap());
    }
    assert!(!pages[0].contains("Rakit") && !pages[0].contains(&token.reveal()));
    assert!(pages.iter().all(|it| *it == pages[0]));
    // A blank name and an unknown way in.
    let tono = known(&world, &address("tono")).await;
    let key = InvitationKey::Token { token };
    assert_eq!(tono.join(key, " ").await, Err(MALFORMED));
    let unknown = serde_json::json!({ "invitation": { "by": "luck" }, "person": "Tono" });
    let answer = tono
        .post::<inupm_protocol::Membership>(JOIN, &unknown)
        .await;
    assert_eq!(answer, Err(MALFORMED));
    let join = Join {
        invitation: key,
        person: "Tono".to_owned(),
    };
    tono.post::<inupm_protocol::Membership>(JOIN, &join)
        .await
        .unwrap();
}
