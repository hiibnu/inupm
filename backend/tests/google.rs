//! Signing in with a Google that runs in the test.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{MALFORMED, NOT_THERE, TOO_MANY},
    google::{CLIENT, CLIENT_SECRET, Google},
    mailbox::address,
    *,
};
use inupm_protocol::{
    GoogleFinish, GoogleOutcome, GoogleStart, GoogleStarted, ReturnTag, Secret, SignedIn, Ways,
    sign_in,
};
use inupm_server::MIGRATOR;
use serde_json::{Value, json};
use sqlx::PgPool;

const PORT: u16 = 50_123;
const TAG: ReturnTag = ReturnTag::from_bytes([3; 16]);

struct Scene {
    world: World,
    google: Google,
    device: Device,
}

impl Scene {
    async fn new(pool: PgPool) -> Self {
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
        Self {
            world,
            google,
            device,
        }
    }

    async fn start(&self, verifier: Secret) -> String {
        let start = GoogleStart {
            port: PORT,
            tag: TAG,
            verifier,
        };
        let started = self.device.post(sign_in::GOOGLE, &start).await;
        let GoogleStarted { url } = started.unwrap();
        url
    }

    /// What the browser is told on the way back: the status, and where to go.
    async fn come_back(&self, query: &str) -> (u16, Option<String>) {
        let url = format!("http://{}/v1/google/callback?{query}", self.device.address);
        // A browser sends none of our headers.
        let answer = self.device.http.get(url).send().await.unwrap();
        assert_eq!(answer.headers()["cache-control"], "no-store");
        assert_eq!(answer.headers()["referrer-policy"], "no-referrer");
        let place = answer.headers().get("location");
        let place = place.map(|it| it.to_str().unwrap().to_owned());
        (answer.status().as_u16(), place)
    }

    /// What the application hears on its port, after someone chose an account.
    async fn choose(&self, verifier: Secret, change: impl FnOnce(&mut Value)) -> String {
        let url = self.start(verifier).await;
        let (state, code) = self.google.choose(&url, change);
        let (status, place) = self.come_back(&format!("state={state}&code={code}")).await;
        assert_eq!(status, 302);
        heard(&place.unwrap())
    }

    async fn finish(&self, code: Secret, verifier: Secret) -> GoogleOutcome {
        let finish = GoogleFinish { code, verifier };
        let done = self.device.post(sign_in::GOOGLE_FINISH, &finish).await;
        done.unwrap()
    }

    /// The whole way of someone whom Google knows like this.
    async fn sign_in(&self, sub: &str, email: &str) -> Option<SignedIn> {
        let verifier = Secret::from_bytes([1; 32]);
        let told = self.choose(verifier, |it| {
            it["sub"] = json!(sub);
            it["email"] = json!(email);
            it["name"] = json!(" Dewi  Lestari ");
        });
        let code = one_time_code(&told.await)?;
        match self.finish(code, verifier).await {
            GoogleOutcome::SignedIn(it) => Some(it),
            GoogleOutcome::Failed => None,
        }
    }
}

/// The query, on the very port and path of the application.
fn heard(place: &str) -> String {
    let expected = format!("http://127.0.0.1:{PORT}{}?", sign_in::google_return(TAG));
    place.strip_prefix(&expected).expect(place).to_owned()
}

fn one_time_code(told: &str) -> Option<Secret> {
    told.strip_prefix("code=")?.to_owned().try_into().ok()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn google_opens_one_session(pool: PgPool) {
    logs::listen();
    let scene = Scene::new(pool).await;
    let ways = scene.device.get(sign_in::WAYS).await;
    assert_eq!(ways, Ok(Ways { google: true }));
    let email = address("dewi");
    let verifier = Secret::from_bytes([1; 32]);
    let url = scene.start(verifier).await;
    let (state, code) = scene.google.choose(&url, |it| it["email"] = json!(email));
    // What the browser sees is not in the table.
    let table = scene.world.dump(&["google_attempts"]).await;
    for part in url.split(['=', '&']).filter(|it| it.len() > 40) {
        assert!(!table.contains(part));
    }
    assert!(!table.contains(&verifier.reveal()));

    // Twice at once: one of them is lost.
    let query = format!("state={state}&code={code}");
    let (one, two) = tokio::join!(scene.come_back(&query), scene.come_back(&query));
    let (good, other) = if one.0 == 302 { (one, two) } else { (two, one) };
    assert_eq!(other, (400, None));
    let once = one_time_code(&heard(&good.1.unwrap())).unwrap();

    // Someone who read the code out of the browser has no verifier, and does
    // not use it up either.
    let thief = scene.finish(once, Secret::from_bytes([2; 32])).await;
    assert_eq!(thief, GoogleOutcome::Failed);
    let (one, two) = tokio::join!(scene.finish(once, verifier), scene.finish(once, verifier));
    let (right, other) = match one {
        GoogleOutcome::SignedIn(_) => (one, two),
        GoogleOutcome::Failed => (two, one),
    };
    assert_eq!(other, GoogleOutcome::Failed);
    let GoogleOutcome::SignedIn(it) = right else {
        panic!("nobody is in");
    };
    let session = scene.device.with(&it.token).session().await.unwrap();
    assert_eq!(session, it.session);
    assert_eq!(session.account.unwrap().email, email);
    assert_eq!(scene.world.number("SELECT count(*) FROM sessions").await, 5);
    let log = logs::all();
    assert!(log.contains("/v1/google/callback"));
    let secrets = [verifier, once, it.token].map(|it| it.reveal());
    for secret in secrets.iter().chain([&state, &code, &email]) {
        assert!(!log.contains(secret), "a log tells {secret}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_state_counts_once_and_not_for_long(pool: PgPool) {
    let scene = Scene::new(pool).await;
    let lost = (400, None);
    let invented = "f".repeat(64);
    for query in [
        "",
        "code=x",
        "state=x&code=x",
        &format!("state={invented}&code=x"),
    ] {
        assert_eq!(scene.come_back(query).await, lost, "{query}");
    }
    let verifier = Secret::from_bytes([1; 32]);
    let url = scene.start(verifier).await;
    let (state, code) = scene.google.choose(&url, |_| {});
    // They thought better of it, and that was the answer.
    let (_, place) = scene
        .come_back(&format!("state={state}&error=access_denied"))
        .await;
    assert_eq!(heard(&place.unwrap()), "problem=cancelled");
    let late = scene.come_back(&format!("state={state}&code={code}")).await;
    assert_eq!(late, lost);

    let url = scene.start(verifier).await;
    let (state, _) = scene.google.choose(&url, |_| {});
    let (_, place) = scene
        .come_back(&format!("state={state}&error=server_error"))
        .await;
    assert_eq!(heard(&place.unwrap()), "problem=failed");
    // A code that Google does not know, as from another attempt.
    let url = scene.start(verifier).await;
    let (state, _) = scene.google.choose(&url, |_| {});
    let (_, foreign) = scene.google.choose(&scene.start(verifier).await, |_| {});
    let (_, place) = scene
        .come_back(&format!("state={state}&code={foreign}"))
        .await;
    assert_eq!(heard(&place.unwrap()), "problem=failed");

    let url = scene.start(verifier).await;
    let (state, code) = scene.google.choose(&url, |_| {});
    let over = "UPDATE google_attempts SET expires_at = now() - interval '1 second'";
    scene.world.run(over).await;
    let late = scene.come_back(&format!("state={state}&code={code}")).await;
    assert_eq!(late, lost);

    // The one-time code has a minute.
    let told = scene
        .choose(verifier, |it| it["email"] = json!(address("dewi")))
        .await;
    let code = one_time_code(&told).unwrap();
    let over = "UPDATE google_attempts SET answered_at = answered_at - interval '61 seconds'
        WHERE account_id IS NOT NULL";
    scene.world.run(over).await;
    assert_eq!(scene.finish(code, verifier).await, GoogleOutcome::Failed);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_a_token_of_google_for_us_and_now_counts(pool: PgPool) {
    let scene = Scene::new(pool).await;
    let email = address("dewi");
    let accounts = "SELECT count(*) FROM accounts";
    let before = scene.world.number(accounts).await;
    let wrong: [(&str, Value); 14] = [
        ("iss", json!("https://accounts.evil.example")),
        ("aud", json!("someone-else")),
        ("aud", json!([CLIENT, "someone-else"])),
        ("aud", json!([])),
        ("exp", json!(1_700_000_000)),
        ("nonce", json!("x")),
        ("nonce", Value::Null),
        ("sub", json!("")),
        ("sub", json!("1".repeat(256))),
        ("email_verified", json!(false)),
        ("email_verified", Value::Null),
        ("email", Value::Null),
        ("email", json!("dewi@localhost")),
        ("email", json!("d\u{0435}wi@inupm.test")),
    ];
    for (name, value) in wrong {
        let told = scene.choose(Secret::from_bytes([1; 32]), |it| {
            it["email"] = json!(email);
            it[name] = value.clone();
        });
        assert_eq!(told.await, "problem=failed", "{name} {value}");
    }
    assert_eq!(scene.world.number(accounts).await, before);
    // The other forms that Google itself uses.
    let told = scene.choose(Secret::from_bytes([1; 32]), |it| {
        it["email"] = json!(email);
        it["iss"] = json!("accounts.google.com");
        it["aud"] = json!([CLIENT]);
    });
    assert!(told.await.starts_with("code="));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_account_belongs_to_one_person_at_google(pool: PgPool) {
    let scene = Scene::new(pool).await;
    let (email, newer) = (address("dewi"), address("dewi"));
    let account = |it: Option<SignedIn>| it.unwrap().session.account.unwrap();
    // First with a code, then with Google: the same account.
    let (_, by_code) = scene.device.sign_in(&email).await;
    assert_eq!(by_code.session.account.unwrap().name, None);
    let accounts = "SELECT count(*) FROM accounts";
    assert_eq!(scene.world.number(accounts).await, 5);
    let found = account(scene.sign_in("100", &email).await);
    assert_eq!(found.email, email);
    assert_eq!(found.name.as_deref(), Some("Dewi Lestari"));
    // Another address at Google later: still the same account and address.
    assert_eq!(account(scene.sign_in("100", &newer).await).email, email);
    assert_eq!(scene.world.number(accounts).await, 5);
    // Someone else with the address of an account that has a person already.
    assert!(scene.sign_in("200", &email).await.is_none());
    let subs = "SELECT count(*) FROM accounts WHERE google_sub = '100'";
    assert_eq!(scene.world.number(subs).await, 1);
    // The address that nobody has here is a new account.
    assert_eq!(account(scene.sign_in("200", &newer).await).email, newer);

    // An address that Google does not vouch for never finds an account.
    let told = scene.choose(Secret::from_bytes([1; 32]), |it| {
        it["sub"] = json!("300");
        it["email"] = json!(scene.world.rani.email);
        it["email_verified"] = json!(false);
    });
    assert_eq!(told.await, "problem=failed");
    // Someone new who arrives twice at once is one account.
    let both = address("budi");
    let (one, two) = tokio::join!(scene.sign_in("400", &both), scene.sign_in("400", &both));
    assert_eq!(account(one), account(two));
    assert_eq!(scene.world.number(accounts).await, 7);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn google_is_asked_only_as_far_as_allowed(pool: PgPool) {
    let scene = Scene::new(pool).await;
    let start = |port| GoogleStart {
        port,
        tag: TAG,
        verifier: Secret::from_bytes([1; 32]),
    };
    let ask = async |it: &GoogleStart| {
        let asked = scene.device.post::<GoogleStarted>(sign_in::GOOGLE, it);
        asked.await.map(|_| ())
    };
    assert_eq!(ask(&start(80)).await, Err(MALFORMED));
    // An address in the place of a tag.
    let evil = json!({ "port": PORT, "tag": "//evil.example", "verifier": "1".repeat(64) });
    let evil = scene.device.post::<GoogleStarted>(sign_in::GOOGLE, &evil);
    assert_eq!(evil.await.unwrap_err(), MALFORMED);
    assert_eq!(ask(&start(PORT)).await, Ok(()));
    let full = "UPDATE daily_counts SET count = 60 WHERE kind = 'google_ip'";
    scene.world.run(full).await;
    assert_eq!(ask(&start(PORT)).await, Err(TOO_MANY));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn without_a_client_there_is_no_google(pool: PgPool) {
    let world = World::new(pool).await;
    let device = world.device();
    let start = GoogleStart {
        port: PORT,
        tag: TAG,
        verifier: Secret::from_bytes([1; 32]),
    };
    let asked = device.post::<GoogleStarted>(sign_in::GOOGLE, &start);
    assert_eq!(asked.await, Err(NOT_THERE));
    let state = "f".repeat(64);
    let url = format!("http://{}/v1/google/callback?state={state}", world.address);
    assert_eq!(device.http.get(url).send().await.unwrap().status(), 400);
}
