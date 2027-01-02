//! Where an account is signed in, and a server that is closed to new workspaces.

use inupm_settings::Section;

use super::*;

const LIST: &str = "GET /v1/devices";
const END: &str = "POST /v1/devices/end";

#[gpui_kit::test]
async fn a_lost_device_is_signed_out_from_here(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("devices"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.until("it says what it is", |_| {
        server.world().count("POST /v1/devices/this") == 1
    });
    let lost = server.world().sign_in_elsewhere(RANI, "Laptop lama");
    let theirs = server.world().sign_in_elsewhere(DEWI, "Laptop Dewi");

    // An older server has no such list.
    let missing = json!({ "error": "unavailable" });
    server.world().plan(LIST, 404, missing);
    let shell = run.shell.clone();
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(Some(Section::Devices), window, cx);
        });
    });
    run.until("it says why", |run| run.is_shown("devices-problem"));
    assert_eq!(run.label("devices-problem"), *text("device.too_old"));
    run.click("devices-again");
    run.until("the list", |run| run.is_shown(("device", lost)));
    assert!(!run.is_shown("devices-problem"));
    assert!(!run.is_shown(("device", theirs)));
    let here = run.label(("device", 1_u64));
    assert!(here.starts_with("Komputer uji") && here.ends_with(&*text("device.this")));
    assert!(
        run.label(("device", lost))
            .starts_with("Laptop lama, Windows")
    );
    assert!(!run.is_shown(("end-device", 1_u64)));

    let failed = json!({ "error": "failed" });
    server.world().plan(END, 503, failed);
    run.click(("end-device", lost));
    assert_eq!(server.world().count(END), 0, "it asks first");
    run.click("confirm-form");
    run.until("it says that it failed", |run| {
        run.is_shown("devices-problem")
    });
    assert!(run.is_shown(("device", lost)));
    run.click(("end-device", lost));
    run.click("confirm-form");
    run.until("it is gone", |run| !run.is_shown(("device", lost)));
    assert_eq!(server.world().ended.len(), 1);
    assert!(run.is_shown(("device", 1_u64)));
}

#[gpui_kit::test]
async fn a_closed_server_offers_no_new_workspace(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("closed"), FakeServer::start());
    server.world().is_closed = true;
    let mut run = Run::open(cx, &folder, &server).await;
    run.prove(NEW);
    run.until("a way on", |run| run.is_shown("sign-in-choices"));
    assert!(run.is_shown("welcome-closed"));
    assert!(run.is_shown(("paste-link", 0_u64)));
    assert!(!run.is_shown(("create-workspace", 0_u64)));
}
