//! What happened to a task, in words.

use gpui_kit::SharedString;
use inupm_domain::{
    ChangeKind, Dates, FieldId, FieldKind, FieldValue, KeyIn, MemberId, Moment, Relation, Workspace,
};
use inupm_ui::{
    actor_name, date_label, due_date_label, priority_label, stage_label, text, text_with,
    text_with_all,
};

use crate::{field_value_label, repeat_label};

/// The first name of a person. A rule or an app has only one.
pub fn first_name(id: MemberId, data: &Workspace) -> SharedString {
    match data.member(id) {
        Some(member) => member.first_name().to_owned().into(),
        None => actor_name(id, data),
    }
}

/// Someone who something was done to.
fn object(id: MemberId, data: &Workspace) -> SharedString {
    if id == data.me() {
        text("history.you_object")
    } else {
        first_name(id, data)
    }
}

/// What was done, without who did it.
pub fn change_sentence(by: MemberId, what: &ChangeKind, data: &Workspace) -> SharedString {
    let named = |key: &str, name: &str| text_with(key, "name", name);
    let tag = |id| data.tag(id).map_or("", |tag| &tag.name);
    match what {
        ChangeKind::Created => text("history.created"),
        ChangeKind::Title { from, .. } => text_with("history.renamed", "from", from),
        ChangeKind::Description { .. } => text("history.described"),
        ChangeKind::Status { from, to } => {
            let name = |id| data.stage(id).map_or_default(stage_label);
            from_to("history.status", &name(*from), &name(*to))
        }
        ChangeKind::Priority { from, to } => {
            let (from, to) = (priority_label(*from), priority_label(*to));
            from_to("history.priority", &from, &to)
        }
        ChangeKind::Owner { from, to } if *from == by => {
            text_with("history.gave", "to", &object(*to, data))
        }
        ChangeKind::Owner { from, to } if *to == by => {
            text_with("history.took", "from", &object(*from, data))
        }
        ChangeKind::Owner { from, to } => {
            from_to("history.moved", &object(*from, data), &object(*to, data))
        }
        ChangeKind::Tagged(id) => named("history.tagged", tag(*id)),
        ChangeKind::Untagged(id) => named("history.untagged", tag(*id)),
        ChangeKind::StepAdded { text, .. } => named("history.step_added", text),
        ChangeKind::StepRenamed { from, to, .. } => from_to("history.step_renamed", from, to),
        ChangeKind::StepRemoved { text, .. } => named("history.step_removed", text),
        ChangeKind::StepDone { text, .. } => named("history.step_done", text),
        ChangeKind::StepReopened { text, .. } => named("history.step_reopened", text),
        ChangeKind::SubtaskAdded(key) => named("history.subtask_added", key),
        ChangeKind::SubtaskRemoved(key) => named("history.subtask_removed", key),
        ChangeKind::Copied(key) => named("history.copied", key),
        ChangeKind::Dates { from, to } => sentence_on_dates(*from, *to, data.now()),
        ChangeKind::StepOwner { text, from, to, .. } => match (from, to) {
            (_, Some(to)) => text_with_all(
                "history.step_owner_set",
                &[("to", &object(*to, data)), ("name", text)],
            ),
            (Some(from), None) => text_with_all(
                "history.step_owner_cleared",
                &[("from", &object(*from, data)), ("name", text)],
            ),
            (None, None) => SharedString::default(),
        },
        ChangeKind::StepDue { text, to, .. } => match to {
            Some(to) => text_with_all(
                "history.step_due_set",
                &[("to", &due_date_label(*to, data.now())), ("name", text)],
            ),
            None => named("history.step_due_cleared", text),
        },
        ChangeKind::Whole { .. }
        | ChangeKind::Project { .. }
        | ChangeKind::Helpers { .. }
        | ChangeKind::Relation { .. } => sentence_among_tasks(what, data),
        ChangeKind::Field { id, from, to } => sentence_on_field(*id, [from, to], data),
        ChangeKind::Repeat { to: Some(to), .. } => {
            let rhythm = repeat_label(*to).to_lowercase();
            text_with("history.repeats", "to", &rhythm)
        }
        ChangeKind::Repeat { to: None, .. } => text("history.no_repeat"),
        ChangeKind::Repeated(key) => named("history.repeated", key),
        ChangeKind::FromTemplate(name) => named("history.from_template", name),
    }
}

fn sentence_on_field(
    id: FieldId,
    values: [&Option<FieldValue>; 2],
    data: &Workspace,
) -> SharedString {
    let Some(field) = data.field(id) else {
        return SharedString::default();
    };
    let [from, to] = values.map(|value| {
        let value = value.as_ref();
        value.map(|value| field_value_label(field, value, data))
    });
    let name = ("name", &*field.name);
    match (from, to) {
        (_, Some(_)) if field.kind == FieldKind::Checkbox => {
            text_with_all("history.field_checked", &[name])
        }
        (_, None) if field.kind == FieldKind::Checkbox => {
            text_with_all("history.field_unchecked", &[name])
        }
        (Some(from), Some(to)) => {
            let words = [name, ("from", &*from), ("to", &*to)];
            text_with_all("history.field_changed", &words)
        }
        (None, Some(to)) => text_with_all("history.field_set", &[name, ("to", &*to)]),
        (Some(from), None) => text_with_all("history.field_cleared", &[name, ("from", &*from)]),
        (None, None) => SharedString::default(),
    }
}

/// Names only the date that changed. A task that moved as a whole changes both.
fn sentence_on_dates(from: Dates, to: Dates, now: Moment) -> SharedString {
    let start = |dates: Dates| dates.start.map(|start| date_label(start, now));
    let due = |dates: Dates| dates.due.map(|due| due_date_label(due, now));
    let one = |before: Option<SharedString>, after: Option<SharedString>, keys: [&str; 3]| {
        let [set, changed, cleared] = keys;
        match (before, after) {
            (Some(from), Some(to)) => from_to(changed, &from, &to),
            (None, Some(to)) => text_with(set, "to", &to),
            (Some(from), None) => text_with(cleared, "from", &from),
            (None, None) => SharedString::default(),
        }
    };
    if from.start == to.start {
        let keys = [
            "history.due_set",
            "history.due_changed",
            "history.due_cleared",
        ];
        return one(due(from), due(to), keys);
    }
    if from.due == to.due {
        let keys = [
            "history.start_set",
            "history.start_changed",
            "history.start_cleared",
        ];
        return one(start(from), start(to), keys);
    }
    let both = |dates: Dates| {
        let days = [start(dates), due(dates)].into_iter().flatten();
        let days = days.map(String::from).collect::<Vec<_>>().join(" – ");
        if days.is_empty() {
            text("task.no_due").to_string()
        } else {
            days
        }
    };
    from_to("history.dates_changed", &both(from), &both(to))
}

/// The same for what a task has to do with others.
fn sentence_among_tasks(what: &ChangeKind, data: &Workspace) -> SharedString {
    let place = |it: &KeyIn| key_in(it, data);
    let people = |ids: &[MemberId]| {
        let names = ids.iter().map(|id| object(*id, data));
        names.collect::<Vec<_>>().join(", ")
    };
    match what {
        ChangeKind::Whole { from, to } => match (from, to) {
            (Some(from), Some(to)) => from_to("history.whole_changed", from, to),
            (None, Some(to)) => text_with("history.joined", "to", to),
            (Some(from), None) => text_with("history.left", "from", from),
            (None, None) => SharedString::default(),
        },
        ChangeKind::Project { from, to } => from_to("history.project", &place(from), &place(to)),
        ChangeKind::Helpers { from, to } => match (from.is_empty(), to.is_empty()) {
            (true, _) => text_with("history.helpers_set", "to", &people(to)),
            (false, true) => text_with("history.helpers_cleared", "from", &people(from)),
            (false, false) => from_to("history.helpers_changed", &people(from), &people(to)),
        },
        ChangeKind::Relation { other, to, .. } => {
            let key = match to {
                Some(Relation::BlockedBy) => "history.blocked_by",
                Some(Relation::Blocks) => "history.blocks",
                Some(Relation::Related) => "history.related",
                None => "history.unrelated",
            };
            text_with(key, "name", other)
        }
        _ => SharedString::default(),
    }
}

/// A project with the key that a task has there.
pub(crate) fn key_in(it: &KeyIn, data: &Workspace) -> String {
    let name = data.project(it.project).map_or("", |project| &project.name);
    format!("{name} ({})", it.key)
}

pub(crate) fn from_to(key: &str, from: &str, to: &str) -> SharedString {
    text_with(key, "from", from).replace("%{to}", to).into()
}

#[cfg(test)]
mod tests {
    use inupm_domain::{Due, ProjectId, Repeat, TaskId, TaskStatus, mock};

    use super::*;

    #[test]
    fn a_handoff_reads_from_the_side_of_whoever_did_it() {
        let data = mock::workspace();
        let (me, rani, dewi) = (data.me(), MemberId(2), MemberId(3));
        let say = |by, from, to| {
            let what = ChangeKind::Owner { from, to };
            change_sentence(by, &what, &data).to_string()
        };
        assert_eq!(say(rani, rani, me), "handed the task to you");
        assert_eq!(say(rani, dewi, rani), "took the task over from Dewi");
        assert_eq!(say(me, rani, dewi), "moved the task from Rani to Dewi");
    }

    #[test]
    fn every_entry_is_a_full_sentence() {
        let mut data = mock::workspace();
        let (task, whole) = (TaskId(220), TaskId(207));
        data.set_helpers(task, &[MemberId(1), MemberId(2)]);
        data.set_parent(task, Some(whole)).expect("it can join");
        data.set_relation(task, whole, Some(Relation::Blocks))
            .expect("they are not related yet");
        data.move_to_project(task, ProjectId(2))
            .expect("another project");
        let step = data
            .task(task)
            .map(|task| task.steps.first().map(|step| step.id));
        assert_eq!(step, Some(None));
        data.add_step(task, "Cek ulang");
        let step = data.task(task).expect("it exists").steps[0].id;
        for owner in [Some(MemberId(2)), None] {
            data.set_step_owner(task, step, owner);
            data.toggle_step(task, step);
        }
        for due in [Some(Due::on(101)), None] {
            data.set_step_due(task, step, due);
            data.toggle_step(task, step);
        }
        let start = |day| Some(Moment::new(day, 0, 0));
        for dates in [
            Dates {
                start: start(95),
                due: Some(Due::on(100)),
            },
            Dates {
                start: start(96),
                due: Some(Due::on(100)),
            },
            Dates {
                start: None,
                due: Some(Due::on(100)),
            },
            Dates {
                start: None,
                due: None,
            },
        ] {
            data.set_task_dates(task, dates);
            data.toggle_step(task, step);
        }
        let copy = data.duplicate_task(task, "Lagi", false)[0];
        let project = data.task(copy).expect("it exists").project;
        for (kind, values) in [
            (FieldKind::Text, [Some(FieldValue::Text("a".into())), None]),
            (FieldKind::Checkbox, [Some(FieldValue::Checked), None]),
        ] {
            let name = format!("{kind:?}");
            let field = data.add_field(project, &name, kind).expect("a free name");
            for value in values {
                assert!(data.set_task_field(copy, field, value));
                data.toggle_step(copy, step);
            }
        }
        data.set_task_repeat(copy, Some(Repeat::WorkDays));
        data.set_task_status(copy, TaskStatus::InReview);
        data.set_task_status(copy, TaskStatus::Done);
        let next = data.next_of(copy).expect("the next one").id;
        data.set_task_repeat(next, None);
        let template = data.templates(ProjectId(3)).next().expect("one").id;
        let made = data.use_template(template)[0];
        let ids = [TaskId(214), TaskId(1046), task, whole, copy, next, made];
        let tasks = ids.map(|id| data.task(id).expect("it exists"));
        for change in tasks.iter().flat_map(|task| &task.history) {
            let words = change_sentence(change.by, &change.what, &data);
            assert!(!words.is_empty());
            assert!(!words.contains("%{"), "{words}");
        }
    }
}
