//! How a project is doing in plain words, for a mail or a chat elsewhere.

use inupm_domain::{
    Capability, Concern, MemberId, Moment, ProjectFacts, ProjectId, Task, TaskId, Workspace,
};
use inupm_ui::{full_date_label, goal_status_label, text, text_with, text_with_all};

use crate::{overview::NAMED, parts};

/// What somebody last said about how the project goes.
#[derive(Clone, Copy)]
pub struct LastUpdate<'a> {
    pub by: MemberId,
    pub at: Moment,
    pub note: &'a str,
}

/// Says only what the current member sees. Every day has its date, because
/// nobody knows when this is read. `None` without such a project.
pub fn project_report(data: &Workspace, id: ProjectId, last: Option<LastUpdate>) -> Option<String> {
    let project = data.project(id)?;
    let overview = data.overview(id);
    let today = full_date_label(data.now());
    let title = [("name", &*project.name), ("date", &today)];
    let mut lines = vec![text_with_all("project_report.title", &title).to_string()];
    let is_finished = overview.total > 0 && overview.done == overview.total;
    let can_be_late = !is_finished && !project.is_archived;
    lines.extend(facts(&project.facts, data.now(), can_be_late));
    if overview.total == 0 {
        lines.push(text("overview.no_tasks").to_string());
    } else {
        let done = overview.done.to_string();
        let total = overview.total.to_string();
        let counts = [("done", &*done), ("total", &*total)];
        let words = text_with_all("overview.done_of", &counts);
        lines.push(line("overview.progress", &words));
    }
    let week = overview.weeks.last().filter(|it| it.finished > 0);
    if let Some(week) = week.filter(|_| data.offers(Capability::TaskHistory)) {
        lines.push(line("project_report.finished", &week.finished.to_string()));
    }
    let concerns = overview.concerns.iter().filter(|(_, it)| !it.is_empty());
    let concerns = concerns.map(|(concern, tasks)| named(data, *concern, tasks));
    let mut parts = vec![lines.join("\n")];
    parts.extend(concerns);
    if overview.total > 0 && parts.len() == 1 {
        parts.push(text("overview.all_calm").to_string());
    }
    if let Some(LastUpdate { by, at, note }) = last {
        let name = data.member(by).map_or_default(|it| it.name.to_string());
        let day = full_date_label(at);
        let said = [("name", &*name), ("date", &day)];
        let heading = text_with_all("project_report.last_update", &said);
        parts.push(format!("{heading}\n{note}"));
    }
    Some(parts.join("\n\n"))
}

fn line(name: &str, words: &str) -> String {
    format!("{}: {words}", text(name))
}

fn facts(facts: &ProjectFacts, now: Moment, can_be_late: bool) -> Vec<String> {
    let said = |name, words: &str| (!words.is_empty()).then(|| line(name, words));
    let deadline = facts.deadline.map(|day| {
        let date = full_date_label(Moment::new(day, 12, 0));
        if can_be_late && day < now.day() {
            let words = text_with("project_report.passed", "date", &date);
            return line("project.deadline", &words);
        }
        line("project.deadline", &date)
    });
    let health = facts
        .health
        .map(|it| line("project.health", &goal_status_label(Some(it))));
    let client = said("project.client", &facts.client);
    let category = said("project.category", &facts.category);
    let all = [client, category, health, deadline];
    all.into_iter().flatten().collect()
}

/// The first tasks of a concern, as many as the page names.
fn named(data: &Workspace, concern: Concern, tasks: &[TaskId]) -> String {
    let heading = text(match concern {
        Concern::Blocked => "status.blocked",
        Concern::Late => "task.group_late",
        Concern::ThisWeek => "project_report.this_week",
    });
    let mut lines = vec![format!("{heading} ({})", tasks.len())];
    let first = tasks.iter().take(NAMED).filter_map(|id| data.task(*id));
    lines.extend(first.map(|task| described(data, concern, task)));
    let others = tasks.len().saturating_sub(NAMED);
    if others > 0 {
        lines.push(text_with("project_report.others", "count", &others.to_string()).to_string());
    }
    lines.join("\n")
}

fn described(data: &Workspace, concern: Concern, task: &Task) -> String {
    let owner = data.member(task.owner).map(|it| it.name.to_string());
    let due = task.due.map(|due| {
        let day = full_date_label(due.moment());
        text_with("project_report.due", "date", &day).to_string()
    });
    let waits = parts::waits_for(task, data).filter(|_| concern == Concern::Blocked);
    let more = [owner, due, waits.map(|it| it.to_string())];
    let more: Vec<_> = more.into_iter().flatten().collect();
    format!("- {} {} ({})", task.key, task.title, more.join("; "))
}

#[cfg(test)]
mod tests {
    use inupm_domain::{GoalStatus, mock};

    use super::*;

    const PORTAL: ProjectId = ProjectId(1);

    #[test]
    fn it_says_what_the_page_says() {
        let mut data = mock::workspace();
        let yesterday = data.now().day() - 1;
        data.set_project_facts(
            PORTAL,
            ProjectFacts {
                client: "PT Maju".into(),
                category: "".into(),
                deadline: Some(yesterday),
                health: Some(GoalStatus::AtRisk),
            },
        );
        let last = LastUpdate {
            by: data.me(),
            at: data.now(),
            note: "Rak terlambat.\nDatang Senin.",
        };
        let report = project_report(&data, PORTAL, Some(last)).expect("a report");
        let project = data.project(PORTAL).expect("it");
        let first = report.lines().next().expect("a title");
        assert!(first.contains(&*project.name) && first.contains(&*full_date_label(data.now())));
        let date = full_date_label(Moment::new(yesterday, 12, 0));
        let passed = text_with("project_report.passed", "date", &date);
        for words in [
            line("project.client", "PT Maju"),
            line("project.deadline", &passed),
            line(
                "project.health",
                &goal_status_label(Some(GoalStatus::AtRisk)),
            ),
        ] {
            assert!(report.lines().any(|it| it == words), "{words}\n{report}");
        }
        // What nobody said is left out.
        let category = text("project.category");
        assert!(!report.lines().any(|it| it.starts_with(&*category)));
        assert!(report.ends_with("\nRak terlambat.\nDatang Senin."));
        assert!(!report.contains("%{"), "{report}");

        let concerns = data.overview(PORTAL).concerns;
        let wanted: usize = concerns.iter().map(|(_, it)| it.len().min(NAMED)).sum();
        let tasks = report.lines().filter(|it| it.starts_with("- "));
        assert_eq!(tasks.count(), wanted);
        assert!(wanted > 0);
    }

    #[test]
    fn a_long_list_is_cut_and_counted() {
        let data = mock::workspace();
        let tasks: Vec<_> = data.tasks().map(|it| it.id).take(NAMED + 3).collect();
        let words = named(&data, Concern::Late, &tasks);
        assert_eq!(words.lines().count(), 1 + NAMED + 1);
        assert!(
            words
                .lines()
                .next()
                .is_some_and(|it| it.ends_with(&format!("({})", NAMED + 3)))
        );
        let others = text_with("project_report.others", "count", "3");
        assert_eq!(words.lines().next_back(), Some(&*others));
    }

    #[test]
    fn nobody_reports_what_is_not_there() {
        assert_eq!(
            project_report(&mock::workspace(), ProjectId(999), None),
            None
        );
    }
}
