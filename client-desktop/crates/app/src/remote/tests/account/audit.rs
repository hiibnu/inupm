//! What people did to run a workspace, which only managers can ask for.

use super::*;
use crate::members::Side;

const NEWEST: &str = "/v1/workspaces/2147483655/audit";
const OLDER: &str = "/v1/workspaces/2147483655/audit?before=8";

fn asked(server: &FakeServer, path: &str) -> usize {
    server.world().count(&format!("GET {path}"))
}

fn entry(id: u64, what: &serde_json::Value) -> serde_json::Value {
    json!({ "id": id, "by": 1, "at": 1_798_260_612_846_u64, "what": what })
}

fn page(entries: &[serde_json::Value], has_older: bool) -> serde_json::Value {
    json!({ "entries": entries, "has_older": has_older })
}

#[gpui_kit::test]
async fn managers_read_what_happened_page_by_page(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("audit"), FakeServer::start());
    offices(&mut server.world());
    {
        let mut world = server.world();
        (world.has_audit, world.is_talking) = (true, true);
    }
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();

    let failed = json!({ "error": "internal" });
    let made = json!({ "what": "rule_made", "rule": 5, "name": "Kabar stok" });
    let hidden = json!({ "what": "rule_deleted", "rule": 6 });
    let created = json!({ "what": "created" });
    let first = page(&[entry(9, &made), entry(8, &hidden)], true);
    server.world().plan(&format!("GET {NEWEST}"), 500, failed);
    let shell = run.shell.clone();
    let show = |run: &mut Run, side| {
        run.act(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_members(side, window, cx));
        });
    };
    show(&mut run, Side::Audit);
    run.until("it says that it failed", |run| {
        run.is_shown("audit-problem")
    });
    server
        .world()
        .plan(&format!("GET {NEWEST}"), 200, first.clone());
    run.click("audit-again");
    run.until("the newest", |run| run.is_shown(("audit-entry", 1_usize)));
    assert!(!run.is_shown("audit-problem"));
    assert!(
        run.label(("audit-entry", 0_usize)).contains("Kabar stok"),
        "{}",
        run.label(("audit-entry", 0_usize))
    );
    // The place of this one is closed to whoever reads.
    let private = text("member.private_rule");
    assert!(run.label(("audit-entry", 1_usize)).contains(&*private));

    let last = page(&[entry(1, &created)], false);
    server.world().plan(&format!("GET {OLDER}"), 200, last);
    run.click("older-audit");

    run.until("older ones", |run| run.is_shown(("audit-entry", 2_usize)));
    assert!(!run.is_shown("older-audit"));
    run.linger();
    assert_eq!(asked(&server, NEWEST), 2, "nothing asks by itself");

    // One's own change is there soon.
    let link = json!({ "what": "link", "is_on": true });
    let newer = page(
        &[entry(10, &link), entry(9, &made), entry(8, &hidden)],
        true,
    );
    server.world().plan(&format!("GET {NEWEST}"), 200, newer);
    let to = inupm_protocol::LinkChange::On;
    run.remote(|remote, cx| remote.change_link(to, cx)).detach();
    run.until_later("the new one", |run| run.is_shown(("audit-entry", 3_usize)));
    assert_eq!(run.data(|data| data.audit().count()), 4);

    // Nobody asks for what is not on screen, and nobody who is no manager.
    show(&mut run, Side::People);
    let before = asked(&server, NEWEST);
    run.pass(Duration::from_mins(2));
    run.linger();
    assert_eq!(asked(&server, NEWEST), before);
    show(&mut run, Side::Audit);
    run.until("it asks again", |_| asked(&server, NEWEST) > before);

    // The same on another page.
    run.linger();
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_settings(None, window, cx));
    });
    assert!(!run.is_shown("audit"));
    let before = asked(&server, NEWEST);
    run.pass(Duration::from_mins(2));
    run.linger();
    assert_eq!(asked(&server, NEWEST), before, "nobody reads it");
    show(&mut run, Side::Audit);
    run.until("it is new again", |_| asked(&server, NEWEST) > before);
    let member = json!({ "command": "set_access", "member": 1, "to": "member" });
    _ = server.world().obey(RAKIT, 1, &member);
    run.until("the page goes", |run| !run.is_shown("audit"));
    assert!(!run.is_shown("members-audit"));
    assert_eq!(run.data(|data| data.audit().count()), 0);
}
