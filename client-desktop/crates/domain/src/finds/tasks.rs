//! Looking for comments and their files. Tasks and the files of tasks
//! themselves are all here, so only what was said about them is asked for.

use super::{
    Arc, Capability, FileKind, FilePlace, FileScope, Find, Finder, HashSet, KeptFile, LooksAt,
    MemberId, MessageFilter, Moment, Query, Question, Results, Reverse, Topic, Workspace, convert,
    short, wire, wire_has, wire_kind,
};
use crate::{Comment, CommentId, Has, TaskId, sync::said};
use wire::search::{CommentFileSearch, CommentSearch, FoundComments, FoundTaskFiles};

#[derive(Clone, Debug)]
pub(super) struct KeptComment {
    pub task: TaskId,
    pub comment: Comment,
}

/// What a comment has now, for results that hold it.
pub(super) fn learn(find: &mut Find, new: &wire::Comment, utc_offset: i64) -> bool {
    let id = CommentId::from(new.id);
    let mut is_changed = false;
    for kept in find.comments.iter_mut().filter(|it| it.comment.id == id) {
        kept.comment = said(new, utc_offset);
        is_changed = true;
    }
    let count = find.files.len();
    find.files.retain(|it| {
        let is_it = matches!(it.place, FilePlace::Comment(_, of) if of == id);
        !is_it || new.files.iter().any(|kept| it.file.id == kept.id.into())
    });
    let gone = count - find.files.len();
    find.count = find.count.saturating_sub(gone);
    is_changed || gone > 0
}

impl Find {
    pub(super) fn hear_comments(&mut self, found: &FoundComments, data: &Tasks, utc_offset: i64) {
        let there = found.comments.iter().filter(|it| data.has(it.task));
        self.comments.extend(there.map(|it| KeptComment {
            task: it.task.into(),
            comment: said(it, utc_offset),
        }));
    }

    pub(super) fn hear_task_files(
        &mut self,
        found: &FoundTaskFiles,
        data: &Tasks,
        utc_offset: i64,
    ) {
        let sources = convert::Sources::new();
        for it in found.files.iter().filter(|it| data.has(it.task)) {
            let file = convert::files(std::slice::from_ref(&it.file), &sources).pop();
            self.files.extend(file.map(|file| KeptFile {
                file,
                place: FilePlace::Comment(it.task.into(), it.comment.into()),
                by: it.by.into(),
                at: Moment::of(it.at, utc_offset),
            }));
        }
    }
}

/// The tasks in sight. Whatever is out of sight here by now stays so.
pub(super) struct Tasks(pub Arc<HashSet<TaskId>>);

impl Tasks {
    fn has(&self, id: wire::TaskId) -> bool {
        self.0.contains(&id.into())
    }
}

impl Workspace {
    /// Looks for comments on the server, or lets go of an older question if
    /// there is nothing to ask. A task belongs to no conversation.
    pub fn look_for_comments(
        &mut self,
        finder: Finder,
        words: &str,
        filter: MessageFilter,
    ) -> bool {
        let query = Query::new(words);
        let has_question = !query.is_empty() || query.is_blank() && filter.is_active();
        let is_lost = filter.author.is_some_and(|it| it.on_wire().is_none());
        if !self.asks_about_comments() || !has_question || is_lost || filter.place.is_some() {
            return self.finds.drop(finder, Topic::Comments);
        }
        let [from, until] = self.span(filter);
        let question = CommentSearch {
            words: if query.is_blank() {
                String::new()
            } else {
                short(words)
            },
            author: filter.author.and_then(MemberId::on_wire),
            from,
            until,
            has: filter.has.map(wire_has),
            before: None,
        };
        self.finds.ask(finder, Question::Comments(question))
    }

    /// The files of comments, next to those of [`Self::look_for_files`].
    pub(super) fn look_for_comment_files(
        &mut self,
        finder: Finder,
        words: &str,
        scope: FileScope,
        kind: Option<FileKind>,
        filter: MessageFilter,
    ) -> bool {
        let query = Query::new(words);
        let is_wordless = query.is_empty() && !query.is_blank();
        let project = match scope {
            FileScope::Everywhere if filter.place.is_none() => Some(None),
            FileScope::Project(project) if filter.place.is_none() => Some(Some(project)),
            _ => None,
        };
        let is_lost = is_wordless || filter.has == Some(Has::Link);
        let Some(project) = project.filter(|_| self.asks_about_comments() && !is_lost) else {
            return self.finds.drop(finder, Topic::CommentFiles);
        };
        let [from, until] = self.span(filter);
        let question = CommentFileSearch {
            words: short(words),
            kind: kind.map(wire_kind),
            by: filter.author.and_then(MemberId::on_wire),
            project: project.and_then(crate::ProjectId::on_wire),
            from,
            until,
            before: None,
        };
        self.finds.ask(finder, Question::CommentFiles(question))
    }

    fn asks_about_comments(&self) -> bool {
        self.looks_at() == LooksAt::Server && self.offers(Capability::Comments)
    }

    /// A comment that is loaded, or that stands in the results of a search.
    pub fn known_comment(&self, task: TaskId, id: CommentId) -> Option<&Comment> {
        let loaded = self.task(task)?.comment(id);
        loaded.or_else(|| {
            let mut kept = self.finds.all.iter().flat_map(|it| &it.comments);
            kept.find(|it| it.comment.id == id).map(|it| &it.comment)
        })
    }

    /// Adds what a server found to what fits here.
    pub fn with_found_comments(
        &self,
        finder: Finder,
        here: Vec<(TaskId, CommentId)>,
    ) -> Results<(TaskId, CommentId)> {
        let find = self.finds.get(finder, Topic::Comments);
        let found = find.map_or_default(|it| {
            let kept = it.comments.iter();
            kept.map(|it| (it.task, it.comment.id)).collect()
        });
        let age = |(task, id): &(TaskId, CommentId)| {
            let at = self.known_comment(*task, *id).map(|it| it.at);
            Reverse((at.unwrap_or(Moment::new(0, 0, 0)), id.0))
        };
        self.merge(&[find], here, vec![found], age, |(_, id)| id.0)
    }

    /// Asks for more comments. False if there are none, or if they come.
    pub fn find_more_comments(&mut self, finder: Finder) -> bool {
        self.finds.go_on(finder, Topic::Comments)
    }
}
