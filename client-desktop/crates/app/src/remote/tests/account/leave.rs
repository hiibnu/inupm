//! The holidays of a company, and how much annual leave each person has.

use inupm_settings::Section;

use super::*;
use crate::members::Side;

#[gpui_kit::test]
async fn a_manager_sets_holidays_and_quotas(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("leave-rules"), FakeServer::start());
    {
        let mut world = server.world();
        world.has_leave_rules = true;
        offices(&mut world);
    }
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    let shell = run.shell.clone();
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(Some(Section::Holidays), window, cx);
        });
    });
    run.settle();
    run.click("new-holiday");
    run.click("confirm-form");
    assert!(run.is_shown("confirm-form"), "it needs a name");
    run.write("Nyepi");
    run.click("confirm-form");
    let sent = |command: &str| {
        let world = server.world();
        let all = world.batches.iter().map(|(_, batch)| &batch["commands"][0]);
        all.filter(|it| it["command"] == command).count()
    };
    run.until("the server has it", |_| sent("set_holiday") == 1);
    let day = run.data(|data| data.holidays()[0].day);
    let holiday = ("holiday", u64::from(day));
    assert!(run.label(holiday).starts_with("Nyepi"));
    run.click(("remove-holiday", u64::from(day)));
    assert!(!run.is_shown(holiday));
    run.click("undo-holiday");
    run.until("the server heard all of it", |_| sent("set_holiday") == 3);
    assert!(run.is_shown(holiday));

    run.act(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_members(Side::People, window, cx));
    });
    run.settle();
    run.click(("member-menu", 2_u64));
    run.press("down");
    run.press("down");
    run.press("enter");
    run.write("selamanya");
    run.click("confirm-form");
    assert!(run.is_shown("quota-problem"));
    run.write("18");
    assert!(!run.is_shown("quota-problem"));
    run.click("confirm-form");
    run.until("the server has it", |_| sent("set_leave_quota") == 1);
    assert_eq!(run.data(|data| data.leave_quota(MemberId(2))), 18);
}
