//! Who a project is for, when it should be done, how people say it goes, and how
//! much of its work is finished.

use std::{collections::HashMap, sync::Arc};

use inupm_protocol::limits;

use crate::{Capability, GoalStatus, ProjectId, TaskStatus, Workspace, codec::stored};

/// No calendar here goes further.
const LAST_DAY: u32 = 100_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectFacts {
    /// Empty if it is for nobody in particular.
    pub client: Arc<str>,
    /// The day on which it should be done.
    pub deadline: Option<u32>,
    /// What people say. Nothing computes it.
    pub health: Option<GoalStatus>,
}

/// How much of the work of a project is finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub done: usize,
    pub total: usize,
    /// Unfinished tasks whose time has passed.
    pub late: usize,
    /// The deadline has passed, and not everything is finished.
    pub is_overdue: bool,
}

impl Workspace {
    /// Whether the current member may say who a project is for and how it goes.
    pub fn can_set_project_facts(&self, id: ProjectId) -> bool {
        self.offers(Capability::ProjectFacts)
            && self.can_manage_project(id)
            && self.is_project_open(id)
    }

    /// False if nothing changed.
    pub fn set_project_facts(&mut self, id: ProjectId, facts: ProjectFacts) -> bool {
        let client = limits::clean_title(&facts.client);
        let is_fine = limits::fits(&client, limits::PROJECT_CLIENT)
            && facts.deadline.is_none_or(|day| day < LAST_DAY);
        if !is_fine || !self.can_set_project_facts(id) {
            return false;
        }
        let facts = ProjectFacts {
            client: client.into(),
            ..facts
        };
        let mut projects = self.projects.iter_mut();
        let project = projects.find(|it| it.id == id && it.facts != facts);
        project.map(|project| project.facts = facts).is_some()
    }

    /// Every project that people share and the current member sees, also the
    /// archived ones. Numbers count what the page of the project lists.
    pub fn project_summaries(&self) -> Vec<ProjectSummary> {
        let projects = self.projects.iter().filter(|it| !it.is_private());
        let projects = projects.filter(|it| self.project(it.id).is_some());
        let mut all: Vec<_> = projects
            .map(|project| ProjectSummary {
                id: project.id,
                done: 0,
                total: 0,
                late: 0,
                is_overdue: false,
            })
            .collect();
        let places = all.iter().enumerate();
        let places: HashMap<_, _> = places.map(|(ix, it)| (it.id, ix)).collect();
        let now = self.now();
        for task in self.tasks() {
            if let Some(summary) = places.get(&task.project).and_then(|ix| all.get_mut(*ix)) {
                summary.total += 1;
                summary.done += usize::from(task.status == TaskStatus::Done);
                summary.late += usize::from(task.is_late(now));
            }
        }
        for summary in &mut all {
            let project = self.project(summary.id);
            let project = project.filter(|it| !it.is_archived);
            let deadline = project.and_then(|it| it.facts.deadline);
            let is_finished = summary.total > 0 && summary.done == summary.total;
            summary.is_overdue = !is_finished && deadline.is_some_and(|day| day < now.day());
        }
        all
    }
}

stored! {
    struct ProjectFacts { client, deadline, health } if (|it| {
        it.deadline.is_none_or(|day| day < LAST_DAY)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Access, Filter, Scope, Sort, mock, select};

    const PORTAL: ProjectId = ProjectId(1);
    const PERSONAL: ProjectId = ProjectId(4);

    fn facts(client: &str) -> ProjectFacts {
        ProjectFacts {
            client: client.into(),
            deadline: Some(90),
            health: Some(GoalStatus::OnTrack),
        }
    }

    fn summary(data: &Workspace, id: ProjectId) -> ProjectSummary {
        let all = data.project_summaries();
        *all.iter().find(|it| it.id == id).expect("a project")
    }

    #[test]
    fn a_client_is_one_clean_line() {
        let mut data = mock::workspace();
        assert!(data.set_project_facts(PORTAL, facts("  PT \n Sumber  Rejeki ")));
        let project = data.project(PORTAL).expect("the project");
        assert_eq!(project.facts, facts("PT Sumber Rejeki"));
        // The same again is no change.
        assert!(!data.set_project_facts(PORTAL, facts("PT Sumber Rejeki")));
        assert!(!data.set_project_facts(PORTAL, facts(&"x".repeat(81))));
        assert!(data.set_project_facts(PORTAL, ProjectFacts::default()));
    }

    #[test]
    fn only_open_projects_that_people_share_have_facts() {
        let mut data = mock::workspace();
        assert!(!data.set_project_facts(PERSONAL, facts("Saya")));
        assert!(data.set_project_archived(PORTAL, true));
        assert!(!data.set_project_facts(PORTAL, facts("PT Sumber Rejeki")));
        let me = data.me();
        let mut data = mock::workspace();
        let me = data.members.iter_mut().find(|it| it.id == me);
        me.expect("the current member").access = Access::Guest;
        assert!(!data.set_project_facts(PORTAL, facts("PT Sumber Rejeki")));
    }

    #[test]
    fn the_numbers_are_those_of_the_page() {
        let data = mock::workspace();
        for summary in data.project_summaries() {
            let scope = Scope::Project(summary.id);
            let tasks = select(&data, scope, &Filter::default(), Sort::Manual);
            assert_eq!(summary.total, tasks.len());
            assert_ne!(summary.id, PERSONAL);
        }
    }

    #[test]
    fn a_deadline_passes_only_while_something_is_left() {
        let mut data = mock::workspace();
        let today = data.now().day();
        let until = |deadline| ProjectFacts {
            deadline: Some(deadline),
            ..ProjectFacts::default()
        };
        data.set_project_facts(PORTAL, until(today));
        assert!(!summary(&data, PORTAL).is_overdue);
        data.set_project_facts(PORTAL, until(today - 1));
        assert!(summary(&data, PORTAL).is_overdue);
        let tasks = data.tasks().filter(|it| it.project == PORTAL);
        let tasks: Vec<_> = tasks.map(|it| it.id).collect();
        for id in tasks {
            data.set_task_status(id, TaskStatus::Done);
        }
        assert!(!summary(&data, PORTAL).is_overdue);
    }
}
