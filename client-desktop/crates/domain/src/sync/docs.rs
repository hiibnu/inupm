//! Documents: what the server will make of a command, and which commands say
//! what this person changed. Sections 89 to 94 of
//! `backend/docs/ARCHITECTURE.md`. How the texts wait is in `doc_queue.rs`.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    Command, DocCommentId, DocHome, DocId, DocLink, DocPlace, DocText, DocVersion, GuessedKey,
    RecordKey, Timestamp, limits,
};

use super::{base::Base, bin::Bin, diff::Diff, view::View};
use crate::{Doc, DocComment, TaskId, Workspace, merge, page};

/// Guessed keys in one command. The server takes no more.
pub(super) const MOST_GUESSED: usize = 20;

/// A document with its living comments, the oldest first.
#[derive(Clone, Debug)]
pub(super) struct ViewDoc {
    pub doc: Arc<wire::Doc>,
    pub comments: Vec<Arc<wire::DocComment>>,
}

impl ViewDoc {
    pub fn all(base: &Base) -> BTreeMap<DocId, Self> {
        let docs = base.docs.iter().map(|(id, doc)| {
            let doc = Self {
                doc: Arc::clone(doc),
                comments: Vec::new(),
            };
            (*id, doc)
        });
        let mut docs: BTreeMap<_, _> = docs.collect();
        for comment in base.doc_comments.values() {
            if let Some(doc) = docs.get_mut(&comment.doc) {
                doc.comments.push(Arc::clone(comment));
            }
        }
        for doc in docs.values_mut() {
            doc.sort();
        }
        docs
    }

    fn sort(&mut self) {
        self.comments.sort_by_key(|it| (it.at, it.id));
    }

    /// Whether the screen shows just this, and nobody changed it there.
    pub fn is_shown_by(&self, shown: &Doc, utc_offset: i64) -> bool {
        let same = |(one, other): (&Arc<_>, &Arc<_>)| Arc::ptr_eq(one, other);
        shown.loaded.from.as_ref().is_some_and(|it| {
            Arc::ptr_eq(&it.doc, &self.doc)
                && it.utc_offset == utc_offset
                && it.comments.len() == self.comments.len()
                && it.comments.iter().zip(&self.comments).all(same)
        })
    }

    pub fn text(&self) -> DocText {
        text_of(&self.doc.now)
    }

    /// Whether nobody wrote or said anything in it.
    fn is_blank(&self) -> bool {
        let now = &self.doc.now;
        now.number == 1
            && now.title.trim().is_empty()
            && now.body.trim().is_empty()
            && self.comments.is_empty()
    }

    fn comment(&self, id: DocCommentId) -> Option<&Arc<wire::DocComment>> {
        self.comments.iter().find(|it| it.id == id)
    }

    /// Gives a comment the line that says what it is about.
    fn find_place(&mut self, comment: &wire::DocComment, seen: Option<u32>) {
        let Some(passage) = &comment.passage else {
            return;
        };
        let lines = lines(&self.doc.now.body);
        let says_it = |line: &String| cut(line) == passage;
        let seen = seen.and_then(|it| usize::try_from(it).ok());
        let seen = seen.filter(|ix| lines.get(*ix).is_some_and(says_it));
        let part = seen.or_else(|| lines.iter().position(says_it));
        if let Some(part) = part.and_then(|it| u32::try_from(it).ok()) {
            Arc::make_mut(&mut self.doc).places.push(DocPlace {
                comment: comment.id,
                part,
            });
        }
    }

    /// Takes a comment away with what its line says now, so that it finds the
    /// line again if it returns.
    fn take_comment(&mut self, id: DocCommentId) -> Option<Arc<wire::DocComment>> {
        let ix = self.comments.iter().position(|it| it.id == id)?;
        let mut comment = self.comments.remove(ix);
        if let Some(ix) = self.doc.places.iter().position(|it| it.comment == id) {
            let place = Arc::make_mut(&mut self.doc).places.remove(ix);
            let lines = lines(&self.doc.now.body);
            let line = usize::try_from(place.part).ok();
            if let Some(line) = line.and_then(|ix| lines.get(ix)) {
                Arc::make_mut(&mut comment).passage = Some(cut(line).to_owned());
            }
        }
        Some(comment)
    }

    /// Lets the comments stay with their lines after the text changed.
    fn follow_lines(&mut self, before: &str) {
        if self.comments.iter().all(|it| it.passage.is_none()) {
            return;
        }
        let doc = Arc::make_mut(&mut self.doc);
        let (old, new) = (lines(before), lines(&doc.now.body));
        let known = std::mem::take(&mut doc.places);
        let places = if known.is_empty() {
            Vec::new()
        } else {
            page::follow(&old, &new)
        };
        let mut said = HashMap::new();
        for (ix, line) in new.iter().enumerate() {
            said.entry(cut(line)).or_insert(ix);
        }
        for comment in &mut self.comments {
            let Some(passage) = &comment.passage else {
                continue;
            };
            let was = known.iter().find(|it| it.comment == comment.id);
            let was = was.and_then(|it| usize::try_from(it.part).ok());
            let part = match was {
                Some(was) => places.get(was).copied().flatten(),
                // It may have come back.
                None => said.get(passage.as_str()).copied(),
            };
            if let Some(part) = part.and_then(|it| u32::try_from(it).ok()) {
                doc.places.push(DocPlace {
                    comment: comment.id,
                    part,
                });
            } else if let Some(line) = was.and_then(|ix| old.get(ix)) {
                Arc::make_mut(comment).passage = Some(cut(line).to_owned());
            }
        }
    }
}

pub(super) fn text_of(version: &DocVersion) -> DocText {
    DocText {
        title: version.title.clone(),
        body: version.body.clone(),
    }
}

/// As much of a line as a comment keeps.
fn cut(text: &str) -> &str {
    let end = text.char_indices().nth(limits::PASSAGE);
    end.map_or(text, |(end, _)| &text[..end])
}

fn lines(body: &str) -> Vec<String> {
    page::parts(body).into_iter().map(|it| it.text).collect()
}

/// The text with the real keys where somebody added guessed ones. The real key
/// of one task can be what was guessed for another, so each one becomes
/// something first that no text has.
pub(super) fn corrected(from: &str, to: &str, keys: &[(&str, String)]) -> String {
    let mut body = to.to_owned();
    let sign = |nth: usize| format!("\0{nth}\0");
    for (nth, (guessed, _)) in keys.iter().enumerate() {
        body = merge::correct_key(from, &body, guessed, &sign(nth));
    }
    for (nth, (_, real)) in keys.iter().enumerate() {
        body = body.replace(&sign(nth), real);
    }
    if limits::fits(&body, limits::DOC) {
        body
    } else {
        to.to_owned()
    }
}

impl View {
    pub(super) fn has_doc_home(&self, home: DocHome) -> bool {
        match home {
            DocHome::Channel { conversation } => self.chats.contains_key(&conversation.into()),
            DocHome::Project { project } => self.projects.contains_key(&project.into()),
            DocHome::Unknown => false,
        }
    }

    pub(super) fn doc_comment(&self, id: DocCommentId) -> Option<wire::DocComment> {
        let mut docs = self.docs.values();
        let mut doc = docs.find(|it| it.comment(id).is_some())?.clone();
        doc.take_comment(id).map(Arc::unwrap_or_clone)
    }

    /// Changes a comment that is there.
    fn change_doc_comment(&mut self, id: DocCommentId, change: impl FnOnce(&mut wire::DocComment)) {
        let mut all = self.docs.values_mut().flat_map(|it| &mut it.comments);
        if let Some(comment) = all.find(|it| it.id == id) {
            change(Arc::make_mut(comment));
        }
    }

    /// Points at a document that is here, with what it is called now.
    pub(super) fn link_to_doc(&self, id: DocId) -> Option<DocLink> {
        let doc = &self.docs.get(&id)?.doc;
        Some(DocLink {
            doc: id,
            home: doc.home,
            was: doc.now.title.clone(),
        })
    }

    pub(super) fn key_of(&self, id: TaskId) -> Option<String> {
        let task = self.tasks.get(&id)?;
        let project = self.projects.get(&task.project.into())?;
        Some(format!("{}-{}", project.prefix, task.number))
    }

    /// The keys that a text gets or loses, of tasks that the server did not make
    /// yet. Those it gets come first, because the server corrects only them.
    fn guesses_in(&self, [from, to]: [&DocText; 2]) -> Vec<GuessedKey> {
        let adds = |from: &DocText, to: &DocText, key: &str| {
            to.body.contains(key) && merge::correct_key(&from.body, &to.body, key, "\0") != to.body
        };
        let made = self.made_tasks.iter();
        let guessed = made.filter_map(|id| {
            let key = self.key_of(*id)?;
            let is_new = adds(from, to, &key);
            let task = id.on_wire().filter(|_| is_new || adds(to, from, &key))?;
            Some((!is_new, GuessedKey { task, key }))
        });
        let mut guessed: Vec<_> = guessed.collect();
        guessed.sort_by_key(|(is_lost, _)| *is_lost);
        let guessed = guessed.into_iter().map(|(_, it)| it);
        guessed.take(MOST_GUESSED).collect()
    }

    /// The text of a command as the server reads it.
    pub(super) fn with_keys(
        &self,
        from: &DocText,
        to: &DocText,
        guessed: &[GuessedKey],
    ) -> DocText {
        let keys = guessed.iter().filter_map(|it| {
            let key = self.key_of(it.task.into())?;
            Some((it.key.as_str(), key))
        });
        let keys: Vec<_> = keys.collect();
        if keys.is_empty() {
            return to.clone();
        }
        DocText {
            title: to.title.clone(),
            body: corrected(&from.body, &to.body, &keys),
        }
    }

    pub(super) fn apply_doc(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        match command {
            Command::CreateDoc { id, home, text } => self.create_doc(*id, *home, text, made),
            Command::WriteDoc {
                doc,
                from,
                to,
                guessed,
                restores,
            } => {
                let to = self.with_keys(from, to, guessed);
                self.write_doc(*doc, [from, &to], *restores, made);
            }
            Command::DeleteDoc { doc, only_if_blank } => {
                let is_meant = |it: &ViewDoc| !only_if_blank || it.is_blank();
                if self.docs.get(doc).is_some_and(is_meant)
                    && let Some(gone) = self.docs.remove(doc)
                {
                    self.gone_docs.insert(*doc, gone);
                }
            }
            Command::RestoreDoc { doc } => self.restore_doc(*doc, bin),
            Command::CommentDoc {
                id,
                doc,
                passage,
                body,
            } => self.comment_doc((*id, *doc), passage.as_ref(), body, made),
            Command::AnswerDocComment { comment, body } => {
                let Some(author) = self.me.on_wire() else {
                    return true;
                };
                self.change_doc_comment(*comment, |it| {
                    it.resolved = None;
                    it.answers.push(wire::DocAnswer {
                        author,
                        at: made,
                        body: body.clone(),
                    });
                });
            }
            Command::ResolveDocComment {
                comment,
                is_resolved,
            } => {
                let me = self.me.on_wire().filter(|_| *is_resolved);
                self.change_doc_comment(*comment, |it| {
                    if it.resolved.is_some() != *is_resolved {
                        it.resolved = me;
                    }
                });
            }
            Command::DeleteDocComment { comment } => {
                let me = self.me;
                let is_mine = |it: &wire::DocComment| it.author.get() == me.0;
                let mut docs = self.docs.values_mut();
                let doc = docs.find(|it| it.comment(*comment).is_some_and(|it| is_mine(it)));
                if let Some(gone) = doc.and_then(|it| it.take_comment(*comment)) {
                    self.gone_doc_comments.insert(*comment, gone);
                }
            }
            Command::RestoreDocComment { comment } => self.restore_doc_comment(*comment, bin),
            _ => return false,
        }
        true
    }

    fn create_doc(&mut self, id: DocId, home: DocHome, text: &DocText, made: Timestamp) {
        // The delivery can come before the answer.
        let is_known = self.docs.contains_key(&id) || self.gone_docs.contains_key(&id);
        let author = self.me.on_wire().filter(|_| !is_known);
        let Some(author) = author.filter(|_| self.has_doc_home(home)) else {
            return;
        };
        let now = DocVersion {
            number: 1,
            title: text.title.clone(),
            body: text.body.clone(),
            by: author,
            from: made,
            at: made,
            restored: None,
        };
        let doc = ViewDoc {
            doc: Arc::new(wire::Doc {
                id,
                home,
                author,
                now,
                places: Vec::new(),
            }),
            comments: Vec::new(),
        };
        self.docs.insert(id, doc);
    }

    fn write_doc(
        &mut self,
        id: DocId,
        [from, to]: [&DocText; 2],
        brings: Option<u32>,
        made: Timestamp,
    ) {
        let restored = brings.and_then(|it| self.doc_times.get(&(id, it)).copied());
        let Some((known, me)) = self.docs.get_mut(&id).zip(self.me.on_wire()) else {
            return;
        };
        let before = known.text();
        let written = merge::write(from, to, &before);
        if written.text == before {
            return;
        }
        let now = &mut Arc::make_mut(&mut known.doc).now;
        let sat = made.unix_millis() - now.from.unix_millis();
        let goes_on = now.by == me
            && now.restored.is_none()
            && sat < limits::DOC_SITTING * 60_000
            && !written.is_over
            && brings.is_none();
        *now = DocVersion {
            number: if goes_on { now.number } else { now.number + 1 },
            title: written.text.title,
            body: written.text.body,
            by: me,
            from: if goes_on { now.from } else { made },
            at: made,
            restored,
        };
        if known.doc.now.body != before.body {
            known.follow_lines(&before.body);
        }
    }

    // shortcut: a document that the server deleted already comes back without
    // its comments until the server sends them. Keep them in the bin if anybody
    // misses them for that moment.
    fn restore_doc(&mut self, id: DocId, bin: &Bin) {
        if self.docs.contains_key(&id) {
            return;
        }
        let gone = self.gone_docs.remove(&id).or_else(|| {
            let mut doc = bin.doc(id)?.clone();
            doc.places.clear();
            Some(ViewDoc {
                doc: Arc::new(doc),
                comments: Vec::new(),
            })
        });
        if let Some(gone) = gone.filter(|it| self.has_doc_home(it.doc.home)) {
            self.docs.insert(id, gone);
        }
    }

    fn comment_doc(
        &mut self,
        (id, of): (DocCommentId, DocId),
        passage: Option<&wire::Passage>,
        body: &str,
        made: Timestamp,
    ) {
        let is_gone = self.gone_doc_comments.contains_key(&id);
        let Some((doc, author)) = self.docs.get_mut(&of).zip(self.me.on_wire()) else {
            return;
        };
        if is_gone || doc.comment(id).is_some() {
            return;
        }
        let comment = wire::DocComment {
            id,
            doc: of,
            home: doc.doc.home,
            author,
            at: made,
            body: body.to_owned(),
            passage: passage.map(|it| cut(&it.text).to_owned()),
            answers: Vec::new(),
            resolved: None,
        };
        doc.find_place(&comment, passage.map(|it| it.part));
        doc.comments.push(Arc::new(comment));
    }

    fn restore_doc_comment(&mut self, id: DocCommentId, bin: &Bin) {
        let gone = self.gone_doc_comments.remove(&id);
        let gone = gone.or_else(|| Some(Arc::new(bin.doc_comment(id)?.clone())));
        let Some(comment) = gone else {
            return;
        };
        if let Some(doc) = self.docs.get_mut(&comment.doc)
            && doc.comment(id).is_none()
        {
            doc.find_place(&comment, None);
            doc.comments.push(comment);
            doc.sort();
        }
    }
}

impl Diff<'_> {
    /// Must come after what makes tasks and channels, and before the messages
    /// that share a document.
    pub(super) fn docs(&mut self, screen: &Workspace) {
        for shown in &screen.docs {
            let Some(id) = shown.id.on_wire() else {
                continue;
            };
            let known = self.view.docs.get(&id);
            if known.is_some_and(|it| it.is_shown_by(shown, screen.utc_offset)) {
                continue;
            }
            match (known, shown.is_deleted) {
                (None, true) => {}
                (Some(_), true) => {
                    // What was typed right before returns with it.
                    self.changed_doc(shown, id, screen.utc_offset);
                    let known = self.view.docs.get(&id);
                    let only_if_blank = known.is_some_and(ViewDoc::is_blank);
                    self.push(Command::DeleteDoc {
                        doc: id,
                        only_if_blank,
                    });
                }
                (None, false) => self.new_doc(shown, id),
                (Some(_), false) => {
                    self.changed_doc(shown, id, screen.utc_offset);
                    self.doc_comments(shown, id);
                }
            }
        }
    }

    fn new_doc(&mut self, shown: &Doc, id: DocId) {
        let is_gone = self.view.gone_docs.contains_key(&id);
        if is_gone || self.bin.holds(RecordKey::Doc { id }) {
            // Its comments come along.
            self.push(Command::RestoreDoc { doc: id });
        } else if let Some(home) = shown.home.on_wire()
            && shown.author == self.view.me
        {
            let text = shown.text();
            self.push(Command::CreateDoc { id, home, text });
            self.doc_comments(shown, id);
        }
    }

    fn changed_doc(&mut self, shown: &Doc, id: DocId, utc_offset: i64) {
        let Some(known) = self.view.docs.get(&id) else {
            return;
        };
        let (now, then) = (shown.now(), &known.doc.now);
        if *now.title == *then.title && *now.body == *then.body {
            return;
        }
        // What the screen showed before the person changed it.
        let (from, to) = (known.text(), shown.text());
        let restores = shown.loaded.restores;
        let restores = restores.and_then(|it| u32::try_from(it.0).ok());
        if let Some((number, at)) = restores.zip(now.restored) {
            let at = at.real(utc_offset);
            self.view.doc_times.insert((id, number), at);
        }
        let guessed = self.view.guesses_in([&from, &to]);
        self.push(Command::WriteDoc {
            doc: id,
            from,
            to,
            guessed,
            restores,
        });
    }

    fn doc_comments(&mut self, shown: &Doc, doc: DocId) {
        for comment in &shown.comments {
            let Some(id) = comment.id.on_wire() else {
                continue;
            };
            let known = self.view.docs.get(&doc);
            let is_known = known.is_some_and(|it| it.comment(id).is_some());
            let is_mine = comment.author == self.view.me;
            match (is_known, comment.is_deleted) {
                (true, false) => self.changed_doc_comment(comment, doc, id),
                (true, true) if is_mine => {
                    self.push(Command::DeleteDocComment { comment: id });
                }
                (false, false) if is_mine => self.new_doc_comment(comment, doc, id),
                _ => {}
            }
        }
    }

    fn new_doc_comment(&mut self, shown: &DocComment, doc: DocId, id: DocCommentId) {
        let is_gone = self.view.gone_doc_comments.contains_key(&id);
        if is_gone || self.bin.holds(RecordKey::DocComment { id }) {
            self.push(Command::RestoreDocComment { comment: id });
            return;
        }
        let passage = shown.passage.as_ref().map(|it| wire::Passage {
            text: cut(&it.text).to_owned(),
            part: it.part.and_then(|it| u32::try_from(it).ok()).unwrap_or(0),
        });
        self.push(Command::CommentDoc {
            id,
            doc,
            passage,
            body: shown.body.to_string(),
        });
        self.changed_doc_comment(shown, doc, id);
    }

    fn changed_doc_comment(&mut self, shown: &DocComment, doc: DocId, id: DocCommentId) {
        let me = self.view.me;
        let known = |view: &View| view.docs.get(&doc).and_then(|it| it.comment(id).cloned());
        let Some(before) = known(self.view) else {
            return;
        };
        let new = shown.answers.iter().skip(before.answers.len());
        for answer in new.filter(|it| it.author == me) {
            self.push(Command::AnswerDocComment {
                comment: id,
                body: answer.body.to_string(),
            });
        }
        let is_resolved = shown.resolved.is_some();
        if known(self.view).is_some_and(|it| it.resolved.is_some() != is_resolved) {
            self.push(Command::ResolveDocComment {
                comment: id,
                is_resolved,
            });
        }
    }
}

impl crate::DocHome {
    pub(crate) fn on_wire(self) -> Option<DocHome> {
        Some(match self {
            Self::Channel(chat) => DocHome::Channel {
                conversation: chat.on_wire()?,
            },
            Self::Project(project) => DocHome::Project {
                project: project.on_wire()?,
            },
        })
    }

    pub(crate) fn from_wire(home: DocHome) -> Option<Self> {
        match home {
            DocHome::Channel { conversation } => Some(Self::Channel(conversation.into())),
            DocHome::Project { project } => Some(Self::Project(project.into())),
            DocHome::Unknown => None,
        }
    }
}
