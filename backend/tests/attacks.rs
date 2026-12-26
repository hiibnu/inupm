//! What someone tries who wants in, or wants others out.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{NOT_THERE, TOO_MANY},
    google::{CLIENT, CLIENT_SECRET, Google},
    mailbox::{self, address},
    *,
};
use inupm_protocol::{
    Access, Command, GoogleStart, GoogleStarted, InvitationKey, Invitations, Invite, Invited,
    Language, LinkChange, ReturnTag, Secret, sign_in, workspaces,
};
use inupm_server::MIGRATOR;
use serde_json::{Value, json};
use sqlx::PgPool;

/// The same mailbox under another address.
fn tagged(email: &str, tag: usize) -> String {
    email.replace('@', &format!("+{tag}@"))
}

fn asks(emails: Vec<String>) -> Invite {
    Invite {
        emails,
        access: Access::Member,
        channel: None,
        language: Language::Id,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn another_spelling_does_not_fill_a_mailbox(pool: PgPool) {
    let world = World::with(pool, &[("INUPM_BEHIND_PROXY", "true")]).await;
    let mut device = world.device();
    let email = address("dewi");
    let mut sent = 0;
    for nth in 0..18 {
        device.forwarded = Some(format!("192.0.2.{}", nth / 6));
        match device.ask_code(&tagged(&email, nth), None).await {
            Ok(_) => sent += 1,
            Err(error) => assert_eq!(error, TOO_MANY),
        }
    }
    assert_eq!(sent, 15);

    let email = address("tono");
    let invite = asks((0..8).map(|nth| tagged(&email, nth)).collect());
    let Ok(Invited::Sent(list)) = world.rani.invite(&invite).await else {
        panic!("not sent");
    };
    assert_eq!(list.waiting.len(), 8);
    assert_eq!(list.waiting.iter().filter(|it| it.is_mailed).count(), 5);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_whole_network_is_not_many_callers(pool: PgPool) {
    let google = Google::start().await;
    let [auth, token] = google.urls();
    let values = [
        ("INUPM_BEHIND_PROXY", "true"),
        ("GOOGLE_CLIENT_ID", CLIENT),
        ("GOOGLE_CLIENT_SECRET", CLIENT_SECRET),
        ("GOOGLE_AUTH_URL", &auth),
        ("GOOGLE_TOKEN_URL", &token),
    ];
    let world = World::with(pool, &values).await;
    let from = |network: usize, home: usize| Device {
        forwarded: Some(format!("2001:db8:{network}:{home}::1")),
        ..world.device()
    };
    // One of them cannot keep the owner of an address out alone.
    let email = address("dewi");
    for home in 0..6 {
        from(1, home).ask_code(&email, None).await.unwrap();
    }
    assert_eq!(from(1, 6).ask_code(&email, None).await, Err(TOO_MANY));
    from(2, 0).ask_code(&email, None).await.unwrap();

    // Nor use up what there is for all.
    let start = GoogleStart {
        port: 50_123,
        tag: ReturnTag::from_bytes([3; 16]),
        verifier: Secret::from_bytes([1; 32]),
    };
    let ask = async |device: Device| {
        let asked = device.post::<GoogleStarted>(sign_in::GOOGLE, &start).await;
        asked.map(|_| ())
    };
    assert_eq!(ask(from(1, 0)).await, Ok(()));
    let full = "UPDATE daily_counts SET count = 600 WHERE kind IN ('code_ip', 'google_ip')";
    world.run(full).await;
    let new = from(1, 7).ask_code(&address("budi"), None).await;
    assert_eq!(new, Err(TOO_MANY));
    assert_eq!(ask(from(1, 7)).await, Err(TOO_MANY));
    from(3, 0).ask_code(&address("budi"), None).await.unwrap();
    assert_eq!(ask(from(3, 0)).await, Ok(()));
}

/// Google keeps `email_verified` for an address whose mailbox it does not run,
/// long after somebody else got that mailbox.
#[sqlx::test(migrator = "MIGRATOR")]
async fn who_had_an_address_once_gets_nothing_with_it(pool: PgPool) {
    let google = Google::start().await;
    let [auth, token] = google.urls();
    let values = [
        ("GOOGLE_CLIENT_ID", CLIENT),
        ("GOOGLE_CLIENT_SECRET", CLIENT_SECRET),
        ("GOOGLE_AUTH_URL", &auth),
        ("GOOGLE_TOKEN_URL", &token),
    ];
    let world = World::with(pool, &values).await;
    let device = world.device();
    let come = async |sub: &str, email: &str, host: Value| {
        let start = GoogleStart {
            port: 50_123,
            tag: ReturnTag::from_bytes([3; 16]),
            verifier: Secret::from_bytes([1; 32]),
        };
        let started = device.post::<GoogleStarted>(sign_in::GOOGLE, &start).await;
        let (state, code) = google.choose(&started.unwrap().url, |it| {
            it["sub"] = json!(sub);
            it["email"] = json!(email);
            it["hd"] = host;
        });
        let url = format!(
            "http://{}/v1/google/callback?state={state}&code={code}",
            world.address
        );
        let answer = device.http.get(url).send().await.unwrap();
        let place = answer.headers()["location"].to_str().unwrap().to_owned();
        place.split_once('?').unwrap().1.starts_with("code=")
    };
    let accounts = "SELECT count(*) FROM accounts";
    let before = world.number(accounts).await;
    for host in [Value::Null, json!("")] {
        assert!(!come("1", &world.rani.email, host.clone()).await);
        assert!(!come("1", &address("baru"), host).await);
    }
    assert_eq!(world.number(accounts).await, before);
    let linked = "SELECT count(*) FROM accounts WHERE google_sub IS NOT NULL";
    assert_eq!(world.number(linked).await, 0);
    // A company at Google, and from then on the person, whatever the address.
    assert!(come("2", &world.rani.email, json!("inupm.test")).await);
    assert!(come("2", &address("baru"), Value::Null).await);
    assert_eq!(world.number(accounts).await, before);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn who_is_out_does_not_know_a_way_in(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let set = |member, to| Command::SetAccess {
        member,
        to,
        only_if: None,
    };
    rani.act(set(dewi.id, Access::Admin)).await;
    // The second address of someone who saw the link.
    let (other, _) = world.device().sign_in(&address("lain")).await;

    let link = dewi.link_token().await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    assert_eq!(other.join(link, "Aku").await, Err(NOT_THERE));
    assert_eq!(rani.invitations().await.unwrap().link, None);

    let link = dewi.link_token().await;
    rani.act(set(dewi.id, Access::Guest)).await;
    assert_eq!(other.join(link, "Aku").await, Err(NOT_THERE));
    // Whoever never saw it is no reason to end it.
    let link = rani.link_token().await;
    rani.act(set(dewi.id, Access::Member)).await;
    assert_eq!(rani.link_token().await, link);
    other.join(link, "Lain").await.unwrap();
}

/// All of them passed the door before the lock was theirs.
#[sqlx::test(migrator = "MIGRATOR")]
async fn whatever_waited_is_decided_again(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let admin = Command::SetAccess {
        member: dewi.id,
        to: Access::Admin,
        only_if: None,
    };
    rani.act(admin).await;
    let (tono_email, joko_email) = (address("tono"), address("joko"));
    let (tono, _) = world.device().sign_in(&tono_email).await;
    let (joko, _) = world.device().sign_in(&joko_email).await;
    let Ok(Invited::Sent(list)) = rani.invite(&asks(vec![tono_email])).await else {
        panic!("not sent");
    };
    let id = list.waiting[0].id;
    let link = rani.link_token().await;

    // One after the other, in the order in which they wait.
    let lock = world.hold().await;
    let path = workspaces::invitation_withdraw(rani.workspace, id);
    let manager = rani.device();
    let withdrawn =
        tokio::spawn(async move { manager.post::<Invitations>(&path, &json!({})).await });
    world.wait_for_blocked(1).await;
    let joined = tokio::spawn(async move { tono.join(InvitationKey::Id { id }, "Tono").await });
    world.wait_for_blocked(2).await;
    lock.commit().await.unwrap();
    withdrawn.await.unwrap().unwrap();
    assert_eq!(joined.await.unwrap(), Err(NOT_THERE));

    let lock = world.hold().await;
    let manager = rani.clone();
    let renewed = tokio::spawn(async move { manager.link(LinkChange::Renew).await });
    world.wait_for_blocked(1).await;
    let joined = tokio::spawn(async move { joko.join(link, "Joko").await });
    world.wait_for_blocked(2).await;
    lock.commit().await.unwrap();
    renewed.await.unwrap().unwrap();
    assert_eq!(joined.await.unwrap(), Err(NOT_THERE));

    let lock = world.hold().await;
    let (manager, member) = (rani.clone(), dewi.id);
    let lowered = tokio::spawn(async move {
        let to = Access::Member;
        let only_if = None;
        manager
            .act(Command::SetAccess {
                member,
                to,
                only_if,
            })
            .await
    });
    world.wait_for_blocked(1).await;
    let (dewi, email) = (dewi.clone(), address("budi"));
    let theirs = email.clone();
    let invited = tokio::spawn(async move { dewi.invite(&asks(vec![theirs])).await });
    world.wait_for_blocked(2).await;
    lock.commit().await.unwrap();
    lowered.await.unwrap();
    assert_eq!(invited.await.unwrap(), Err(NOT_THERE));
    assert_eq!(mailbox::count(&email).await, 0);
}
