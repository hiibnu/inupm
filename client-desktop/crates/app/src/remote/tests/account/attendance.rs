//! Checking in and out, which only whoever did it and, for today, managers see.

use super::{super::server::TODAY, *};
use crate::switcher::{Choice, Command};

const OWN: &str = "/v1/workspaces/2147483655/attendance";
/// Yesterday at 08.00, and nothing else has this number.
const YESTERDAY: u64 = 1_798_160_400_123;

fn asked(server: &FakeServer, path: &str) -> usize {
    server.world().count(&format!("GET {path}"))
}

async fn sit_down<'a>(
    cx: &'a mut TestAppContext,
    folder: &Folder,
    server: &FakeServer,
    who: &str,
) -> Run<'a> {
    offices(&mut server.world());
    server.world().has_attendance = true;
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
    run
}

impl Run<'_> {
    fn open_attendance(&mut self) {
        let shell = self.shell.clone();
        self.act(|window, cx| shell.update(cx, |shell, cx| shell.open_attendance(window, cx)));
        self.settle();
    }

    fn becomes(&mut self, state: &str) {
        self.until(state, |run| {
            run.label("attendance-state").starts_with(&*text(state))
        });
    }
}

#[gpui_kit::test]
async fn a_day_goes_from_coming_to_leaving(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("attendance"), FakeServer::start());
    let me = (RAKIT, 2);
    server
        .world()
        .note_work(me, TODAY - 1, YESTERDAY, "working");
    let mut run = sit_down(cx, &folder, &server, DEWI).await;
    run.open_attendance();
    run.becomes("attendance.not_yet");
    for button in ["attend-break", "attend-outside", "attend-off"] {
        assert!(!run.is_shown(button), "{button}");
    }
    let yesterday = u64::try_from(TODAY - 1).expect("a day");
    let row = run.label(("attended", yesterday));
    assert!(row.contains(&*text("attendance.no_out")), "{row}");

    for (button, state) in [
        ("attend-working", "attendance.working"),
        ("attend-break", "attendance.break"),
        ("attend-outside", "attendance.outside"),
        ("attend-off", "attendance.off"),
        ("attend-working", "attendance.working"),
    ] {
        run.click(button);
        run.becomes(state);
        assert!(!run.is_shown(button), "{button}");
    }
    assert!(!run.is_shown("attend-problem") && !run.is_shown("attendance-problem"));
    let length = inupm_ui::length_label(90);
    assert!(run.label("attendance-state").contains(&*length));

    // What others do is not hers, and is not asked for.
    assert!(!run.is_shown("attendance-today"));
    assert_eq!(asked(&server, &format!("{OWN}/today")), 0);

    // Nobody asks for what is not on screen.
    run.linger();
    let shell = run.shell.clone();
    run.act(|window, cx| shell.update(cx, |shell, cx| shell.open_settings(None, window, cx)));
    let before = asked(&server, OWN);
    run.pass(Duration::from_mins(2));
    run.linger();
    assert_eq!(asked(&server, OWN), before);

    // And it is nowhere on the disk.
    assert!(!folder.holding(&["Rakit"]).is_empty(), "there are files");
    let time = YESTERDAY.to_string();
    assert_eq!(folder.holding(&[&time]), [] as [PathBuf; 0]);
    run.sign_out();
    run.until("nobody is in", Run::is_out);
    assert!(run.remote(|remote, _| remote.attendance(company(RAKIT)).is_none()));
}

#[gpui_kit::test]
async fn managers_see_who_is_there_today(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("attendance-today"), FakeServer::start());
    server
        .world()
        .note_work((RAKIT, 2), TODAY, YESTERDAY, "outside");
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_attendance();
    run.until("the list", |run| run.is_shown("attendance-today"));
    let outside = text("attendance.outside");
    assert!(run.label(("attending", 2_u64)).contains(&*outside));
    let not_yet = text("attendance.not_yet");
    assert!(run.label(("attending", 1_u64)).contains(&*not_yet));

    // It follows her own click without waiting for the next look.
    run.click("attend-working");
    let working = text("attendance.working");
    run.until("herself", |run| {
        run.label(("attending", 1_u64)).contains(&*working)
    });

    // It closes under her, and what she saw is gone.
    let member = json!({ "command": "set_access", "member": 1, "to": "member" });
    _ = server.world().obey(RAKIT, 1, &member);
    run.until("the list goes", |run| !run.is_shown("attendance-today"));
    assert!(run.remote(|remote, _| remote.attendance_today(company(RAKIT)).is_none()));
    assert!(run.is_shown("attendance-state"), "her own stays");
    let guest = json!({ "command": "set_access", "member": 1, "to": "guest" });
    _ = server.world().obey(RAKIT, 1, &guest);
    run.until("the page goes", |run| !run.is_shown("attendance-page"));
}

#[gpui_kit::test]
async fn whatever_keeps_someone_from_it_is_said(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("attendance-failures"), FakeServer::start());
    server
        .world()
        .plan(&format!("GET {OWN}"), 500, json!({ "error": "failed" }));
    let mut run = sit_down(cx, &folder, &server, DEWI).await;
    run.open_attendance();
    let says = |run: &mut Run, id: &'static str, key: &str| {
        run.until(key, |run| run.label(id) == *text(key));
    };
    says(&mut run, "attendance-problem", "attendance.failing");
    run.click("attendance-again");
    run.becomes("attendance.not_yet");
    for (status, error, words) in [
        (409, "changed", "attendance.changed"),
        (429, "too_many", "attendance.too_often"),
        (500, "failed", "attendance.unsure"),
    ] {
        let answer = json!({ "error": error });
        server.world().plan(&format!("POST {OWN}"), status, answer);
        run.click("attend-working");
        says(&mut run, "attend-problem", words);
    }
    server.set_down(true);
    run.click("attend-working");
    says(&mut run, "attend-problem", "attendance.unsure");
    run.becomes("attendance.not_yet");
    server.set_down(false);
    run.live();
    run.click("attend-working");
    run.becomes("attendance.working");
    assert!(!run.is_shown("attend-problem"));

    // The server took it, and only the answer got lost.
    run.linger();
    server
        .world()
        .note_work((RAKIT, 2), TODAY, YESTERDAY, "break");
    let failed = json!({ "error": "failed" });
    server.world().plan(&format!("POST {OWN}"), 500, failed);
    run.click("attend-break");
    run.becomes("attendance.break");
    run.until("no doubt is left", |run| !run.is_shown("attend-problem"));
}

#[gpui_kit::test]
async fn a_server_without_it_has_no_page(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("attendance-none"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.open_attendance();
    assert!(!run.is_shown("attendance-page"));
    assert_eq!(asked(&server, OWN), 0);
    let shell = run.shell.clone();
    run.act(|window, cx| shell.update(cx, |shell, cx| shell.open_switcher(window, cx)));
    run.act(|window, cx| window.input(&text("attendance.title"), cx));
    run.settle();
    let switcher = shell.read_with(run.cx, |shell, _| shell.switcher());
    let has = switcher.expect("it is open").read_with(run.cx, |it, _| {
        it.choices()
            .any(|it| matches!(it, Choice::Run(Command::Attendance)))
    });
    assert!(!has);
}
