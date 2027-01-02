//! What people say from time to time about how a project goes.

use inupm_domain::{ProjectId, Scope};
use inupm_tasks::Layout;

use super::*;
use crate::remote::tests::server::updates::{Log, PROJECT};

const UPDATES: &str = "/v1/workspaces/2147483655/projects/9/updates";
const NOTE: &str = "Rak rahasia sudah terpasang";

async fn sit_down<'a>(
    cx: &'a mut TestAppContext,
    folder: &Folder,
    server: &FakeServer,
    who: &str,
) -> Run<'a> {
    offices(&mut server.world());
    _ = server.world().updates.get_or_insert_default();
    let mut run = Run::open(cx, folder, server).await;
    if who == RANI {
        run.choose(RANI, RAKIT);
    } else {
        run.prove(who);
        if run.is_shown(("open-workspace", RAKIT)) {
            run.enter(RAKIT);
        }
        run.arrive(RAKIT);
    }
    run.live();
    let shell = run.shell.clone();
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_tasks(Scope::Project(ProjectId(PROJECT)), window, cx);
            let tasks = shell.tasks().expect("a page").clone();
            tasks.update(cx, |tasks, cx| tasks.set_layout(Layout::Overview, cx));
        });
    });
    run.settle();
    run
}

fn has_dialog(run: &mut Run<'_>) -> bool {
    // One that is closing is still drawn.
    run.act(WindowExt::has_active_dialog)
}

/// What the server has, as the ID and the whole of each.
fn said(server: &FakeServer) -> Vec<(u64, serde_json::Value)> {
    let world = server.world();
    let log = world.updates.as_ref().expect("it has them");
    let all = log.said.iter();
    all.map(|it| (it["id"].as_u64().expect("an ID"), it.clone()))
        .collect()
}

#[gpui_kit::test]
async fn somebody_says_how_it_goes_and_takes_it_back(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("updates"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.click("overview-updates");
    run.until("an empty log", |run| run.is_shown("no-updates"));

    run.click("new-update");
    run.click("confirm-form");
    assert_eq!(
        run.label("update-lack"),
        *text("project_update.note_missing")
    );
    // The keyboard is where something is missing.
    run.write(NOTE);
    run.click("say-at-risk");
    // Nothing answers.
    server.set_down(true);
    run.click("confirm-form");
    run.until("the doubt", |run| {
        run.label("update-problem") == *text("project_update.unsure")
    });
    assert!(has_dialog(&mut run), "what was typed stays");
    server.set_down(false);
    run.live();
    run.click("confirm-form");
    run.until("the dialog goes", |run| !has_dialog(run));
    let all = said(&server);
    assert_eq!(all.len(), 1);
    let (id, update) = &all[0];
    assert_eq!(
        (&update["note"], &update["health"]),
        (&json!(NOTE), &json!("at_risk"))
    );
    let row = ("project-update", *id);
    run.until("the row", |run| run.is_shown(row));
    let label = run.label(row);
    assert!(
        label.contains(NOTE) && label.contains(&*text("goal.at_risk")),
        "{label}"
    );

    run.click(("delete-update", *id));
    run.until("it is gone", |run| !run.is_shown(row));
    assert_eq!(said(&server).len(), 0);
    run.click("undo-update");
    run.until("it is back", |run| run.is_shown(row));
    assert_eq!(said(&server).len(), 1);

    // None of it is on the disk.
    run.pass(Duration::from_secs(2));
    assert!(!folder.holding(&["Rakit"]).is_empty(), "there are files");
    assert_eq!(folder.holding(&[NOTE]), [] as [PathBuf; 0]);
}

#[gpui_kit::test]
async fn what_others_say_comes_by_itself(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("updates-news"), FakeServer::start());
    let mut log = Log::default();
    for id in 1..=5 {
        log.say(id, 2, &format!("Kabar {id}"));
    }
    server.world().updates = Some(log);
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.click("overview-updates");
    let row = |id: u64| ("project-update", id);
    run.until("the newest ones", |run| run.is_shown(row(5)));
    assert!(run.is_shown(row(4)) && !run.is_shown(row(3)));
    // Only whoever said it takes it back.
    assert!(!run.is_shown(("delete-update", 5_u64)));
    run.click("older-updates");
    run.until("older ones", |run| run.is_shown(row(2)));
    assert!(run.is_shown(row(3)) && !run.is_shown(row(1)));

    let mut world = server.world();
    world.updates.as_mut().expect("it").say(6, 2, "Kabar 6");
    drop(world);
    run.pass(Duration::from_secs(31));
    run.until("the new one", |run| run.is_shown(row(6)));
    assert!(run.is_shown(row(2)), "what was read further back stays");
    run.click("older-updates");
    run.until("the first one", |run| run.is_shown(row(1)));
    assert!(!run.is_shown("older-updates"));

    // Nobody looks at it any more.
    run.click("close-panel");
    let asked = format!("GET {UPDATES}");
    let before = server.world().count(&asked);
    run.pass(Duration::from_secs(95));
    run.linger();
    assert_eq!(server.world().count(&asked), before);
}

#[gpui_kit::test]
async fn guests_are_told_none_of_it(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("updates-guest"), FakeServer::start());
    let mut log = Log::default();
    log.say(1, 1, NOTE);
    server.world().updates = Some(log);
    let failed = json!({ "error": "failed" });
    server.world().plan(&format!("GET {UPDATES}"), 500, failed);
    let mut run = sit_down(cx, &folder, &server, DEWI).await;
    run.click("overview-updates");
    run.until("the reason", |run| {
        run.label("updates-problem") == *text("project_update.failing")
    });
    run.click("updates-again");
    let row = ("project-update", 1_u64);
    run.until("the log", |run| run.is_shown(row));
    assert!(!run.is_shown("updates-problem"));

    let guest = json!({ "command": "set_access", "member": 2, "to": "guest" });
    _ = server.world().obey(RAKIT, 1, &guest);
    run.until("she is a guest", |run| {
        run.data(|data| data.access() == Access::Guest)
    });
    assert!(!run.is_shown(row) && !run.is_shown("overview-updates"));
}

#[gpui_kit::test]
async fn a_report_has_the_last_one(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("updates-report"), FakeServer::start());
    let mut log = Log::default();
    log.say(1, 2, "Kabar lama");
    log.say(2, 2, NOTE);
    server.world().updates = Some(log);
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    let copied = |run: &mut Run<'_>| {
        let item = run.cx.read_from_clipboard();
        item.and_then(|it| it.text()).unwrap_or_default()
    };
    run.click("overview-report");
    run.until("the report", |run| copied(run).ends_with(NOTE));
    let report = copied(&mut run);
    assert!(
        report.contains("Gudang") && report.contains("Dewantari"),
        "{report}"
    );
    assert!(!report.contains("Kabar lama"), "{report}");
    assert_eq!(run.label("notice"), *text("project_report.copied"));

    // Without an answer there is still a report, which says what it lacks.
    let failed = json!({ "error": "failed" });
    server.world().plan(&format!("GET {UPDATES}"), 500, failed);
    run.click("overview-report");
    run.until("the other report", |run| !copied(run).contains(NOTE));
    assert!(copied(&mut run).contains("Gudang"));
    assert_eq!(run.label("notice"), *text("project_report.copied_without"));
}
