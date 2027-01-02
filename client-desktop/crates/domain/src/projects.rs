//! Making projects, giving them another name, and putting them away.

use std::{iter, sync::Arc};

use crate::{
    Access, NameProblem, Permission, Project, ProjectId, TaskId, Workspace,
    setup::{check_free_name, check_name},
    stages::standard_stages,
};

/// In characters.
pub(crate) const LONGEST_NAME: usize = 40;
/// Keys stand in narrow places.
const LONGEST_PREFIX: usize = 5;
const SHORTEST_PREFIX: usize = 2;

/// What it takes to make a project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectDraft {
    pub name: String,
    pub prefix: String,
}

/// What is wrong with the letters that keys begin with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixProblem {
    Missing,
    /// Anything but 2 to 5 plain letters.
    Unclear,
    Taken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectProblem {
    Name(NameProblem),
    Prefix(PrefixProblem),
}

/// The first letters of the words, or of the only word. Only plain letters,
/// because people type keys, and a digit would run into the number: "pg21".
pub fn prefix_of(name: &str) -> String {
    let plain = |word: &str| -> String {
        let letters = word.chars().filter(char::is_ascii_alphabetic);
        letters.collect()
    };
    let words: Vec<_> = name
        .split(|it: char| !it.is_alphanumeric())
        .map(plain)
        .filter(|word| !word.is_empty())
        .collect();
    let start = |letters: &str| -> String { letters.chars().take(3).collect() };
    let initials: String = words
        .iter()
        .filter_map(|word| word.chars().next())
        .collect();
    let mut prefix = start(&initials);
    if words.len() < 2 || prefix.len() < SHORTEST_PREFIX {
        prefix = start(&words.concat());
    }
    if prefix.is_empty() {
        prefix.push('P');
    }
    while prefix.len() < SHORTEST_PREFIX {
        prefix.push('X');
    }
    prefix.to_uppercase()
}

/// Every ending of so many letters, from "A" on.
fn endings(len: u32) -> impl Iterator<Item = String> {
    let letters = u32::from(b'A')..=u32::from(b'Z');
    let count = 26_u32.pow(len);
    (0..count).map(move |number| {
        let places = (0..len).rev().map(|place| number / 26_u32.pow(place) % 26);
        let letters = places.filter_map(|place| char::from_u32(letters.start() + place));
        letters.collect()
    })
}

impl Workspace {
    /// The projects that were put away and that the current member may see.
    pub fn archived_projects(&self) -> Vec<&Project> {
        let projects = self.projects.iter().filter(|project| project.is_archived);
        projects
            .filter(|project| self.project(project.id).is_some())
            .collect()
    }

    /// Whether people work in a project: the current member sees it, and it is
    /// not archived.
    pub fn is_project_open(&self, id: ProjectId) -> bool {
        self.project(id).is_some_and(|project| !project.is_archived)
    }

    /// Whether the current member may make and change tasks there. Guests only
    /// read and comment, except in their own.
    pub fn can_work_in(&self, id: ProjectId) -> bool {
        self.is_project_open(id) && !self.only_reads(id)
    }

    fn only_reads(&self, id: ProjectId) -> bool {
        self.access() == Access::Guest && !self.is_private(id)
    }

    /// Whether the current member may change a task. Nobody changes those of an
    /// archived project.
    pub fn can_change_task(&self, id: TaskId) -> bool {
        let task = self.tasks.get(&id);
        self.can_comment_on(id) && task.is_some_and(|task| !self.only_reads(task.project))
    }

    /// Whether a task takes comments. Those of an archived project do not.
    pub fn can_comment_on(&self, id: TaskId) -> bool {
        let task = self.tasks.get(&id);
        task.is_some_and(|task| !self.is_put_away(task.project))
    }

    /// The same for everybody, whether or not they see the project.
    pub(crate) fn is_put_away(&self, id: ProjectId) -> bool {
        let mut projects = self.projects.iter();
        projects.any(|project| project.id == id && project.is_archived)
    }

    /// Whether the current member may rename or archive a project. The private
    /// one stays as it is.
    pub fn can_manage_project(&self, id: ProjectId) -> bool {
        self.may(Permission::SetUpProjects)
            && self
                .project(id)
                .is_some_and(|project| !project.is_private())
    }

    /// Whether a project is the only one that people share. Work needs at least
    /// one, so this one is not archived. Only the server knows it for those who
    /// do not see every project.
    pub fn is_last_project(&self, id: ProjectId) -> bool {
        if self.is_on_server() && !self.may(Permission::ManageMembers) {
            return false;
        }
        let is_shared = |project: &&Project| !project.is_archived && !project.is_private();
        let mut shared = self.projects.iter().filter(is_shared);
        shared.all(|project| project.id == id)
    }

    /// The name that a project would get. `renamed` may keep its own.
    pub fn check_project_name(
        &self,
        typed: &str,
        renamed: Option<ProjectId>,
    ) -> Result<String, NameProblem> {
        // Others learn nothing about the private project of someone.
        let known = self.projects.iter().filter(|project| {
            let is_mine = project.keeper.is_none_or(|keeper| keeper == self.me);
            is_mine && Some(project.id) != renamed
        });
        check_free_name(typed, LONGEST_NAME, known.map(|project| &*project.name))
    }

    /// The prefix that a new project would get.
    pub fn check_prefix(&self, typed: &str) -> Result<String, PrefixProblem> {
        let prefix = typed.trim().to_uppercase();
        if prefix.is_empty() {
            return Err(PrefixProblem::Missing);
        }
        let is_clear = prefix.chars().all(|it| it.is_ascii_uppercase())
            && (SHORTEST_PREFIX..=LONGEST_PREFIX).contains(&prefix.len());
        if !is_clear {
            return Err(PrefixProblem::Unclear);
        }
        if self.is_prefix_taken(&prefix) {
            return Err(PrefixProblem::Taken);
        }
        Ok(prefix)
    }

    fn is_prefix_taken(&self, prefix: &str) -> bool {
        let mut projects = self.projects.iter();
        projects.any(|project| project.prefix.eq_ignore_ascii_case(prefix))
    }

    /// A free prefix that fits a name. A name without words has none.
    pub fn suggest_prefix(&self, name: &str) -> String {
        if check_name(name, usize::MAX).is_err() {
            return String::new();
        }
        let prefix = prefix_of(name);
        let longer = (1..=3).flat_map(endings).map(|end| {
            let start = prefix.len().min(LONGEST_PREFIX.saturating_sub(end.len()));
            format!("{}{end}", &prefix[..start])
        });
        let mut all = iter::once(prefix.clone()).chain(longer);
        all.find(|prefix| !self.is_prefix_taken(prefix))
            .unwrap_or_default()
    }

    /// Makes a project after the other shared ones, with the statuses that
    /// every project starts with.
    pub fn create_project(&mut self, draft: &ProjectDraft) -> Result<ProjectId, ProjectProblem> {
        self.check_set_up().map_err(ProjectProblem::Name)?;
        let name = self
            .check_project_name(&draft.name, None)
            .map_err(ProjectProblem::Name)?;
        let prefix = self
            .check_prefix(&draft.prefix)
            .map_err(ProjectProblem::Prefix)?;
        let id = self.mint_project().unwrap_or_else(|| {
            let last = self.projects.iter().map(|project| project.id.0).max();
            ProjectId(last.unwrap_or(self.id.first()) + 1)
        });
        let place = self.projects.iter().position(Project::is_private);
        self.projects.insert(
            place.unwrap_or(self.projects.len()),
            Project::new(id, name, prefix),
        );
        self.setup.stages.items.extend(standard_stages(id));
        Ok(id)
    }

    /// Gives a project another name. Its prefix stays, because people know the
    /// keys of its tasks.
    pub fn rename_project(&mut self, id: ProjectId, typed: &str) -> Result<bool, NameProblem> {
        if !self.can_manage_project(id) || !self.is_project_open(id) {
            return Err(NameProblem::NotAllowed);
        }
        let name: Arc<str> = self.check_project_name(typed, Some(id))?.into();
        let mut projects = self.projects.iter_mut();
        let project = projects.find(|project| project.id == id && project.name != name);
        Ok(project.map(|project| project.name = name).is_some())
    }

    /// Puts a project away, or opens it again. Its tasks can still be found and
    /// read.
    pub fn set_project_archived(&mut self, id: ProjectId, is_archived: bool) -> bool {
        if !self.can_manage_project(id) || (is_archived && self.is_last_project(id)) {
            return false;
        }
        let mut projects = self.projects.iter_mut();
        let project = projects.find(|it| it.id == id && it.is_archived != is_archived);
        project
            .map(|project| project.is_archived = is_archived)
            .is_some()
    }

    /// Whether the current member may change what a project sets up.
    pub(crate) fn check_set_up_in(&self, id: ProjectId) -> Result<(), NameProblem> {
        self.check_set_up()?;
        if self.is_project_open(id) {
            Ok(())
        } else {
            Err(NameProblem::NotAllowed)
        }
    }
}

#[cfg(test)]
mod tests;
