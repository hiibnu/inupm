//! What people say about a task. A comment belongs to whoever wrote it, so
//! the history of the task does not list what happens to it.

use crate::codec::stored;
use std::{borrow::Cow, sync::Arc};

use crate::{
    Attachment, CommentId, Cue, InboxReason, InboxSource, MemberId, Moment, Reaction, ReactionKind,
    Task, TaskId, Window, Workspace, files::words_or_names, messages::react,
};

/// The oldest first, which is also the order of their IDs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: CommentId,
    pub author: MemberId,
    pub at: Moment,
    pub body: Arc<str>,
    pub files: Vec<Attachment>,
    pub is_edited: bool,
    /// The comment it replies to, which may be deleted by now.
    pub answers: Option<CommentId>,
    pub reactions: Vec<Reaction>,
    /// The server does not have it yet.
    pub is_waiting: bool,
}

impl Comment {
    /// The words, or the names of the files if there are none.
    pub fn text(&self) -> Cow<'_, str> {
        words_or_names(&self.body, &self.files)
    }
}

/// Everything needed to put a comment back.
#[derive(Clone, Debug)]
pub struct DeletedComment {
    pub(crate) task: TaskId,
    comment: Comment,
}

impl Task {
    pub fn comment(&self, id: CommentId) -> Option<&Comment> {
        self.comments.iter().find(|comment| comment.id == id)
    }

    /// The same, and also finds one that is here only because of its answers.
    pub fn answered(&self, id: CommentId) -> Option<&Comment> {
        let told = self.told.iter().flat_map(|it| &it.answered);
        self.comment(id)
            .or_else(|| told.into_iter().find(|comment| comment.id == id))
    }

    /// How many comments there are, also those that nobody loaded yet.
    pub fn comment_count(&self) -> usize {
        let told = self.told.as_ref();
        told.map_or(self.comments.len(), |it| it.comments)
    }

    /// Which part of the comments is here. Without a server, or before anything
    /// came, there is nothing to say.
    pub fn comment_window(&self) -> Option<Window> {
        self.told.as_ref()?.window
    }

    /// Whether comments still have to come. Own ones that wait are here.
    pub fn is_missing_comments(&self) -> bool {
        self.told
            .as_ref()
            .is_some_and(|it| it.comments > self.comments.len() && it.window.is_none())
    }
}

impl Workspace {
    /// Blank text is ignored.
    pub fn comment(&mut self, task: TaskId, body: &str) -> bool {
        self.answer_comment(task, None, body)
    }

    /// Comments on a task in reply to another comment there. One that is gone
    /// is not mentioned.
    pub fn answer_comment(&mut self, task: TaskId, answers: Option<CommentId>, body: &str) -> bool {
        self.answer_comment_with(task, answers, body, Vec::new())
    }

    /// The same with files, which need no words.
    pub fn answer_comment_with(
        &mut self,
        task: TaskId,
        answers: Option<CommentId>,
        body: &str,
        files: Vec<Attachment>,
    ) -> bool {
        let said = self.comment_by(task, answers, self.me, body, files);
        if let Some(id) = said {
            self.hope_for(Cue::Commented(task, id));
        }
        said.is_some()
    }

    /// The same for anyone. What concerns the current member reaches the inbox.
    pub fn comment_by(
        &mut self,
        task: TaskId,
        answers: Option<CommentId>,
        author: MemberId,
        body: &str,
        files: Vec<Attachment>,
    ) -> Option<CommentId> {
        let body = body.trim();
        if body.is_empty() && files.is_empty() || !self.can_change_task(task) {
            return None;
        }
        let id = self.mint_id().unwrap_or_else(|| self.next_entry());
        let (id, at) = (CommentId(id), self.now());
        let found = self.tasks.get_mut(task)?;
        let answers = answers.filter(|id| found.comment(*id).is_some());
        found.comments.push(Comment {
            id,
            author,
            at,
            body: body.into(),
            files,
            is_edited: false,
            answers,
            reactions: Vec::new(),
            is_waiting: false,
        });
        self.note_comment(task, id);
        Some(id)
    }

    /// Adds a reaction of the current member, or takes it back.
    pub fn toggle_comment_reaction(
        &mut self,
        task: TaskId,
        id: CommentId,
        kind: ReactionKind,
    ) -> bool {
        self.react_comment_by(task, id, kind, self.me)
    }

    /// The same for anyone.
    pub fn react_comment_by(
        &mut self,
        task: TaskId,
        id: CommentId,
        kind: ReactionKind,
        by: MemberId,
    ) -> bool {
        if !self.can_change_task(task) {
            return false;
        }
        let mut comments = self.tasks.get_mut(task).into_iter();
        let mut comments = comments.by_ref().flat_map(|task| &mut task.comments);
        let Some(comment) = comments.find(|comment| comment.id == id) else {
            return false;
        };
        let mut before = comment.reactions.iter();
        let is_added = !before.any(|it| it.kind == kind && it.by.contains(&by));
        react(&mut comment.reactions, kind, by);
        if is_added && comment.author == self.me {
            let source = InboxSource::Comment(task, id);
            self.note_news(InboxReason::Reaction, source, by, self.now());
        }
        true
    }

    /// Changes one's own comment. Blank text changes nothing without files.
    pub fn edit_comment(&mut self, task: TaskId, id: CommentId, body: &str) -> bool {
        if !self.can_change_task(task) {
            return false;
        }
        let (me, body) = (self.me, body.trim());
        let comment = self
            .tasks
            .get_mut(task)
            .into_iter()
            .flat_map(|task| &mut task.comments)
            .find(|comment| comment.id == id && comment.author == me);
        let Some(comment) =
            comment.filter(|it| (!body.is_empty() || !it.files.is_empty()) && *it.body != *body)
        else {
            return false;
        };
        comment.body = body.into();
        comment.is_edited = true;
        true
    }

    /// Deletes one's own comment.
    pub fn delete_comment(&mut self, task: TaskId, id: CommentId) -> Option<DeletedComment> {
        if !self.can_change_task(task) {
            return None;
        }
        let me = self.me;
        let comments = &mut self.tasks.get_mut(task)?.comments;
        let ix = comments
            .iter()
            .position(|comment| comment.id == id && comment.author == me)?;
        let comment = comments.remove(ix);
        Some(DeletedComment { task, comment })
    }

    /// Puts a deleted comment back in its place. Fails if it is already back.
    /// If the task is deleted, the comment returns together with it.
    pub fn restore_comment(&mut self, deleted: &DeletedComment) -> bool {
        let Some(task) = self.tasks.get_mut(deleted.task) else {
            self.late_comments.push(deleted.clone());
            return false;
        };
        let id = deleted.comment.id;
        if task.comment(id).is_some() {
            return false;
        }
        let ix = task.comments.partition_point(|other| other.id < id);
        task.comments.insert(ix, deleted.comment.clone());
        true
    }
}

stored! {
    struct Comment { id, author, at, body, files, is_edited, answers, reactions } except {
        is_waiting = false
    }
    struct DeletedComment { task, comment }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    /// Has comments of three people, the last by the current member.
    const TASK: TaskId = TaskId(214);

    fn comments(workspace: &Workspace) -> &[Comment] {
        &workspace.task(TASK).expect("it exists").comments
    }

    #[test]
    fn only_the_author_changes_a_comment() {
        let mut workspace = mock::workspace();
        let [other, .., mine] = comments(&workspace) else {
            panic!("the sample has several comments");
        };
        let (other, mine) = (other.id, mine.id);
        assert!(!workspace.edit_comment(TASK, other, "Diubah"));
        assert!(workspace.delete_comment(TASK, other).is_none());

        assert!(!workspace.edit_comment(TASK, mine, "  "));
        assert!(workspace.edit_comment(TASK, mine, " Diubah "));
        assert!(!workspace.edit_comment(TASK, mine, "Diubah"));
        let comment = comments(&workspace).last().expect("it exists");
        assert_eq!((&*comment.body, comment.is_edited), ("Diubah", true));
    }

    #[test]
    fn a_deleted_comment_returns_to_its_place() {
        let mut workspace = mock::workspace();
        let before = comments(&workspace).to_vec();
        let mine = before.last().expect("it exists").id;
        let deleted = workspace.delete_comment(TASK, mine).expect("it is mine");
        assert_eq!(comments(&workspace).len(), before.len() - 1);
        assert!(workspace.comment(TASK, "Baru"));
        assert!(workspace.restore_comment(&deleted));
        assert!(!workspace.restore_comment(&deleted));
        assert_eq!(&comments(&workspace)[..before.len()], before);
        assert_eq!(&*comments(&workspace)[before.len()].body, "Baru");
    }

    #[test]
    fn a_reply_names_the_comment_it_answers() {
        let mut workspace = mock::workspace();
        let mine = comments(&workspace).last().expect("it exists").id;
        assert!(workspace.answer_comment(TASK, Some(mine), "Setuju"));
        assert_eq!(
            comments(&workspace).last().map(|it| it.answers),
            Some(Some(mine))
        );
        // The reply stands even when the comment goes away, and finds it again.
        let deleted = workspace.delete_comment(TASK, mine).expect("it is mine");
        assert_eq!(
            comments(&workspace).last().map(|it| it.answers),
            Some(Some(mine))
        );
        assert!(workspace.restore_comment(&deleted));
        assert!(workspace.answer_comment(TASK, Some(CommentId(0)), "Sendiri"));
        assert_eq!(comments(&workspace).last().map(|it| it.answers), Some(None));
        assert!(!workspace.answer_comment(TASK, Some(mine), "  "));
    }

    #[test]
    fn a_reaction_is_given_and_taken_back() {
        let mut workspace = mock::workspace();
        let id = comments(&workspace)[1].id;
        let before = comments(&workspace)[1].reactions.clone();
        let kind = ReactionKind::Funny;
        assert!(workspace.toggle_comment_reaction(TASK, id, kind.clone()));
        let me = workspace.me();
        let given = comments(&workspace)[1]
            .reactions
            .last()
            .expect("a reaction");
        assert_eq!(
            (given.kind.clone(), &given.by[..]),
            (kind.clone(), &[me][..])
        );
        assert!(workspace.toggle_comment_reaction(TASK, id, kind.clone()));
        assert_eq!(comments(&workspace)[1].reactions, before);
        assert!(!workspace.toggle_comment_reaction(TASK, CommentId(0), kind));
    }

    #[test]
    fn a_comment_returns_together_with_its_deleted_task() {
        let mut workspace = mock::workspace();
        let before = comments(&workspace).to_vec();
        let mine = before.last().expect("it exists").id;
        let deleted = workspace.delete_comment(TASK, mine).expect("it is mine");
        let task = workspace.delete_task(TASK).expect("it exists");
        assert!(!workspace.restore_comment(&deleted));
        assert!(workspace.restore_task(&task));
        assert_eq!(comments(&workspace), before);
    }
}
