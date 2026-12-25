//! What someone chose on a page of tasks besides its filters: the days on
//! screen, and the groups that are folded.

use gpui_kit::{App, Context};
use inupm_domain::{Group, Horizon, MemberId, Priority, StageId, TagId, TaskStatus, Workspace};
use inupm_ui::{Chosen, code_of, value_of};

use super::TasksView;

/// Folded groups that are kept.
const FOLDS: usize = 80;

const STATUSES: [(&str, TaskStatus); 5] = [
    ("not-started", TaskStatus::NotStarted),
    ("in-progress", TaskStatus::InProgress),
    ("in-review", TaskStatus::InReview),
    ("blocked", TaskStatus::Blocked),
    ("done", TaskStatus::Done),
];

const PRIORITIES: [(&str, Priority); 3] = [
    ("normal", Priority::Normal),
    ("high", Priority::High),
    ("urgent", Priority::Urgent),
];

const HORIZONS: [(&str, Horizon); 6] = [
    ("late", Horizon::Late),
    ("today", Horizon::Today),
    ("this-week", Horizon::ThisWeek),
    ("later", Horizon::Later),
    ("no-date", Horizon::NoDate),
    ("done", Horizon::Done),
];

fn write_group(group: Group) -> Option<String> {
    let (kind, code) = match group {
        Group::Stage(id) => ("stage", id.0.to_string()),
        Group::Status(status) => ("status", code_of(&STATUSES, &status)?.to_owned()),
        Group::Owner(id) => ("owner", id.0.to_string()),
        Group::Priority(it) => ("priority", code_of(&PRIORITIES, &it)?.to_owned()),
        Group::Tag(None) => ("tag", "none".to_owned()),
        Group::Tag(Some(id)) => ("tag", id.0.to_string()),
        Group::Due(horizon) => ("due", code_of(&HORIZONS, &horizon)?.to_owned()),
    };
    Some(format!("{kind}-{code}"))
}

/// `None` also for a group that is gone.
fn read_group(words: &str, data: &Workspace) -> Option<Group> {
    let (kind, code) = words.split_once('-')?;
    match kind {
        "stage" => {
            let id = StageId(code.parse().ok()?);
            data.is_stage_live(id).then_some(Group::Stage(id))
        }
        "status" => value_of(&STATUSES, code).map(Group::Status),
        "owner" => {
            let id = MemberId(code.parse().ok()?);
            data.member(id).map(|_| Group::Owner(id))
        }
        "priority" => value_of(&PRIORITIES, code).map(Group::Priority),
        "tag" if code == "none" => Some(Group::Tag(None)),
        "tag" => {
            let id = TagId(code.parse().ok()?);
            let is_living = data.living_tags(&[id]) == [id];
            is_living.then_some(Group::Tag(Some(id)))
        }
        "due" => value_of(&HORIZONS, code).map(Group::Due),
        _ => None,
    }
}

impl TasksView {
    pub(crate) fn is_folded(&self, group: Group) -> bool {
        self.folded.contains(&group)
    }

    pub(crate) fn toggle_fold(&mut self, group: Group, cx: &mut Context<Self>) {
        if self.is_folded(group) {
            self.folded.retain(|other| *other != group);
        } else {
            self.folded.push(group);
        }
        self.arrange(cx);
    }

    pub(super) fn tell(&self, cx: &App) -> Chosen {
        let mut chosen = Chosen::default();
        let today = self.workspace.read(cx).now().day();
        self.month.tell(today, &mut chosen);
        self.timeline.tell(today, &mut chosen);
        let folds = self.folded.iter().copied().filter_map(write_group);
        for fold in folds.take(FOLDS) {
            chosen.add("fold", fold);
        }
        chosen
    }

    pub(super) fn follow(&mut self, chosen: &Chosen, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let today = data.now().day();
        self.folded.clear();
        for group in chosen.all("fold").filter_map(|it| read_group(it, data)) {
            if self.folded.len() < FOLDS && !self.folded.contains(&group) {
                self.folded.push(group);
            }
        }
        self.month.choose_again(chosen, today);
        self.timeline.choose_again(chosen, today);
        self.arrange(cx);
    }
}

#[cfg(test)]
mod tests {
    use inupm_domain::mock;

    use super::*;

    #[test]
    fn every_kind_of_group_is_written_and_read() {
        let data = mock::workspace();
        let project = data.projects().first().expect("a project").id;
        let stage = data.stages(project).next().expect("a status").id;
        let tag = data.used_tags().first().expect("a tag").id;
        let mut groups = vec![
            Group::Stage(stage),
            Group::Owner(data.me()),
            Group::Tag(None),
            Group::Tag(Some(tag)),
        ];
        groups.extend(STATUSES.map(|(_, it)| Group::Status(it)));
        groups.extend(PRIORITIES.map(|(_, it)| Group::Priority(it)));
        groups.extend(HORIZONS.map(|(_, it)| Group::Due(it)));
        for group in groups {
            let words = write_group(group).expect("words");
            assert_eq!(read_group(&words, &data), Some(group), "{words}");
        }
    }

    #[test]
    fn a_group_that_is_gone_is_left_out() {
        let data = mock::workspace();
        for words in [
            "stage-99999",
            "owner-99999",
            "tag-99999",
            "due-x",
            "stage",
            "x-1",
        ] {
            assert_eq!(read_group(words, &data), None, "{words}");
        }
    }
}
