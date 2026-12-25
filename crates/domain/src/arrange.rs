//! Which tasks a page shows, in what order, and under which heading.

use std::cmp::Reverse;

use crate::{
    Filter, Grouping, MemberId, Moment, Priority, Scope, Sort, StageId, TagId, Task, TaskDraft,
    TaskId, TaskStatus, Workspace, views::last_day_of_week,
};

/// When work is due, seen from today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Horizon {
    Late,
    Today,
    ThisWeek,
    Later,
    NoDate,
    Done,
}

impl Horizon {
    const ALL: [Self; 6] = [
        Self::Late,
        Self::Today,
        Self::ThisWeek,
        Self::Later,
        Self::NoDate,
        Self::Done,
    ];

    fn of(task: &Task, now: Moment) -> Self {
        if task.status == TaskStatus::Done {
            return Self::Done;
        }
        let Some(due) = task.due else {
            return Self::NoDate;
        };
        match due.day() {
            day if day < now.day() => Self::Late,
            day if day == now.day() => Self::Today,
            day if day <= last_day_of_week(now) => Self::ThisWeek,
            _ => Self::Later,
        }
    }
}

/// What the tasks under one heading or in one column have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// A status of one project.
    Stage(StageId),
    /// A kind of status, where the tasks come from several projects.
    Status(TaskStatus),
    Owner(MemberId),
    Priority(Priority),
    /// The first tag of a task, so that each task appears once.
    Tag(Option<TagId>),
    Due(Horizon),
}

impl Group {
    /// The group that a task is in.
    fn of(task: &Task, data: &Workspace, scope: Scope, grouping: Grouping) -> Self {
        match (grouping, scope) {
            (Grouping::Status, Scope::Mine | Scope::Channel(_)) => Self::Status(task.status),
            (Grouping::Status, Scope::Project(_)) => Self::Stage(task.stage()),
            (Grouping::Owner, _) => Self::Owner(task.owner),
            (Grouping::Priority, _) => Self::Priority(task.priority),
            (Grouping::Tag, _) => Self::Tag(data.tags_on(task).first().copied()),
            (Grouping::Due, _) => Self::Due(Horizon::of(task, data.now())),
        }
    }

    /// Whether the work in it is finished.
    pub fn is_done(self, data: &Workspace) -> bool {
        match self {
            Self::Status(kind) => kind == TaskStatus::Done,
            Self::Stage(id) => data
                .stage(id)
                .is_some_and(|stage| stage.kind == TaskStatus::Done),
            Self::Due(horizon) => horizon == Horizon::Done,
            _ => false,
        }
    }

    /// Makes a new task start out in the group.
    pub fn fill(self, draft: &mut TaskDraft, data: &Workspace) {
        match self {
            Self::Stage(id) => {
                if let Some(stage) = data.stage(id) {
                    (draft.status, draft.stage) = (stage.kind, Some(id));
                }
            }
            Self::Status(kind) => (draft.status, draft.stage) = (kind, None),
            Self::Owner(owner) => draft.owner = owner,
            Self::Priority(priority) => draft.priority = priority,
            Self::Tag(tag) => draft.tags = tag.into_iter().collect(),
            Self::Due(_) => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Heading { group: Group, count: usize },
    Task(TaskId),
}

/// Whether a page is about a task. Work that you help with is yours too.
pub fn covers(scope: Scope, task: &Task, data: &Workspace) -> bool {
    match scope {
        Scope::Mine => task.is_worked_on_by(data.me()) && data.can_change_task(task.id),
        Scope::Project(project) => task.project == project,
        Scope::Channel(chat) => data.is_task_of_channel(chat, task.id),
    }
}

/// Every task that a page is about.
fn on_page(data: &Workspace, scope: Scope) -> Vec<&Task> {
    if let Scope::Channel(chat) = scope {
        // Asking for each task alone would read every message each time.
        let tasks = data.tasks_of_channel(chat).into_iter();
        return tasks.filter_map(|id| data.task(id)).collect();
    }
    let tasks = data.tasks();
    tasks.filter(|task| covers(scope, task, data)).collect()
}

/// The tasks of a page in display order.
pub fn select<'a>(
    workspace: &'a Workspace,
    scope: Scope,
    filter: &Filter,
    sort: Sort,
) -> Vec<&'a Task> {
    let mut tasks = on_page(workspace, scope);
    tasks.retain(|task| filter.fits(task, workspace));
    let due = |task: &&Task| (task.due.is_none(), task.due);
    match sort {
        Sort::Due => tasks.sort_by_key(due),
        Sort::Priority => tasks.sort_by_key(|task| Reverse(task.priority)),
        Sort::Manual => {}
    }
    tasks
}

/// The groups of a page in display order, also those without a task. People and
/// tags appear only if the page has something of theirs, whatever the filter
/// leaves of it.
pub fn groups(data: &Workspace, scope: Scope, grouping: Grouping) -> Vec<Group> {
    let on_page = || on_page(data, scope).into_iter();
    match (grouping, scope) {
        (Grouping::Status, Scope::Mine | Scope::Channel(_)) => {
            TaskStatus::ALL.map(Group::Status).to_vec()
        }
        (Grouping::Status, Scope::Project(project)) => {
            let stages = data.stages(project);
            stages.map(|stage| Group::Stage(stage.id)).collect()
        }
        (Grouping::Owner, _) => {
            let mut people: Vec<_> = on_page().map(|task| task.owner).collect();
            // You come first, and the others by name.
            people.sort_by_cached_key(|id| {
                let name = data.member(*id).map(|member| member.name.to_lowercase());
                (*id != data.me(), name, *id)
            });
            people.dedup();
            people.into_iter().map(Group::Owner).collect()
        }
        (Grouping::Priority, _) => Priority::ALL.map(Group::Priority).to_vec(),
        (Grouping::Tag, _) => {
            let used: Vec<TagId> = on_page().flat_map(|task| data.tags_on(task)).collect();
            let tags = data.used_tags().into_iter().map(|tag| tag.id);
            let tags = tags.filter(|tag| used.contains(tag)).map(Some);
            tags.chain([None]).map(Group::Tag).collect()
        }
        (Grouping::Due, _) => Horizon::ALL.map(Group::Due).to_vec(),
    }
}

/// The tasks of every group, in the order of [`groups`].
pub fn grouped(
    data: &Workspace,
    tasks: &[&Task],
    scope: Scope,
    grouping: Grouping,
) -> Vec<(Group, Vec<TaskId>)> {
    let groups = groups(data, scope, grouping);
    let mut groups: Vec<_> = groups.into_iter().map(|it| (it, Vec::new())).collect();
    for task in tasks {
        let own = Group::of(task, data, scope, grouping);
        if let Some((_, members)) = groups.iter_mut().find(|(group, _)| *group == own) {
            members.push(task.id);
        }
    }
    groups
}

/// Rows of the list: a heading for every group that has tasks, then its tasks
/// unless the group is folded.
pub fn rows(
    data: &Workspace,
    tasks: &[&Task],
    (scope, grouping): (Scope, Grouping),
    folded: &[Group],
) -> Vec<Row> {
    let mut rows = Vec::with_capacity(tasks.len() + 8);
    for (group, members) in grouped(data, tasks, scope, grouping) {
        if members.is_empty() {
            continue;
        }
        let count = members.len();
        rows.push(Row::Heading { group, count });
        if !folded.contains(&group) {
            rows.extend(members.into_iter().map(Row::Task));
        }
    }
    rows
}

impl Workspace {
    /// Gives a task what the others in a group have in common. Days belong to
    /// the calendar, so nothing changes for those.
    pub fn put_in_group(&mut self, id: TaskId, group: Group) -> bool {
        match group {
            Group::Stage(stage) => self.set_task_stage(id, stage),
            Group::Status(kind) => self.set_task_status(id, kind),
            Group::Owner(owner) => self.set_task_owner(id, owner),
            Group::Priority(priority) => self.set_task_priority(id, priority),
            Group::Tag(tag) => self.set_first_tag(id, tag),
            Group::Due(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProjectId, mock};

    const PROJECT: Scope = Scope::Project(ProjectId(1));

    fn page<'a>(data: &'a Workspace, filter: &Filter) -> Vec<&'a Task> {
        select(data, PROJECT, filter, Sort::Manual)
    }

    #[test]
    fn the_page_of_a_channel_groups_by_kind_of_status() {
        let mut data = mock::workspace();
        let chat = crate::ConversationId(4);
        let scope = Scope::Channel(chat);
        data.set_channel_project(chat, Some(ProjectId(1)));
        let shown = select(&data, scope, &Filter::default(), Sort::Due);
        let ids: Vec<_> = shown.iter().map(|task| task.id).collect();
        assert_ne!(ids, []);
        assert!(ids.iter().all(|id| data.is_task_of_channel(chat, *id)));
        // Projects may name their stages differently, so kinds are the groups.
        let groups = groups(&data, scope, Grouping::Status);
        assert_eq!(groups, TaskStatus::ALL.map(Group::Status));
    }

    #[test]
    fn a_heading_counts_its_tasks_even_when_folded() {
        let workspace = mock::workspace();
        let tasks = page(&workspace, &Filter::default());
        let by = (PROJECT, Grouping::Status);
        let open = rows(&workspace, &tasks, by, &[]);
        let done = Group::Stage(workspace.stage_for(ProjectId(1), TaskStatus::Done));
        assert!(done.is_done(&workspace));
        let folded = rows(&workspace, &tasks, by, &[done]);

        let count = |rows: &[Row]| {
            rows.iter().find_map(|row| match row {
                Row::Heading { group, count } if *group == done => Some(*count),
                _ => None,
            })
        };
        let is_done = |task: &&&Task| task.status == TaskStatus::Done;
        let expected = tasks.iter().filter(is_done).count();
        assert_eq!(count(&open), Some(expected));
        assert_eq!(count(&folded), Some(expected));
        assert_eq!(folded.len(), open.len() - expected);
    }

    #[test]
    fn my_tasks_start_with_late_work_and_end_with_finished_work() {
        let workspace = mock::workspace();
        let sort = Sort::first(Scope::Mine);
        let tasks = select(&workspace, Scope::Mine, &Filter::default(), sort);
        let me = workspace.me();
        assert!(tasks.iter().all(|task| task.is_worked_on_by(me)));
        assert!(tasks.iter().any(|task| task.owner != me));

        let by = (Scope::Mine, Grouping::first(Scope::Mine));
        let headings: Vec<Horizon> = rows(&workspace, &tasks, by, &[])
            .into_iter()
            .filter_map(|row| match row {
                Row::Heading {
                    group: Group::Due(horizon),
                    ..
                } => Some(horizon),
                _ => None,
            })
            .collect();
        assert_eq!(headings.first(), Some(&Horizon::Late));
        assert!(headings.is_sorted());
    }

    #[test]
    fn every_grouping_shows_each_task_once() {
        let workspace = mock::workspace();
        for scope in [PROJECT, Scope::Mine] {
            let tasks = select(&workspace, scope, &Filter::default(), Sort::Manual);
            for grouping in Grouping::ALL {
                let groups = grouped(&workspace, &tasks, scope, grouping);
                let mut shown: Vec<_> = groups.into_iter().flat_map(|(_, ids)| ids).collect();
                let mut wanted: Vec<_> = tasks.iter().map(|task| task.id).collect();
                shown.sort_unstable();
                wanted.sort_unstable();
                assert_eq!(shown, wanted, "{grouping:?}");
            }
        }
    }

    #[test]
    fn a_group_gives_a_task_what_it_stands_for() {
        let mut workspace = mock::workspace();
        // Tagged with "Lapangan" and "Desain".
        let id = TaskId(214);
        let me = workspace.me();
        for grouping in [
            Grouping::Status,
            Grouping::Owner,
            Grouping::Priority,
            Grouping::Tag,
        ] {
            for group in groups(&workspace, PROJECT, grouping) {
                workspace.put_in_group(id, group);
                let task = workspace.task(id).expect("it exists");
                assert_eq!(Group::of(task, &workspace, PROJECT, grouping), group);
            }
        }
        assert_eq!(
            groups(&workspace, PROJECT, Grouping::Owner)[0],
            Group::Owner(me)
        );
        assert!(!workspace.put_in_group(id, Group::Due(Horizon::Today)));
    }

    #[test]
    fn a_new_task_starts_out_in_its_group() {
        let workspace = mock::workspace();
        let mut draft = TaskDraft::blank(ProjectId(1), workspace.me());
        let blocked = workspace.stage_for(ProjectId(1), TaskStatus::Blocked);
        for group in [
            Group::Stage(blocked),
            Group::Owner(MemberId(4)),
            Group::Priority(Priority::High),
            Group::Tag(Some(TagId(2))),
        ] {
            group.fill(&mut draft, &workspace);
        }
        assert_eq!(
            (draft.status, draft.stage),
            (TaskStatus::Blocked, Some(blocked))
        );
        assert_eq!((draft.owner, draft.priority), (MemberId(4), Priority::High));
        assert_eq!(draft.tags, [TagId(2)]);
    }

    #[test]
    fn search_matches_titles_and_keys_in_any_case() {
        let workspace = mock::workspace();
        let find = |query: &str| {
            let filter = Filter {
                query: query.into(),
                ..Filter::default()
            };
            let tasks = page(&workspace, &filter);
            let keys = tasks.iter().map(|task| task.key.to_string());
            keys.collect::<Vec<_>>()
        };
        assert_eq!(find("PRINTER label"), ["PG-209"]);
        assert_eq!(find(" pg-214 "), ["PG-214"]);
        assert_eq!(find("tidak ada yang cocok"), Vec::<String>::new());
    }

    #[test]
    fn a_tag_narrows_the_page_together_with_the_owner() {
        let workspace = mock::workspace();
        let mut filter = Filter {
            tag: Some(TagId(1)),
            ..Filter::default()
        };
        assert!(filter.is_active());
        let tasks = page(&workspace, &filter);
        assert!(tasks.len() > 1);
        let is_tagged = |task: &&Task| workspace.tags_on(task).contains(&TagId(1));
        assert!(tasks.iter().all(is_tagged));

        filter.owner = Some(workspace.me());
        assert_eq!(page(&workspace, &filter).len(), 1);
    }

    #[test]
    fn the_owner_filter_finds_helpers_and_old_keys_find_their_task() {
        let workspace = mock::workspace();
        let mut filter = Filter {
            owner: Some(MemberId(8)),
            ..Filter::default()
        };
        let found = page(&workspace, &filter);
        assert!(found.iter().any(|task| task.owner != MemberId(8)));
        assert!(found.iter().all(|task| task.is_worked_on_by(MemberId(8))));

        filter = Filter {
            query: "pg-210".into(),
            ..Filter::default()
        };
        let site = Scope::Project(ProjectId(2));
        let found = select(&workspace, site, &filter, Sort::Manual);
        assert_eq!(found.len(), 1);
        assert_eq!(&*found[0].key, "SP-46");
    }

    #[test]
    fn tasks_without_a_date_sort_last() {
        let workspace = mock::workspace();
        let tasks = select(&workspace, PROJECT, &Filter::default(), Sort::Due);
        let first_undated = tasks.iter().position(|task| task.due.is_none());
        let split = first_undated.expect("mock tasks without a date");
        assert!(tasks[..split].is_sorted_by_key(|task| task.due));
        assert!(tasks[split..].iter().all(|task| task.due.is_none()));
    }
}
