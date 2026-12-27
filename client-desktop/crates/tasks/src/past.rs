//! What a server says that happened to a task, in words.

use gpui_kit::SharedString;
use inupm_domain::{FieldValue, KeyIn, Past, PastChange, PastStage, PastValue, Workspace};
use inupm_ui::{status_label, text, text_with, text_with_all};

use crate::{
    change_sentence,
    labels::value_label,
    sentence::{from_to, key_in},
};

/// What was done, without who did it. Names are those of that time.
pub fn past_sentence(change: &PastChange, data: &Workspace) -> SharedString {
    let named = |key: &str, name: &str| text_with(key, "name", name);
    let task = |key: &Option<_>| match key {
        Some(key) => SharedString::from(key),
        None => text("history.unseen_task"),
    };
    let place = |it: &Option<KeyIn>| match it {
        Some(it) => key_in(it, data).into(),
        None => text("history.unseen_project"),
    };
    match &change.what {
        Past::Plain(kind) => change_sentence(change.by, kind, data),
        Past::Copied(key) => named("history.copied", &task(key)),
        Past::Repeated(key) => named("history.repeated", &task(key)),
        Past::Stage { from, to } => from_to("history.status", &stage(from), &stage(to)),
        Past::Tagged(name) => named("history.tagged", name),
        Past::Untagged(name) => named("history.untagged", name),
        Past::Part { is_new, key } => match (is_new, key) {
            (true, Some(key)) => named("history.subtask_added", key),
            (true, None) => text("history.part_added"),
            (false, Some(key)) => named("history.subtask_removed", key),
            (false, None) => text("history.part_removed"),
        },
        Past::Whole {
            was_part,
            is_part,
            from,
            to,
        } => match (was_part, is_part) {
            (true, true) => from_to("history.whole_changed", &task(from), &task(to)),
            (_, true) => text_with("history.joined", "to", &task(to)),
            (_, false) => text_with("history.left", "from", &task(from)),
        },
        Past::Project { from, to } => from_to("history.project", &place(from), &place(to)),
        Past::Field { name, from, to } => field(name, from.as_ref(), to.as_ref(), data),
        Past::Repeats => text("history.repeats_somehow"),
        Past::Unknown => text("history.unknown"),
    }
}

fn stage(stage: &PastStage) -> SharedString {
    match &stage.name {
        Some(name) => name.into(),
        None => status_label(stage.kind),
    }
}

fn field(
    name: &str,
    from: Option<&PastValue>,
    to: Option<&PastValue>,
    data: &Workspace,
) -> SharedString {
    let is_check =
        |it: Option<&PastValue>| matches!(it, Some(PastValue::Value(FieldValue::Checked)));
    let label = |value: &PastValue| match value {
        PastValue::Option(name) => name.into(),
        PastValue::Value(value) => value_label(value, data),
    };
    let name = ("name", name);
    match (from, to) {
        (_, to) if is_check(to) => text_with_all("history.field_checked", &[name]),
        (from, None) if is_check(from) => text_with_all("history.field_unchecked", &[name]),
        (Some(from), Some(to)) => {
            let words = [name, ("from", &*label(from)), ("to", &*label(to))];
            text_with_all("history.field_changed", &words)
        }
        (None, Some(to)) => text_with_all("history.field_set", &[name, ("to", &*label(to))]),
        (Some(from), None) => {
            text_with_all("history.field_cleared", &[name, ("from", &*label(from))])
        }
        (None, None) => SharedString::default(),
    }
}

#[cfg(test)]
mod tests {
    use inupm_domain::{ChangeKind, MemberId, ProjectId, TaskId, TaskStatus, mock};

    use super::*;

    #[test]
    fn what_is_out_of_sight_is_never_named_and_never_left_blank() {
        let data = mock::workspace();
        let stage = |name: Option<&str>| PastStage {
            kind: TaskStatus::Done,
            name: name.map(Into::into),
        };
        let checked = Some(PastValue::Value(FieldValue::Checked));
        let field = |from, to| Past::Field {
            name: "Lunas".into(),
            from,
            to,
        };
        let seen = KeyIn {
            project: ProjectId(1),
            key: "PRB-4".into(),
        };
        let whole = |was_part, is_part| Past::Whole {
            was_part,
            is_part,
            from: None,
            to: None,
        };
        let all = [
            Past::Plain(ChangeKind::Created),
            Past::Copied(None),
            Past::Repeated(None),
            Past::Stage {
                from: stage(None),
                to: stage(Some("Selesai dicek")),
            },
            Past::Tagged("gudang".into()),
            Past::Part {
                is_new: true,
                key: None,
            },
            Past::Part {
                is_new: false,
                key: None,
            },
            whole(false, true),
            whole(true, true),
            whole(true, false),
            Past::Project {
                from: None,
                to: Some(seen),
            },
            field(None, checked.clone()),
            field(checked, None),
            field(None, Some(PastValue::Option("Tunai".into()))),
            Past::Repeats,
            Past::Unknown,
        ];
        for what in all {
            let change = PastChange {
                task: TaskId(1),
                number: 1,
                by: MemberId(2),
                at: data.now(),
                what,
            };
            let words = past_sentence(&change, &data);
            assert!(!words.is_empty(), "{change:?}");
            assert!(!words.contains("%{"), "{words}");
            assert!(!words.contains("history."), "{words}");
            assert!(!words.ends_with(' ') && !words.contains("  "), "{words}");
        }
    }
}
