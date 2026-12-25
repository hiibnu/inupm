//! What reached the inbox beside messages, and what the current member set
//! about it.

use super::{ME, TODAY};
use crate::{CommentId, InboxReason, InboxSource, MemberId, Moment, TaskId, Workspace};

pub(super) fn set_news(data: &mut Workspace) {
    note_comments(data);
    data.follow_clock();
    data.add_keyword("audit gudang");
    for words in ["rak B-14", "printer label", "stok kardus"] {
        data.note_search(words);
    }
    data.arrivals.clear();
    // Everything until here was done by nobody in particular.
    _ = data.take_cue();
}

/// Comments of others on the tasks of the current member.
fn note_comments(data: &mut Workspace) {
    let is_recent = |at: Moment| at.day() + 3 >= TODAY;
    let mut found: Vec<(TaskId, CommentId, MemberId, Moment)> = Vec::new();
    for task in data.tasks().filter(|task| task.owner == ME) {
        let comments = task.comments.iter().filter(|it| is_recent(it.at));
        let comments = comments.filter(|it| it.author != ME);
        found.extend(comments.map(|it| (task.id, it.id, it.author, it.at)));
    }
    found.sort_by_key(|(_, id, _, at)| (*at, *id));
    for (task, comment, from, at) in found {
        let source = InboxSource::Comment(task, comment);
        data.note_news(InboxReason::Comment, source, from, at);
    }
}
