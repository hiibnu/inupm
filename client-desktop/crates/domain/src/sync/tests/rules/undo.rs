//! Taking back what one did with a rule, while others go on with it.

use super::*;

#[test]
fn a_plan_goes_back_without_what_a_colleague_did() {
    for is_sent in [false, true] {
        let (mut server, mut rani, mut dewi, id) = with_rule();
        rani.cut();
        let change = rani.save_plan(id, |it| {
            it.name = "Nama Rani".into();
            it.deeds[0] = says(GENERAL, "Teks Rani");
        });
        let change = change.expect("a fine plan").expect("a change");
        if is_sent {
            rani.settle(&mut server);
            dewi.settle(&mut server);
            let saved = dewi.save_plan(id, |it| it.trigger = Trigger::Joined);
            assert!(matches!(saved, Ok(Some(_))));
        }
        dewi.act(|it| it.switch_rule(id, false)).expect("a change");
        dewi.settle(&mut server);
        rani.settle(&mut server);

        assert!(rani.undo(change) && !rani.undo(change), "once");
        assert!(matches!(rani.waiting()[..], [Command::ChangeRule { .. }]));
        meet(&mut server, &mut [&mut rani, &mut dewi]);
        let rule = dewi.rule(id);
        assert_eq!(&*rule.plan.name, "Catat stok");
        assert_eq!(rule.plan.deeds, [says(GENERAL, "Dicatat.")]);
        assert!(!rule.is_on, "the switch is that of Dewi");
        assert_eq!(rule.plan.trigger == Trigger::Joined, is_sent);
        assert_eq!(rule.runs_as, MemberId(RANI));
    }
}

#[test]
fn what_a_colleague_changed_later_stays() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    let change = rani.save_plan(id, |it| {
        it.name = "Nama Rani".into();
        it.deeds[0] = says(GENERAL, "Teks Rani");
    });
    let change = change.expect("a fine plan").expect("a change");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    dewi.rename(id, "Nama Dewi");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(rani.undo(change));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let plan = &dewi.rule(id).plan;
    assert_eq!(&*plan.name, "Nama Dewi");
    assert_eq!(plan.deeds, [says(GENERAL, "Dicatat.")]);
}

#[test]
fn everything_else_goes_back_before_and_after_it_arrived() {
    for is_sent in [false, true] {
        let (mut server, mut rani, mut dewi, id) = with_rule();
        let mut go_on = |rani: &mut Client, is_last: bool| {
            if is_sent || is_last {
                meet(&mut server, &mut [rani, &mut dewi]);
            }
        };
        let made = rani.act(|it| it.make_rule(&plan("Salah")));
        let (other, made) = made.expect("a fine plan");
        go_on(&mut rani, false);
        assert!(rani.undo(made));
        assert!(rani.root.rule(other).is_none());
        go_on(&mut rani, true);
        assert_eq!(rani.rule_names(), ["Catat stok"]);

        let off = rani.act(|it| it.switch_rule(id, false)).expect("a change");
        go_on(&mut rani, false);
        assert!(rani.undo(off) && rani.rule(id).is_on);
        go_on(&mut rani, true);
        assert!(rani.rule(id).is_on);

        let gone = rani.act(|it| it.delete_rule(id)).expect("a change");
        go_on(&mut rani, false);
        assert!(rani.root.rule(id).is_none());
        assert!(rani.undo(gone));
        assert_eq!(rani.rule_names(), ["Catat stok"]);
        go_on(&mut rani, true);
        assert_eq!(rani.rule_names(), ["Catat stok"]);
        assert_eq!(rani.refused, []);
    }
}

#[test]
fn nothing_comes_back_that_a_server_would_not_take() {
    let (mut server, mut rani, mut dewi) = company();
    let mut new = plan("Gudang");
    new.home = RuleHome::Project(ProjectId(STORE));
    new.trigger = Trigger::Late;
    let id = dewi.make_rule(&new);
    let other = dewi.make_rule(&plan("Umum"));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let name = dewi.rename(id, "Gudang Dewi");
    let off = dewi.act(|it| it.switch_rule(other, false)).expect("it");
    let gone = dewi.act(|it| it.delete_rule(id)).expect("a change");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    server.archive_project(STORE, true);
    dewi.settle(&mut server);
    assert!(!dewi.undo(gone), "its home is archived");
    assert_eq!(dewi.waiting(), []);
    server.archive_project(STORE, false);
    dewi.settle(&mut server);
    assert!(dewi.undo(gone), "it can be taken back now");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    server.set_access(DEWI, wire::Access::Guest);
    dewi.settle(&mut server);
    assert!(!dewi.undo(name) && !dewi.undo(off));
    assert_eq!(dewi.waiting(), []);
}

#[test]
fn a_changed_plan_goes_back_only_where_a_server_lets_it() {
    let (mut server, mut rani, mut dewi) = company();
    let mut new = plan("Dua tempat");
    new.home = RuleHome::Project(ProjectId(STORE));
    new.trigger = Trigger::Late;
    new.deeds = vec![says(MONEY, "Telat.")];
    let id = dewi.make_rule(&new);
    let change = dewi.save_plan(id, |it| it.deeds = vec![says(GENERAL, "Telat.")]);
    let change = change.expect("a fine plan").expect("a change");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    rani.act(|it| it.remove_person(chat(MONEY), MemberId(DEWI)));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(!dewi.undo(change), "they cannot post there any more");
    assert_eq!(dewi.waiting(), []);
    rani.act(|it| it.add_people(chat(MONEY), &[MemberId(DEWI)]));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(dewi.undo(change), "it can be taken back now");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.rule(id).plan.deeds, [says(MONEY, "Telat.")]);
}
