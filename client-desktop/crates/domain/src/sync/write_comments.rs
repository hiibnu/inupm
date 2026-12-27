//! Puts the comments that are here on the screen. They do not count when a task
//! is held against its record, so this has a way of its own.

use inupm_protocol as wire;

use super::{
    convert,
    talk::WAITING,
    view::View,
    view_comments::Talk,
    write::{Here, put, put_text},
    write_talk::write_reactions,
};
use crate::{Comment, Moment, TaskId, Window, Workspace};

pub(super) fn write_comments(screen: &mut Workspace, view: &View, here: &Here<'_>) -> bool {
    let is_loading = |id: TaskId| {
        let id = id.on_wire();
        id.is_some_and(|id| here.loading.comments.contains(&id))
    };
    let tasks = screen.tasks.iter();
    let shown = tasks.filter(|(id, task)| {
        let window = task.comment_window();
        !task.comments.is_empty()
            || window.is_some()
            || view.comments.contains_key(id)
            || is_loading(**id)
    });
    let shown: Vec<_> = shown.map(|(id, _)| *id).collect();
    let blank = Talk::default();
    let utc_offset = screen.utc_offset;
    let mut is_changed = false;
    for id in shown {
        let said = view.comments.get(&id).unwrap_or(&blank);
        let Some(task) = screen.tasks.get_mut_talk(id) else {
            continue;
        };
        let write = |shown: &mut Comment, it: &wire::Comment| {
            write_comment(shown, it, here.files, utc_offset)
        };
        is_changed |= write_all(&mut task.comments, &said.lines, write);
        let told = task.told.get_or_insert_default();
        is_changed |= write_all(&mut told.answered, &said.pieces, write);
        let window = said.from.map(|from| Window {
            is_start: from <= 1,
            is_end: true,
            is_loading: is_loading(id),
        });
        is_changed |= put(&mut told.window, window);
    }
    is_changed
}

fn write_all(
    shown: &mut Vec<Comment>,
    wanted: &[std::sync::Arc<wire::Comment>],
    write: impl Fn(&mut Comment, &wire::Comment) -> bool,
) -> bool {
    let ids = wanted.iter().map(|it| it.id.get());
    let mut is_changed = !shown.iter().map(|it| it.id.0).eq(ids);
    if is_changed {
        let mut known = std::mem::take(shown);
        for it in wanted {
            let ix = known.iter().position(|shown| shown.id.0 == it.id.get());
            shown.push(ix.map_or_else(|| blank(it), |ix| known.swap_remove(ix)));
        }
    }
    for (shown, it) in shown.iter_mut().zip(wanted) {
        is_changed |= write(shown, it);
    }
    is_changed
}

fn blank(of: &wire::Comment) -> Comment {
    Comment {
        id: of.id.into(),
        author: of.author.into(),
        at: Moment::new(0, 0, 0),
        body: "".into(),
        files: Vec::new(),
        is_edited: false,
        answers: None,
        reactions: Vec::new(),
        is_waiting: false,
    }
}

/// A comment from outside the copy, such as one that a search found.
pub(crate) fn said(of: &wire::Comment, utc_offset: i64) -> Comment {
    let mut comment = blank(of);
    write_comment(&mut comment, of, &convert::Sources::new(), utc_offset);
    comment
}

fn write_comment(
    shown: &mut Comment,
    it: &wire::Comment,
    sources: &convert::Sources,
    utc_offset: i64,
) -> bool {
    let mut is_changed = put(&mut shown.author, it.author.into());
    is_changed |= put(&mut shown.at, Moment::of(it.at, utc_offset));
    is_changed |= put_text(&mut shown.body, &it.body);
    is_changed |= put(&mut shown.is_edited, it.is_edited);
    is_changed |= put(&mut shown.answers, it.answers.map(Into::into));
    is_changed |= put(&mut shown.is_waiting, it.position.0 > WAITING);
    if !shown.files.is_empty() || !it.files.is_empty() {
        is_changed |= put(&mut shown.files, convert::files(&it.files, sources));
    }
    write_reactions(&mut shown.reactions, &it.reactions) || is_changed
}
