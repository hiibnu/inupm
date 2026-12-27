//! The comments that a copy holds: for every task that somebody looked at,
//! everything from some position on. See `backend/docs/ARCHITECTURE.md`,
//! section 43.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol::{Comment, CommentId, CommentStretch, FileId, Position, TaskId};

/// How many tasks that nobody looks at keep their comments.
const KEPT: usize = 20;

#[derive(Clone, Debug, Default)]
pub(super) struct HeldComments {
    /// Every living comment from here on is in `all`. Missing before the first
    /// page came.
    pub from: Option<Position>,
    pub all: BTreeMap<Position, Arc<Comment>>,
    /// Earlier ones that somebody answered to.
    pub pieces: HashMap<CommentId, Arc<Comment>>,
    /// The higher one was used later.
    used: u64,
}

impl HeldComments {
    fn put(&mut self, it: Comment) {
        self.pieces.remove(&it.id);
        self.all.insert(it.position, Arc::new(it));
    }

    pub fn has(&self, id: CommentId) -> bool {
        self.pieces.contains_key(&id) || self.all.values().any(|it| it.id == id)
    }

    /// What somebody answered to and is not here.
    pub fn unknown_answers(&self) -> impl Iterator<Item = CommentId> {
        let answered = self.all.values().filter_map(|it| it.answers);
        answered.filter(|id| !self.has(*id))
    }
}

/// None of it is in a file.
#[derive(Clone, Debug, Default)]
pub(super) struct Comments {
    pub tasks: BTreeMap<TaskId, HeldComments>,
    /// Counts what was looked at.
    uses: u64,
}

impl Comments {
    pub fn from(&self, task: TaskId) -> Option<Position> {
        self.tasks.get(&task)?.from
    }

    fn all(&self) -> impl Iterator<Item = &Arc<Comment>> {
        let tasks = self.tasks.values();
        tasks.flat_map(|it| it.all.values().chain(it.pieces.values()))
    }

    pub fn find(&self, id: CommentId) -> Option<&Arc<Comment>> {
        self.all().find(|it| it.id == id)
    }

    pub fn files(&self) -> impl Iterator<Item = FileId> {
        self.all().flat_map(|it| &it.files).map(|it| it.id)
    }

    /// Takes in what a delivery brought. What is not held stays out.
    pub fn put(&mut self, it: Comment) {
        let Some(held) = self.tasks.get_mut(&it.task) else {
            return;
        };
        if held.from.is_some_and(|from| it.position >= from) {
            held.put(it);
        } else if let Some(piece) = held.pieces.get_mut(&it.id) {
            *piece = Arc::new(it);
        }
    }

    pub fn remove(&mut self, id: CommentId) {
        for held in self.tasks.values_mut() {
            held.pieces.remove(&id);
            held.all.retain(|_, it| it.id != id);
        }
    }

    pub fn keep_only(&mut self, is_there: impl Fn(TaskId) -> bool) {
        self.tasks.retain(|id, _| is_there(*id));
    }

    /// Takes in a page. One that goes on from `before` is of no use if
    /// something else is held by now.
    pub fn take(&mut self, stretch: CommentStretch, before: Option<Position>, page: Vec<Comment>) {
        let held = self.tasks.entry(stretch.task).or_default();
        if before.is_some() && held.from != before {
            return;
        }
        let from = held.from.unwrap_or(stretch.from).min(stretch.from);
        held.from = Some(from);
        for it in page {
            if it.task == stretch.task && it.position >= from {
                held.put(it);
            }
        }
    }

    /// Takes in single ones.
    pub fn take_pieces(&mut self, page: Vec<Comment>) {
        for it in page {
            if let Some(held) = self.tasks.get_mut(&it.task)
                && !held.has(it.id)
            {
                held.pieces.insert(it.id, Arc::new(it));
            }
        }
    }

    /// Lets go of those of tasks that nobody looks at any more.
    pub fn trim(&mut self, open: &HashSet<TaskId>) -> bool {
        let mut closed = Vec::new();
        for (id, held) in &mut self.tasks {
            if open.contains(id) {
                self.uses += 1;
                held.used = self.uses;
            } else {
                closed.push((held.used, *id));
            }
        }
        closed.sort_unstable();
        let extra = closed.len().saturating_sub(KEPT);
        for (_, id) in closed.drain(..extra) {
            self.tasks.remove(&id);
        }
        extra > 0
    }
}
