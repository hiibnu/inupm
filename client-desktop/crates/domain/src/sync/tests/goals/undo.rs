//! Taking back what one did with a goal, while others go on with it.

use super::*;

#[test]
fn an_edit_goes_back_without_what_a_colleague_did() {
    for is_sent in [false, true] {
        let (mut server, mut rani, mut dewi, id) = with_goal();
        rani.check_in(id, "", 4);
        meet(&mut server, &mut [&mut rani, &mut dewi]);
        let first = rani.goal(id).plan.results[0].id;
        rani.cut();
        let change = rani.replan(id, |it| {
            it.title = "Tiga gudang".into();
            it.results.remove(0);
            it.projects.push(ProjectId(STORE));
        });
        if is_sent {
            rani.settle(&mut server);
        }
        dewi.settle(&mut server);
        at(1);
        dewi.replan(id, |it| {
            it.owner = MemberId(BUDI);
            it.quarter = it.quarter.next();
            it.results.push(number("Dicat", 3));
            it.results.iter_mut().for_each(|result| {
                if &*result.title == "Dihitung" {
                    result.title = "Dihitung ulang".into();
                }
            });
        });
        dewi.settle(&mut server);
        rani.settle(&mut server);

        assert!(rani.undo(change) && !rani.undo(change), "once");
        let [Command::ChangeGoal { change, .. }] = &rani.waiting()[..] else {
            panic!("one command: {:?}", rani.waiting());
        };
        assert!(change.owner.is_none() && change.quarter.is_none());
        assert_eq!(
            (change.results.len(), change.without_projects.len()),
            (1, 1)
        );
        assert_eq!(change.without_results, []);
        meet(&mut server, &mut [&mut rani, &mut dewi]);
        let plan = &dewi.goal(id).plan;
        assert_eq!((&*plan.title, plan.owner), ("Semua gudang", MemberId(BUDI)));
        let titles: Vec<_> = plan.results.iter().map(|it| &*it.title).collect();
        assert_eq!(titles, ["Terhubung", "Dihitung ulang", "Dicat"]);
        assert!(plan.projects.is_empty() && plan.quarter.number == 2);
        // It is the same result, with what was said about it.
        assert_eq!(plan.results[0].id, first);
        assert_eq!(dewi.stands(id), Some(Amount::whole(4)));
    }
}

#[test]
fn what_a_colleague_changed_later_stays() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    let change = rani.replan(id, |it| {
        it.title = "Judul Rani".into();
        it.results[0].title = "Rani".into();
    });
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    dewi.replan(id, |it| it.title = "Judul Dewi".into());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(rani.undo(change));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.title(id), "Judul Dewi");
    assert_eq!(&*dewi.goal(id).plan.results[0].title, "Terhubung");
}

#[test]
fn an_edit_stays_if_no_result_would_be_left() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    let change = rani.replan(id, |it| it.results.push(number("Dicat", 3)));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    dewi.replan(id, |it| _ = it.results.drain(..2));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(!rani.undo(change));
    assert_eq!(rani.waiting(), []);
    dewi.replan(id, |it| it.results.push(number("Lain", 3)));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(rani.undo(change), "it can be taken back now");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(&*dewi.goal(id).plan.results[0].title, "Lain");
}

#[test]
fn everything_else_goes_back_before_and_after_it_arrived() {
    for is_sent in [false, true] {
        let (mut server, mut rani, mut dewi, id) = with_goal();
        let task = rani.plan("Hitung");
        rani.check_in(id, "awal", 2);
        let mut go_on = |rani: &mut Client, is_last: bool| {
            if is_sent || is_last {
                meet(&mut server, &mut [rani, &mut dewi]);
            }
            dewi.root.goal(id).map(|it| {
                let notes = it.check_ins().map(|it| it.note.to_string());
                (it.plan.tasks.len(), notes.collect::<Vec<_>>())
            })
        };
        go_on(&mut rani, true);

        let made = rani.act(|it| it.save_goal(None, plan("Salah")));
        let (other, made) = made.expect("a fine plan");
        go_on(&mut rani, false);
        assert!(rani.undo(made.expect("a change")));
        assert!(rani.root.goal(other).is_none());
        go_on(&mut rani, false);

        let link = rani.act(|it| it.link_goal_task(id, task, true));
        go_on(&mut rani, false);
        assert!(rani.undo(link.expect("a link")));
        assert_eq!(go_on(&mut rani, true).expect("it").0, 0);

        let said = rani.check_in(id, "keliru", 9);
        go_on(&mut rani, false);
        assert!(rani.undo(said));
        assert_eq!(rani.stands(id), Some(Amount::whole(2)));
        assert_eq!(go_on(&mut rani, true).expect("it").1, ["awal"]);

        let first = rani.goal(id).check_ins().next().expect("it").id;
        let gone = rani.act(|it| it.delete_check_in(id, first));
        rani.check_in(id, "lanjut", 3);
        go_on(&mut rani, false);
        assert!(rani.undo(gone.expect("deleted")));
        assert_eq!(rani.notes(id), ["lanjut", "awal"]);
        assert_eq!(go_on(&mut rani, true).expect("it").1, ["lanjut", "awal"]);

        let gone = rani.act(|it| it.delete_goal(id)).expect("deleted");
        go_on(&mut rani, false);
        assert!(rani.root.goal(id).is_none());
        assert!(rani.undo(gone));
        assert_eq!(rani.title(id), "Semua gudang");
        assert_eq!(go_on(&mut rani, true).expect("it").1, ["lanjut", "awal"]);
        assert_eq!(rani.notes(id), ["lanjut", "awal"]);
        assert_eq!(rani.refused.len(), 0);
    }
}

#[test]
fn nothing_comes_back_that_a_server_would_not_take() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    let task = rani.plan("Hitung");
    rani.replan(id, |it| it.owner = MemberId(DEWI));
    rani.act(|it| it.link_goal_task(id, task, true));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let owner = rani.replan(id, |it| it.owner = MemberId(RANI));
    let link = rani.act(|it| it.link_goal_task(id, task, false));
    rani.act(|it| it.delete_task(task));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    server.set_access(DEWI, wire::Access::Guest);
    rani.settle(&mut server);
    assert!(!rani.undo(owner) && !rani.undo(link.expect("a change")));
    assert_eq!(rani.waiting(), []);
}

/// Whether a deletion still waits or the server has it makes no difference.
#[test]
fn a_goal_comes_back_with_what_was_said() {
    for is_sent in [false, true] {
        for goal_first in [false, true] {
            let (mut server, mut rani, mut dewi, id) = with_goal();
            dewi.check_in(id, "tujuh", 7);
            meet(&mut server, &mut [&mut rani, &mut dewi]);
            at(1);
            let kept = rani.check_in(id, "penting", 8);
            let kept = match kept {
                change if goal_first => change,
                _ => {
                    let first = rani.goal(id).check_ins().next().expect("it").id;
                    let gone = rani.act(|it| it.delete_check_in(id, first));
                    gone.expect("deleted")
                }
            };
            let wrong = rani.check_in(id, "keliru", 9);
            meet(&mut server, &mut [&mut rani, &mut dewi]);
            let gone = rani.act(|it| it.delete_goal(id)).expect("deleted");
            if is_sent {
                meet(&mut server, &mut [&mut rani, &mut dewi]);
            }
            rani.cut();
            if goal_first {
                assert!(rani.undo(gone) && rani.undo(wrong) && rani.undo(kept));
                assert_eq!(rani.notes(id), ["tujuh"]);
            } else {
                assert!(rani.undo(wrong) && rani.undo(kept) && rani.undo(gone));
                assert_eq!(rani.notes(id), ["penting", "tujuh"]);
            }
            let before = rani.picture();
            rani.save();
            rani.restart();
            assert_eq!(rani.picture(), before);
            // It is compared with what the others will see.
            rani.check_in(id, "kembali ke nol", 0);
            let notes: Vec<_> = rani.notes(id).iter().map(ToString::to_string).collect();
            meet(&mut server, &mut [&mut rani, &mut dewi]);
            assert_eq!(dewi.notes(id), notes);
            assert_eq!(dewi.stands(id), Some(Amount::whole(0)));
            assert_eq!(rani.refused.len(), 0);
        }
    }
}

#[test]
fn nothing_old_overwrites_a_goal_that_was_away() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    let change = rani.replan(id, |it| it.title = "Judul Rani".into());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let gone = dewi.act(|it| it.delete_goal(id)).expect("deleted");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(dewi.undo(gone));
    dewi.replan(id, |it| it.title = "Judul Dewi".into());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(!rani.undo(change));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.title(id), "Judul Dewi");
}
