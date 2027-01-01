//! How connections to GitHub and what was pushed go over the wire.

use inupm_protocol::{
    Audited, Capability, ChatLine, GithubConnected, GithubHook, GithubHooks, HookId, Message,
    MessageContent, WorkspaceId,
    github::{commit_page, hook_remove, hook_renew, hooks, is_commit, is_repository},
    limits::{self, clean_file_name, clean_line},
};
use serde_json::{from_value, json, to_value};

const HEAD: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

#[test]
fn a_push_is_a_line() {
    let wire = json!({
        "id": 9, "conversation": 5, "position": 3, "author": 1, "at": 1_800_000_000_000_i64,
        "content": { "type": "line", "line": { "line": "push", "push": {
            "repository": "studioalva-dev/gudang", "branch": "main", "commits": 3,
            "head": HEAD, "title": "Perbaiki cetak struk", "by": "sari-dev",
        } } },
    });
    let read: Message = from_value(wire.clone()).expect("it reads");
    let MessageContent::Line {
        line: ChatLine::Push { push },
    } = &read.content
    else {
        panic!("{read:?}");
    };
    assert_eq!(push.commits, 3);
    assert_eq!(to_value(&read).expect("JSON"), wire);
}

#[test]
fn a_connection_keeps_its_form_and_its_secret() {
    let hook = json!({
        "id": 3, "by": 1, "at": 1_800_000_000_000_i64, "channel": 5,
        "repository": "studioalva-dev/gudang", "heard_at": 1_800_000_060_000_i64,
        "setup": { "url": "https://inupm.example/v1/hooks/github/7/3/ab", "secret": "geheim" },
    });
    let list = json!({ "hooks": [hook, { "id": 2, "by": 1, "at": 0 }] });
    let read: GithubHooks = from_value(list.clone()).expect("a list");
    assert_eq!(to_value(&read).expect("JSON"), list);
    assert!(read.hooks[1].channel.is_none() && read.hooks[1].setup.is_none());
    let shown = format!("{read:?}");
    assert!(
        !shown.contains("geheim") && !shown.contains("hooks/github"),
        "{shown}"
    );

    let hook: GithubHook = from_value(hook).expect("a connection");
    let made = json!({ "result": "made", "id": 3, "hooks": [hook] });
    let read: GithubConnected = from_value(made.clone()).expect("an answer");
    assert_eq!(to_value(read).expect("JSON"), made);
    let later = from_value::<GithubConnected>(json!({ "result": "paused" }));
    assert_eq!(later.expect("it is skipped"), GithubConnected::Unknown);
}

#[test]
fn connections_have_addresses_of_their_own() {
    let workspace = WorkspaceId::new(7).expect("an ID");
    let id = HookId::new(3).expect("an ID");
    assert_eq!(hooks(workspace), "/v1/workspaces/7/hooks");
    assert_eq!(hook_renew(workspace, id), "/v1/workspaces/7/hooks/3/renew");
    assert_eq!(
        hook_remove(workspace, id),
        "/v1/workspaces/7/hooks/3/remove"
    );
}

/// An older one knows `apps`, and would show what it only simulates.
#[test]
fn an_older_application_does_not_know_the_capability() {
    let name = to_value(Capability::Apps).expect("a name");
    assert_eq!(name, json!("connected_apps"));
    assert_eq!(Capability::STEP_11, [Capability::Apps]);
    let gone = json!({ "what": "github_removed" });
    let read: Audited = from_value(gone.clone()).expect("an entry");
    assert_eq!(read, Audited::GithubRemoved { channel: None });
    assert_eq!(to_value(read).expect("JSON"), gone);
}

/// People click on it, so nothing in it may lead elsewhere.
#[test]
fn only_a_commit_at_github_has_a_page() {
    let page = commit_page("studioalva-dev/gudang.web", HEAD);
    let expected = format!("https://github.com/studioalva-dev/gudang.web/commit/{HEAD}");
    assert_eq!(page, Some(expected));
    for name in [
        "",
        "gudang",
        "/gudang",
        "a/",
        "a/b/c",
        "a/..",
        "../b",
        "a/b?c",
        "a/b#c",
        "a b/c",
        "a@b/c",
        "a/b\\c",
        "a/%2e%2e",
        "\u{430}/b",
    ] {
        assert!(!is_repository(name), "{name}");
        assert_eq!(commit_page(name, HEAD), None);
    }
    assert!(!is_repository(&format!(
        "a/{}",
        "b".repeat(limits::REPOSITORY)
    )));
    assert!(is_commit(&"0f".repeat(32)));
    for hash in ["", "a1b2c3d", &HEAD[1..], &format!("{}/", &HEAD[1..])] {
        assert!(!is_commit(hash), "{hash}");
    }
}

#[test]
fn words_from_outside_become_one_plain_line() {
    assert_eq!(clean_line("  a\tb\n\u{202e}c\u{7}  ", 10), "a b c");
    assert_eq!(clean_line("\u{e9}\u{e9}\u{e9}", 2), "\u{e9}\u{e9}");
    assert_eq!(clean_file_name("C:\\x\\a\u{202e}b\u{7}.txt"), "ab.txt");
}
