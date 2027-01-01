//! Sends what GitHub would.

use hmac::{Hmac, KeyInit, Mac};
use inupm_protocol::{
    ConversationId, GithubConnected, GithubHook, GithubHooks, HookSetup, NewGithubHook,
    github::hooks,
};
use serde_json::{Value, json};
use sha2::Sha256;

use super::{Person, answer, device::Refusal};

pub const HEAD: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
pub const REPOSITORY: &str = "studioalva-dev/gudang";

impl Person {
    pub async fn hooks(&self) -> Result<Vec<GithubHook>, Refusal> {
        let list: GithubHooks = self.device().get(&hooks(self.workspace)).await?;
        Ok(list.hooks)
    }

    pub async fn try_connect(&self, channel: ConversationId) -> Result<GithubConnected, Refusal> {
        let new = NewGithubHook { channel };
        self.device().post(&hooks(self.workspace), &new).await
    }

    /// Connects a repository to the channel.
    pub async fn connect(&self, channel: ConversationId) -> GithubHook {
        let Ok(GithubConnected::Made { id, hooks }) = self.try_connect(channel).await else {
            panic!("not connected");
        };
        hooks.into_iter().find(|it| it.id == id).unwrap()
    }
}

/// Only the parts that count, and some that do not.
pub fn pushed(commits: usize, title: &str) -> Value {
    let commit =
        json!({ "id": HEAD, "message": format!("{title}\n\nIsi yang panjang"), "added": [] });
    json!({
        "ref": "refs/heads/main", "before": "0".repeat(40), "after": HEAD,
        "created": false, "deleted": false, "forced": false,
        "commits": vec![commit.clone(); commits],
        "head_commit": (commits > 0).then_some(commit),
        "repository": { "id": 1, "full_name": REPOSITORY, "private": true },
        "pusher": { "name": "sari-dev", "email": "sari@rahasia.test" },
        "sender": { "login": "sari-dev" },
    })
}

pub fn sign(secret: &str, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    let hex = mac.finalize().into_bytes();
    let hex = hex.iter().map(|it| format!("{it:02x}"));
    format!("sha256={}", hex.collect::<String>())
}

/// Anything at all, from someone without a session. Returns the status.
pub async fn send(person: &Person, url: &str, headers: &[(&str, &str)], body: String) -> u16 {
    let path = url.strip_prefix("https://inupm.example").unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut request = http.post(format!("http://{}{path}", person.address()));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    answer(request.body(body)).await.0
}

/// As GitHub does it.
pub async fn tell(person: &Person, setup: &HookSetup, event: &str, body: &Value) -> u16 {
    let body = body.to_string();
    let signature = sign(&setup.secret, &body);
    let headers = [
        ("content-type", "application/json"),
        ("x-github-event", event),
        ("x-hub-signature-256", &signature),
    ];
    send(person, &setup.url, &headers, body).await
}

pub async fn push(person: &Person, setup: &HookSetup, title: &str) -> u16 {
    tell(person, setup, "push", &pushed(1, title)).await
}
