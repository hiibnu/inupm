//! What GitHub sends, read without believing more of it than is needed.

use inupm_protocol::{
    Push,
    github::{is_commit, is_repository},
    limits,
};
use serde::{Deserialize, de::DeserializeOwned};

use crate::api::Refused;

/// What a request of GitHub is about.
#[derive(Debug, PartialEq, Eq)]
pub enum Told {
    /// The webhook works. Nothing if it is not about one repository.
    Ping(Option<String>),
    Push(Push),
    /// Nothing that anyone here waits for.
    Other,
}

#[derive(Deserialize)]
struct Ping {
    repository: Option<Repository>,
}

#[derive(Deserialize)]
struct Pushed {
    #[serde(rename = "ref")]
    to: String,
    deleted: bool,
    /// At most 2048 of them.
    commits: Vec<Counted>,
    head_commit: Option<Commit>,
    repository: Repository,
    pusher: Pusher,
    sender: Option<Sender>,
}

#[derive(Deserialize)]
struct Counted {}

#[derive(Deserialize)]
struct Commit {
    id: String,
    message: String,
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Deserialize)]
struct Pusher {
    name: String,
}

#[derive(Deserialize)]
struct Sender {
    login: String,
}

/// `event` is the header `X-GitHub-Event`.
pub fn read(event: &str, body: &[u8]) -> Result<Told, Refused> {
    match event {
        "ping" => {
            let repository = parse::<Ping>(body)?.repository.map(named).transpose()?;
            Ok(Told::Ping(repository))
        }
        "push" => pushed(parse(body)?),
        _ => Ok(Told::Other),
    }
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Refused> {
    serde_json::from_slice(body).map_err(|_| Refused::MALFORMED)
}

fn named(repository: Repository) -> Result<String, Refused> {
    let name = repository.full_name;
    let name = is_repository(&name).then_some(name);
    name.ok_or(Refused::MALFORMED)
}

fn pushed(it: Pushed) -> Result<Told, Refused> {
    let (Some(branch), Some(head)) = (it.to.strip_prefix("refs/heads/"), it.head_commit) else {
        return Ok(Told::Other);
    };
    if it.deleted || it.commits.is_empty() {
        return Ok(Told::Other);
    }
    if !is_commit(&head.id) {
        return Err(Refused::MALFORMED);
    }
    let by = it.sender.map_or(it.pusher.name, |it| it.login);
    let first = head.message.trim_start().lines().next().unwrap_or_default();
    let push = Push {
        repository: named(it.repository)?,
        branch: limits::clean_line(branch, limits::BRANCH),
        commits: u32::try_from(it.commits.len())?,
        head: head.id,
        title: limits::clean_line(first, limits::COMMIT_TITLE),
        by: limits::clean_line(&by, limits::GITHUB_NAME),
    };
    if push.branch.is_empty() || push.by.is_empty() {
        return Err(Refused::MALFORMED);
    }
    Ok(Told::Push(push))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const HEAD: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

    fn payload() -> Value {
        json!({
            "ref": "refs/heads/main", "before": "0", "after": HEAD,
            "created": false, "deleted": false, "forced": false,
            "commits": [{ "id": "1" }, { "id": HEAD, "added": ["a.rs"] }],
            "head_commit": { "id": HEAD, "message": "Perbaiki cetak struk\n\nTutup #4" },
            "repository": { "id": 1, "full_name": "studioalva-dev/gudang" },
            "pusher": { "name": "sari" }, "sender": { "login": "sari-dev" },
        })
    }

    fn told(payload: &Value) -> Result<Told, Refused> {
        read("push", payload.to_string().as_bytes())
    }

    fn push(payload: &Value) -> Push {
        match told(payload) {
            Ok(Told::Push(push)) => push,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_push_says_who_and_what() {
        let expected = Push {
            repository: "studioalva-dev/gudang".into(),
            branch: "main".into(),
            commits: 2,
            head: HEAD.into(),
            title: "Perbaiki cetak struk".into(),
            by: "sari-dev".into(),
        };
        assert_eq!(push(&payload()), expected);
        let mut nobody = payload();
        nobody["sender"] = Value::Null;
        assert_eq!(push(&nobody).by, "sari");
    }

    #[test]
    fn what_brings_no_commits_is_no_push() {
        for (field, value) in [
            ("ref", json!("refs/tags/v1")),
            ("deleted", json!(true)),
            ("commits", json!([])),
            ("head_commit", Value::Null),
        ] {
            let mut payload = payload();
            payload[field] = value;
            assert_eq!(told(&payload).unwrap(), Told::Other, "{field}");
        }
        assert_eq!(read("issues", b"{}").unwrap(), Told::Other);
    }

    #[test]
    fn words_from_outside_stay_plain_and_short() {
        let mut payload = payload();
        payload["ref"] = json!("refs/heads/fitur/\u{202e}terbalik");
        payload["head_commit"]["message"] =
            json!(format!("\n  a\tb\u{7}\u{2066}{}", "x".repeat(900)));
        payload["sender"]["login"] = json!("s".repeat(900));
        let push = push(&payload);
        assert_eq!(push.branch, "fitur/terbalik");
        assert!(push.title.starts_with("a bxxx"), "{}", push.title);
        assert_eq!(push.title.chars().count(), limits::COMMIT_TITLE);
        assert_eq!(push.by.len(), limits::GITHUB_NAME);
        payload["head_commit"]["message"] = json!("");
        assert_eq!(super::tests::push(&payload).title, "");
    }

    #[test]
    fn what_is_no_repository_or_commit_is_malformed() {
        for (field, part, value) in [
            ("repository", "full_name", "gudang"),
            ("repository", "full_name", "../gudang"),
            ("repository", "full_name", "a/b/c"),
            ("repository", "full_name", "a/b?c"),
            ("head_commit", "id", "a1b2c3d"),
            (
                "head_commit",
                "id",
                "g1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
            ),
        ] {
            let mut payload = payload();
            payload[field][part] = json!(value);
            assert!(
                matches!(told(&payload), Err(Refused::Malformed(_))),
                "{value}"
            );
        }
        assert!(matches!(read("push", b"{"), Err(Refused::Malformed(_))));
    }

    #[test]
    fn a_ping_may_name_its_repository() {
        let named = json!({ "zen": "Keep it logically awesome.", "hook_id": 1,
            "repository": { "full_name": "studioalva-dev/gudang" } });
        let told = read("ping", named.to_string().as_bytes()).unwrap();
        assert_eq!(told, Told::Ping(Some("studioalva-dev/gudang".into())));
        assert_eq!(read("ping", b"{\"zen\":\"x\"}").unwrap(), Told::Ping(None));
    }
}
