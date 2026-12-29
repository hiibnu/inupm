//! Puts the documents of a copy on the screen. One whose records are the same
//! as before is not looked into, because its text can be long.

use std::{collections::BTreeMap, sync::Arc};

use inupm_protocol as wire;

use super::{docs::ViewDoc, view::View};
use crate::{
    Doc, DocAnswer, DocComment, DocHome, DocVersion, DocVersionId, Moment, Passage, SharedDoc,
    Workspace, docs::Records, page,
};

pub(super) fn write_docs(screen: &mut Workspace, view: &View) -> bool {
    let utc_offset = screen.utc_offset;
    let known = screen.docs.drain(..).map(|it| (it.id, it));
    let mut known: BTreeMap<_, _> = known.collect();
    let mut is_changed = false;
    for (id, doc) in &view.docs {
        let shown = known.remove(&(*id).into());
        let shown = match shown {
            Some(shown) if doc.is_shown_by(&shown, utc_offset) => Some(shown),
            shown => {
                let written = write_doc(doc, shown.as_ref(), utc_offset);
                is_changed |= match (&written, &shown) {
                    (Some(new), Some(old)) => !is_same(new, old),
                    (new, old) => new.is_some() || old.is_some(),
                };
                written
            }
        };
        screen.docs.extend(shown);
    }
    // Whoever deleted one can still take that back.
    for doc in known.into_values() {
        let home = doc.home.on_wire();
        if doc.is_deleted && home.is_some_and(|it| view.has_doc_home(it)) {
            screen.docs.push(doc);
        } else {
            is_changed |= !doc.is_deleted;
        }
    }
    is_changed
}

fn is_same(one: &Doc, other: &Doc) -> bool {
    one.is_deleted == other.is_deleted
        && (one.home, one.author) == (other.home, other.author)
        && one.now() == other.now()
        && one.comments == other.comments
}

fn write_doc(of: &ViewDoc, shown: Option<&Doc>, utc_offset: i64) -> Option<Doc> {
    let home = DocHome::from_wire(of.doc.home)?;
    let old = shown.map(Doc::now);
    let now = &of.doc.now;
    let version = version(
        now,
        same_text(old.map(|it| &it.title), &now.title),
        same_text(old.map(|it| &it.body), &now.body),
        utc_offset,
    );
    let lines: Vec<Arc<str>> = if of.doc.places.is_empty() {
        Vec::new()
    } else {
        let parts = page::parts(&now.body).into_iter();
        parts.map(|it| it.text.into()).collect()
    };
    let comments = of.comments.iter().map(|comment| {
        let place = of.doc.places.iter().find(|it| it.comment == comment.id);
        let part = place.and_then(|it| usize::try_from(it.part).ok());
        let line = part.and_then(|it| Some((it, lines.get(it)?.clone())));
        write_comment(comment, line, utc_offset)
    });
    let mut comments: Vec<_> = comments.collect();
    let gone = shown.into_iter().flat_map(|it| &it.comments);
    let gone = gone.filter(|it| it.is_deleted && comments.iter().all(|new| new.id != it.id));
    let gone: Vec<_> = gone.cloned().collect();
    comments.extend(gone);
    let mut loaded = shown.map_or_default(|it| it.loaded.clone());
    loaded.restores = None;
    loaded.from = Some(Records {
        doc: Arc::clone(&of.doc),
        comments: of.comments.clone(),
        utc_offset,
    });
    Some(Doc {
        id: of.doc.id.into(),
        home,
        author: of.doc.author.into(),
        versions: vec![version],
        comments,
        is_deleted: false,
        loaded,
    })
}

fn same_text(old: Option<&Arc<str>>, new: &str) -> Arc<str> {
    let old = old.filter(|it| ***it == *new);
    old.map_or_else(|| new.into(), Arc::clone)
}

pub(super) fn version(
    of: &wire::DocVersion,
    title: Arc<str>,
    body: Arc<str>,
    utc_offset: i64,
) -> DocVersion {
    DocVersion {
        id: DocVersionId(of.number.into()),
        title,
        body,
        by: of.by.into(),
        from: Moment::of(of.from, utc_offset),
        at: Moment::of(of.at, utc_offset),
        restored: of.restored.map(|it| Moment::of(it, utc_offset)),
    }
}

fn write_comment(
    of: &wire::DocComment,
    line: Option<(usize, Arc<str>)>,
    utc_offset: i64,
) -> DocComment {
    let passage = of.passage.as_ref().map(|was| match line {
        Some((part, text)) => Passage {
            text,
            part: Some(part),
        },
        None => Passage {
            text: was.as_str().into(),
            part: None,
        },
    });
    let answers = of.answers.iter().map(|it| DocAnswer {
        author: it.author.into(),
        at: Moment::of(it.at, utc_offset),
        body: it.body.as_str().into(),
    });
    DocComment {
        id: of.id.into(),
        author: of.author.into(),
        at: Moment::of(of.at, utc_offset),
        body: of.body.as_str().into(),
        passage,
        answers: answers.collect(),
        resolved: of.resolved.map(Into::into),
        is_deleted: false,
    }
}

/// The document that a message shows. A card of one that is gone or out of
/// sight stays, because the message may have no words.
pub(super) fn write_shared(
    shown: &mut Option<Arc<SharedDoc>>,
    record: &wire::Message,
    view: &View,
) -> bool {
    if !record.shares_doc {
        return shown.take().is_some();
    }
    let link = record.doc.as_ref();
    let known = link.and_then(|it| view.docs.get(&it.doc));
    let known = known.map(|it| it.doc.now.title.as_str());
    let title = known.or(link.map(|it| it.was.as_str())).unwrap_or_default();
    let id = link.map_or(SharedDoc::unseen().id, |it| it.doc.into());
    let is_right = |it: &SharedDoc| (it.id, &*it.title) == (id, title);
    if shown.as_deref().is_some_and(is_right) {
        return false;
    }
    let title = title.into();
    *shown = Some(Arc::new(SharedDoc { id, title }));
    true
}
