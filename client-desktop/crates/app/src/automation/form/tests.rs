use gpui_kit::{TestAppContext, WindowHandle, test::TestWindowExt};
use inupm_domain::{MemberId, mock};

use super::*;

const PORTAL: ProjectId = ProjectId(1);

/// The form of a rule about tasks, and the rule.
fn open(
    change: impl FnOnce(&mut RulePlan, &mut Workspace),
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, RuleId, WindowHandle<RuleForm>) {
    cx.update(crate::init);
    let mut data = mock::workspace();
    let mut plan = RulePlan {
        name: "Kabar".into(),
        home: RuleHome::Project(PORTAL),
        trigger: Trigger::Late,
        conditions: Vec::new(),
        deeds: vec![Deed::Assign(MemberId(2)), Deed::Assign(MemberId(3))],
    };
    change(&mut plan, &mut data);
    let (id, _) = data.make_rule(&plan).expect("a fine plan");
    let workspace = cx.new(|_| data);
    let form =
        cx.add_window(|window, cx| RuleForm::new(workspace.clone(), Some(id), plan, window, cx));
    (workspace, id, form)
}

fn act<T>(
    form: &WindowHandle<RuleForm>,
    cx: &mut TestAppContext,
    act: impl FnOnce(&mut RuleForm, &mut Window, &mut Context<RuleForm>) -> T,
) -> T {
    let done = form.update(cx, act).expect("the window stays open");
    cx.run_until_parked();
    done
}

/// What a colleague saves meanwhile.
fn save(
    workspace: &Entity<Workspace>,
    id: RuleId,
    cx: &mut TestAppContext,
    change: impl FnOnce(&mut RulePlan),
) {
    workspace.update(cx, |data, cx| {
        let mut plan = data.rule(id).expect("it").plan.clone();
        change(&mut plan);
        data.edit_rule(id, &plan).expect("a fine plan");
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn what_a_colleague_took_out_can_still_be_clicked(cx: &mut TestAppContext) {
    let (workspace, id, form) = open(
        |plan, _| plan.conditions = vec![Condition::Priority(Priority::Urgent)],
        cx,
    );
    save(&workspace, id, cx, |plan| {
        plan.conditions.clear();
        plan.deeds.truncate(1);
    });
    act(&form, cx, |form, _, _| {
        assert_eq!((form.conditions.len(), form.lines.len()), (0, 1));
        form.remove_condition(0);
        form.remove_line(1);
        form.remove_line(0);
        assert_eq!(form.lines.len(), 1, "one stays");
    });
}

#[gpui_kit::test]
fn a_title_waits_while_the_deed_needs_none(cx: &mut TestAppContext) {
    let ask = Deed::Ask {
        who: MemberId(2),
        title: "Setujui pembelian".into(),
    };
    let task = Deed::MakeTask {
        project: PORTAL,
        title: "Beli rak".into(),
        owner: MemberId(2),
    };
    for deed in [ask, task] {
        let words = deed.text().expect("words").to_owned();
        let (_, _, form) = open(|plan, _| plan.deeds = vec![deed], cx);
        act(&form, cx, |form, window, cx| {
            for act in [Act::Assign, Act::Ask, Act::Status, Act::MakeTask, Act::Post] {
                form.set_act(0, act, window, cx);
                let deed = form.lines[0].read(cx);
                assert!(deed.text().is_none_or(|it| it == words), "{deed:?}");
            }
        });
    }
}

/// Nobody could take out what is not shown.
#[gpui_kit::test]
fn a_condition_that_fits_nothing_any_more_goes(cx: &mut TestAppContext) {
    let (workspace, id, form) = open(|plan, _| plan.deeds = vec![tell()], cx);
    act(&form, cx, |form, _, _| {
        form.conditions = vec![Condition::Priority(Priority::Urgent)];
    });
    save(&workspace, id, cx, |plan| {
        plan.trigger = Trigger::Time {
            days: Weekdays::WORK_DAYS,
            minute: 600,
        };
    });
    let plan = act(&form, cx, |form, window, cx| {
        assert!(form.is_clash, "it says that something happened");
        form.plan(window, cx).expect("a time")
    });
    workspace.update(cx, |data, _| {
        assert!(data.edit_rule(id, &plan).is_ok());
    });
}

#[gpui_kit::test]
fn a_form_says_what_is_wrong_only_as_long_as_it_is(cx: &mut TestAppContext) {
    let (workspace, id, form) = open(|_, _| {}, cx);
    let gone = workspace.update(cx, |data, cx| {
        cx.notify();
        data.delete_rule(id).expect("it was there")
    });
    act(&form, cx, |form, window, cx| {
        form.refuse(RuleProblem::NotAllowed, window, cx);
    });
    workspace.update(cx, |data, cx| {
        cx.notify();
        assert!(data.undo_setup(gone));
    });
    cx.run_until_parked();
    act(&form, cx, |form, _, _| assert_eq!(form.problem, None));
}

/// Nobody has the tag, the status is of another project, and the person left.
#[gpui_kit::test]
fn a_form_names_what_cannot_be_chosen_any_more(cx: &mut TestAppContext) {
    const LEFT: MemberId = MemberId(3);
    let mut names: Vec<(&str, usize, String)> = Vec::new();
    let (_, _, form) = open(
        |plan, data| {
            let tag = data.tag_named("Lama sekali").expect("a tag");
            let other = data.stage_for(ProjectId(2), TaskStatus::Done);
            plan.trigger = Trigger::Tagged(tag);
            plan.conditions = vec![Condition::Tag(tag), Condition::Owner(LEFT)];
            plan.deeds = vec![Deed::Tag(tag), Deed::Status(other)];
            names = vec![
                ("rule-tag", 0, "Lama sekali".to_owned()),
                ("rule-check-tag", 0, "Lama sekali".to_owned()),
                (
                    "rule-check-person",
                    1,
                    super::super::words::person(LEFT, data).to_string(),
                ),
                ("rule-to-tag", 0, "Lama sekali".to_owned()),
                (
                    "rule-to-status",
                    1,
                    super::super::words::stage_name(other, data).to_string(),
                ),
            ];
            data.deactivate(LEFT).expect("an owner may");
        },
        cx,
    );
    act(&form, cx, |_, window, cx| {
        cx.defer_in(window, |_, _, _| {});
        window.refresh();
    });
    cx.update_window(form.into(), |_, window, cx| {
        window.render_frame(cx);
        for (id, ix, name) in names {
            let label = window
                .find((id, ix))
                .label()
                .unwrap_or_default()
                .to_string();
            assert!(label.ends_with(&name), "{id}: {label}, not {name}");
        }
    })
    .expect("the window stays open");
}

fn tell() -> Deed {
    Deed::Tell {
        who: MemberId(2),
        text: "Cek".into(),
    }
}
