//! The tasks of a workspace, and which of them are known to say what the server
//! has.
//!
//! After every change, all tasks are held against the copy of the server.
//! Reading the texts of thousands of them takes longer than a frame, so a task
//! that was found the same is not read again until someone may have touched it.
//! Whoever wants to change one has to come through here, and that forgets it.

use std::{
    collections::{BTreeMap, HashMap},
    ops::{Deref, DerefMut},
    sync::Arc,
};

use inupm_protocol as wire;

use crate::{
    ProjectId, Task, TaskId,
    codec::{Read, Reader, Stored, Writer},
};

#[derive(Clone, Debug, Default)]
pub(crate) struct HeldTasks {
    all: HashMap<TaskId, Task>,
    /// The records that tasks say the same as. They are held, so no other one
    /// can come to stand at the same address.
    same: HashMap<TaskId, Same>,
    /// The projects and the clock that all of them were last written with. The
    /// key, the status, and the time of a task follow from these.
    around: (Projects, i64),
}

#[derive(Clone, Debug)]
struct Same {
    record: Arc<wire::Task>,
    has_parts: bool,
}

type Projects = BTreeMap<ProjectId, Arc<wire::Project>>;

impl HeldTasks {
    /// Called like the one of a map.
    pub fn get_mut(&mut self, id: TaskId) -> Option<&mut Task> {
        self.same.remove(&id);
        self.all.get_mut(&id)
    }

    /// For what does not count when a task is held against its record: what
    /// people said about it.
    pub fn get_mut_talk(&mut self, id: TaskId) -> Option<&mut Task> {
        self.all.get_mut(&id)
    }

    pub fn insert(&mut self, id: TaskId, task: Task) -> Option<Task> {
        self.same.remove(&id);
        self.all.insert(id, task)
    }

    pub fn remove(&mut self, id: TaskId) -> Option<Task> {
        self.same.remove(&id);
        self.all.remove(&id)
    }

    pub fn keep_only(&mut self, is_kept: impl Fn(TaskId) -> bool) {
        self.same.retain(|id, _| is_kept(*id));
        self.all.retain(|id, _| is_kept(*id));
    }

    /// Notes that a task says the same as a record, as far as it can be told
    /// from the two alone.
    pub fn is_the_same(&mut self, id: TaskId, record: Arc<wire::Task>, has_parts: bool) {
        self.same.insert(id, Same { record, has_parts });
    }

    /// Tells whether all of them were last written with the same projects and
    /// clock. Whoever asks writes them with these.
    pub fn stay_among(&mut self, projects: &Projects, utc_offset: i64) -> bool {
        let known = self.around.0.values();
        let is_same = self.around.1 == utc_offset
            && self.around.0.len() == projects.len()
            && known.zip(projects.values()).all(|(a, b)| Arc::ptr_eq(a, b));
        if !is_same {
            self.around = (projects.clone(), utc_offset);
        }
        is_same
    }

    /// Whether a task is known to say the same as this very record.
    pub fn is_known(&self, id: TaskId, record: &Arc<wire::Task>) -> bool {
        let known = self.same.get(&id);
        known.is_some_and(|it| Arc::ptr_eq(&it.record, record))
    }

    /// The same, and it also has these parts.
    pub fn is_known_with(&self, id: TaskId, record: &Arc<wire::Task>, parts: &[TaskId]) -> bool {
        let known = self.same.get(&id);
        let known = known.filter(|it| Arc::ptr_eq(&it.record, record));
        // Few have any, and only those are looked up.
        known.is_some_and(|it| it.has_parts != parts.is_empty())
            && (parts.is_empty() || self.all.get(&id).is_some_and(|it| it.subtasks == parts))
    }
}

impl Deref for HeldTasks {
    type Target = HashMap<TaskId, Task>;

    fn deref(&self) -> &Self::Target {
        &self.all
    }
}

/// Whoever reaches for all of them may touch any.
impl DerefMut for HeldTasks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.same.clear();
        &mut self.all
    }
}

impl FromIterator<(TaskId, Task)> for HeldTasks {
    fn from_iter<T: IntoIterator<Item = (TaskId, Task)>>(tasks: T) -> Self {
        Self {
            all: tasks.into_iter().collect(),
            ..Self::default()
        }
    }
}

/// In a file they are the tasks alone.
impl Stored for HeldTasks {
    fn write(&self, out: &mut Writer) {
        self.all.write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            all: HashMap::read(from)?,
            ..Self::default()
        })
    }

    fn blank() -> Option<Self> {
        Some(Self::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    fn record(id: TaskId) -> Arc<wire::Task> {
        Arc::new(wire::Task {
            id: id.on_wire().expect("an ID"),
            project: wire::ProjectId::new(1).expect("an ID"),
            number: 1,
            title: String::new(),
            description: String::new(),
            stage: wire::StageId::new(1).expect("an ID"),
            priority: wire::Priority::Normal,
            owner: wire::MemberId::new(1).expect("an ID"),
            dates: wire::Dates::default(),
            rank: wire::Rank(0),
            created_by: wire::MemberId::new(1).expect("an ID"),
            created_at: wire::Timestamp::from_unix_millis(0),
            details: wire::TaskDetails::default(),
        })
    }

    #[test]
    fn whoever_may_change_a_task_makes_it_unknown() {
        let mut tasks = mock::workspace().tasks;
        let id = *tasks.keys().next().expect("a task");
        let task = tasks[&id].clone();
        let known = record(id);
        let ways: [fn(&mut HeldTasks, TaskId, Task); 5] = [
            |it, id, _| _ = it.get_mut(id),
            |it, id, task| _ = it.insert(id, task),
            |it, id, task| {
                it.remove(id);
                it.extend([(id, task)]);
            },
            |it, _, _| _ = it.values_mut().count(),
            |it, id, _| it.keep_only(|other| other != id),
        ];
        for change in ways {
            tasks.is_the_same(id, Arc::clone(&known), false);
            assert!(tasks.is_known(id, &known));
            assert!(tasks.is_known_with(id, &known, &[]));
            assert!(!tasks.is_known_with(id, &known, &[TaskId(9)]));
            // Another record with the same content may stand for another time.
            assert!(!tasks.is_known(id, &record(id)));
            change(&mut tasks, id, task.clone());
            assert!(!tasks.is_known(id, &known));
        }
    }
}
