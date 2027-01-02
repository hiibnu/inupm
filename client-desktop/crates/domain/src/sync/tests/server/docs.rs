//! Sections 89 to 93: documents with their versions and comments, and what the
//! inbox says about them.

use inupm_protocol::{
    Doc, DocAnswer, DocComment, DocCommentId, DocHome, DocId, DocLink, DocPlace, DocText,
    DocVersion, GuessedKey, InboxReason, Load, Page,
};

use super::{
    commands::text,
    inbox::{About, Class},
    *,
};
use crate::{merge, page};

const FULL: RefusalReason = RefusalReason::Full;

#[derive(Clone, Debug)]
struct Row {
    /// Its places are also those of deleted comments.
    it: Doc,
    /// The oldest first.
    older: Vec<DocVersion>,
    is_deleted: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Docs {
    rows: BTreeMap<DocId, Row>,
    comments: BTreeMap<DocCommentId, Kept<DocComment>>,
}

fn text_of(it: &DocVersion) -> DocText {
    DocText {
        title: it.title.clone(),
        body: it.body.clone(),
    }
}

fn sound(it: &DocText) -> Outcomes {
    let is_title =
        limits::clean_title(&it.title) == it.title && limits::fits(&it.title, limits::DOC_TITLE);
    let is_whole = !it.title.contains('\0') && !it.body.contains('\0');
    let is_sound = is_title && is_whole && limits::fits(&it.body, limits::DOC);
    is_sound.then_some(()).ok_or(Invalid)
}

fn cut(text: &str) -> String {
    text.chars().take(limits::PASSAGE).collect()
}

fn lines(body: &str) -> Vec<String> {
    page::parts(body).into_iter().map(|it| it.text).collect()
}

fn small(ix: usize) -> u32 {
    u32::try_from(ix).expect("few")
}

impl Row {
    fn line(&self, id: DocCommentId) -> Option<String> {
        let place = self.it.places.iter().find(|it| it.comment == id)?;
        let part = usize::try_from(place.part).expect("small");
        lines(&self.it.now.body).get(part).map(|it| cut(it))
    }
}

impl Server {
    /// One that knows everything of step 5, and documents.
    pub fn with_docs() -> Self {
        let mut server = Self::with_inbox();
        let more = [Capability::Documents, Capability::Forwarding];
        server.capabilities.extend(more);
        server
    }

    /// Titles and texts of what is there, the oldest first.
    pub fn docs(&self) -> Vec<(&str, &str)> {
        let rows = self.data.docs.rows.values().filter(|it| !it.is_deleted);
        rows.map(|it| (&*it.it.now.title, &*it.it.now.body))
            .collect()
    }

    pub(super) fn versions_page(&self, me: MemberId, load: &Load, page: &mut Page) {
        let Load::DocVersions { doc, before } = load else {
            return;
        };
        let data = &self.data;
        let row = data.docs.rows.get(doc).filter(|it| !it.is_deleted);
        let Some(row) = row.filter(|it| data.sees(me, it.it.home.scope())) else {
            return;
        };
        let all = std::iter::once(&row.it.now).chain(row.older.iter().rev());
        let is_older = |it: &&DocVersion| before.is_none_or(|before| it.number < before);
        let there: Vec<_> = all.filter(is_older).collect();
        let mut bytes = 0;
        for it in there.iter().take(limits::DOC_VERSIONS_PAGE) {
            page.versions.push((*it).clone());
            bytes += it.title.len() + it.body.len();
            if bytes > limits::PAGE_BYTES {
                break;
            }
        }
        page.has_older = page.versions.len() < there.len();
    }
}

impl Data {
    pub(super) fn knows_doc(&self, id: DocId) -> bool {
        self.docs.rows.contains_key(&id)
    }

    pub(super) fn knows_doc_comment(&self, id: DocCommentId) -> bool {
        self.docs.comments.contains_key(&id)
    }

    pub(super) fn doc_comment(&self, id: DocCommentId) -> &DocComment {
        &self.docs.comments[&id].it
    }

    pub(super) fn has_doc_comment(&self, id: DocCommentId) -> bool {
        let kept = &self.docs.comments[&id];
        !kept.is_deleted && !self.docs.rows[&kept.it.doc].is_deleted
    }

    /// Whether they may write there.
    fn can_write_docs(&self, by: MemberId, home: DocHome) -> Outcomes {
        self.can_talk_docs(by, home)?;
        if let DocHome::Project { project } = home {
            self.can_work(by, project)?;
        }
        Ok(())
    }

    fn can_talk_docs(&self, by: MemberId, home: DocHome) -> Outcomes {
        match home {
            DocHome::Channel { conversation } => {
                let chat = self.can_write(by, conversation)?;
                let is_channel = chat.kind == ConversationKind::Channel;
                is_channel.then_some(()).ok_or(Unavailable)
            }
            DocHome::Project { project } => self.can_talk(by, project).map(|_| ()),
            DocHome::Unknown => Err(Invalid),
        }
    }

    fn writable(&self, by: MemberId, id: DocId) -> Outcomes<&Row> {
        let row = self.docs.rows.get(&id).ok_or(Unavailable)?;
        self.can_write_docs(by, row.it.home)?;
        (!row.is_deleted).then_some(row).ok_or(Unavailable)
    }

    fn seen_doc(&self, by: MemberId, id: DocId) -> Outcomes<&Row> {
        let row = self.docs.rows.get(&id).ok_or(Unavailable)?;
        self.can_talk_docs(by, row.it.home)?;
        (!row.is_deleted).then_some(row).ok_or(Unavailable)
    }

    fn commented(&self, by: MemberId, id: DocCommentId) -> Outcomes<&DocComment> {
        let kept = self.docs.comments.get(&id).ok_or(Unavailable)?;
        self.seen_doc(by, kept.it.doc)?;
        (!kept.is_deleted).then_some(&kept.it).ok_or(Unavailable)
    }

    fn doc_mut(&mut self, id: DocId) -> &mut Row {
        self.docs.rows.get_mut(&id).expect("it was there")
    }

    fn doc_comment_mut(&mut self, id: DocCommentId) -> &mut Kept<DocComment> {
        self.docs.comments.get_mut(&id).expect("it was there")
    }

    fn has_room(&self, home: DocHome) -> Outcomes {
        let living = self.docs.rows.values().filter(|it| !it.is_deleted);
        let count = living.filter(|it| it.it.home == home).count();
        (count < limits::DOCS).then_some(()).ok_or(FULL)
    }

    fn note_doc(&mut self, id: DocId, was: bool) {
        let row = &self.docs.rows[&id];
        let scope = Some(row.it.home.scope());
        let after = scope.filter(|_| !row.is_deleted);
        self.note(RecordKey::Doc { id }, scope.filter(|_| was), after);
    }

    fn note_doc_comment(&mut self, id: DocCommentId, was: bool) {
        let kept = &self.docs.comments[&id];
        let scope = Some(kept.it.home.scope());
        let after = scope.filter(|_| !kept.is_deleted);
        self.note(RecordKey::DocComment { id }, scope.filter(|_| was), after);
    }

    pub(super) fn doc_record(&self, id: DocId) -> Option<Doc> {
        let row = self.docs.rows.get(&id).filter(|it| !it.is_deleted)?;
        let mut doc = row.it.clone();
        doc.places
            .retain(|it| !self.docs.comments[&it.comment].is_deleted);
        Some(doc)
    }

    pub(super) fn doc_comment_record(&self, id: DocCommentId) -> Option<DocComment> {
        self.docs.comments.get(&id)?;
        self.has_doc_comment(id)
            .then(|| self.doc_comment(id).clone())
    }

    pub(super) fn doc_keys(&self, scope: Scope) -> Vec<RecordKey> {
        let rows = self.docs.rows.values().map(|it| &it.it);
        let rows = rows.filter(|it| it.home.scope() == scope);
        let comments = self.docs.comments.values().map(|it| &it.it);
        let comments = comments.filter(|it| it.home.scope() == scope);
        // A comment before its document, which is the least handy.
        let comments = comments.map(|it| RecordKey::DocComment { id: it.id });
        comments
            .chain(rows.map(|it| RecordKey::Doc { id: it.id }))
            .collect()
    }

    /// `None` if the command is about something else.
    pub(super) fn docs(&mut self, by: MemberId, command: &Command) -> Option<Outcomes> {
        Some(match command {
            Command::CreateDoc { id, home, text } => self.create_doc(by, *id, *home, text),
            Command::WriteDoc {
                doc,
                from,
                to,
                guessed,
                restores,
            } => self.write_doc(by, *doc, [from, to], guessed, *restores),
            Command::DeleteDoc { doc, only_if_blank } => self.delete_doc(by, *doc, *only_if_blank),
            Command::RestoreDoc { doc } => self.restore_doc(by, *doc),
            Command::CommentDoc {
                id,
                doc,
                passage,
                body,
            } => self.comment_doc(by, (*id, *doc), passage.as_ref(), body),
            Command::AnswerDocComment { comment, body } => self.answer_doc(by, *comment, body),
            Command::ResolveDocComment {
                comment,
                is_resolved,
            } => self.commented(by, *comment).cloned().map(|it| {
                if it.resolved.is_some() != *is_resolved {
                    self.doc_comment_mut(*comment).it.resolved = is_resolved.then_some(by);
                    self.note_doc_comment(*comment, true);
                }
            }),
            Command::DeleteDocComment { comment } => self.set_doc_comment(by, *comment, true),
            Command::RestoreDocComment { comment } => self.set_doc_comment(by, *comment, false),
            _ => return None,
        })
    }

    fn create_doc(&mut self, by: MemberId, id: DocId, home: DocHome, text: &DocText) -> Outcomes {
        sound(text)?;
        self.can_write_docs(by, home)?;
        self.has_room(home)?;
        if self.knows_doc(id) {
            return Err(Unavailable);
        }
        let at = real_time();
        let now = DocVersion {
            number: 1,
            title: text.title.clone(),
            body: text.body.clone(),
            by,
            from: at,
            at,
            restored: None,
        };
        let row = Row {
            it: Doc {
                id,
                home,
                author: by,
                now,
                places: Vec::new(),
            },
            older: Vec::new(),
            is_deleted: false,
        };
        self.docs.rows.insert(id, row);
        self.note_doc(id, false);
        Ok(())
    }

    fn real_keys(&self, by: MemberId, from: &str, to: &str, guessed: &[GuessedKey]) -> String {
        let mut body = to.to_owned();
        let mut real = Vec::new();
        for (nth, guess) in guessed.iter().enumerate() {
            let task = self.tasks.get(&guess.task).filter(|it| !it.is_deleted);
            let task = task.map(|it| (it.it.project, it.it.number));
            if let Some((id, number)) = task.filter(|it| self.sees(by, Scope::Project { id: it.0 }))
            {
                let sign = format!("\0{nth}\0");
                body = merge::correct_key(from, &body, &guess.key, &sign);
                real.push((sign, format!("{}-{number}", self.projects[&id].0.prefix)));
            }
        }
        let real = real.into_iter();
        real.fold(body, |body, (sign, key)| body.replace(&sign, &key))
    }

    fn write_doc(
        &mut self,
        by: MemberId,
        id: DocId,
        [from, to]: [&DocText; 2],
        guessed: &[GuessedKey],
        restores: Option<u32>,
    ) -> Outcomes {
        sound(from)?;
        sound(to)?;
        if guessed.len() > 20 {
            return Err(Invalid);
        }
        self.writable(by, id)?;
        let to = DocText {
            title: to.title.clone(),
            body: self.real_keys(by, &from.body, &to.body, guessed),
        };
        let at = real_time();
        let row = self.docs.rows.get_mut(&id).expect("it");
        let before = text_of(&row.it.now);
        let written = merge::write(from, &to, &before);
        if written.text == before {
            return Ok(());
        }
        let mut old = row.older.iter();
        let brought = restores.and_then(|it| old.find(|old| old.number == it).map(|it| it.at));
        let now = &mut row.it.now;
        let minutes = (at.unix_millis() - now.from.unix_millis()) / 60_000;
        let goes_on = now.by == by
            && now.restored.is_none()
            && minutes < limits::DOC_SITTING
            && !written.is_over
            && restores.is_none();
        if !goes_on {
            row.older.push(now.clone());
            now.number += 1;
            now.from = at;
        }
        (now.title, now.body) = (written.text.title, written.text.body);
        (now.by, now.at, now.restored) = (by, at, brought);
        let extra = row.older.len().saturating_sub(limits::DOC_VERSIONS);
        row.older.drain(..extra);

        let (old, new) = (lines(&before.body), lines(&row.it.now.body));
        let follow = page::follow(&old, &new);
        let known = std::mem::take(&mut row.it.places);
        let mut gone = Vec::new();
        for kept in self.docs.comments.values_mut().filter(|it| it.it.doc == id) {
            let comment = &mut kept.it;
            let was = known.iter().find(|it| it.comment == comment.id);
            let part = if let Some(was) = was {
                let was = usize::try_from(was.part).expect("small");
                let part = follow.get(was).copied().flatten();
                if part.is_none() {
                    comment.passage = Some(cut(&old[was]));
                    gone.push(comment.id);
                }
                part
            } else {
                let passage = comment.passage.as_ref();
                passage.and_then(|it| new.iter().position(|line| cut(line) == *it))
            };
            row.it.places.extend(part.map(|it| DocPlace {
                comment: comment.id,
                part: small(it),
            }));
        }
        self.note_doc(id, true);
        for id in gone {
            if !self.docs.comments[&id].is_deleted {
                self.note_doc_comment(id, true);
            }
        }
        Ok(())
    }

    fn delete_doc(&mut self, by: MemberId, id: DocId, only_if_blank: bool) -> Outcomes {
        let now = self.writable(by, id)?.it.now.clone();
        let mut said = self.docs.comments.values();
        let is_said = said.any(|it| it.it.doc == id && !it.is_deleted);
        let is_blank = now.number == 1
            && now.title.trim().is_empty()
            && now.body.trim().is_empty()
            && !is_said;
        if !only_if_blank || is_blank {
            self.doc_mut(id).is_deleted = true;
            self.note_doc(id, true);
        }
        Ok(())
    }

    fn restore_doc(&mut self, by: MemberId, id: DocId) -> Outcomes {
        let row = self.docs.rows.get(&id).ok_or(Unavailable)?;
        let (home, is_deleted) = (row.it.home, row.is_deleted);
        self.can_write_docs(by, home)?;
        if !is_deleted {
            return Ok(());
        }
        self.has_room(home)?;
        self.doc_mut(id).is_deleted = false;
        self.note_doc(id, false);
        let said = self.docs.comments.values();
        let said = said.filter(|it| it.it.doc == id && !it.is_deleted);
        for id in said.map(|it| it.it.id).collect::<Vec<_>>() {
            self.note_doc_comment(id, false);
        }
        Ok(())
    }

    fn comment_doc(
        &mut self,
        by: MemberId,
        (id, doc): (DocCommentId, DocId),
        passage: Option<&wire::Passage>,
        body: &str,
    ) -> Outcomes {
        let body = text(body, limits::COMMENT)?;
        let home = self.seen_doc(by, doc)?.it.home;
        if self.knows_doc_comment(id) {
            return Err(Unavailable);
        }
        let row = self.doc_mut(doc);
        let part = passage.and_then(|it| {
            let lines = lines(&row.it.now.body);
            let seen = usize::try_from(it.part).ok();
            let seen = seen.filter(|ix| lines.get(*ix).is_some_and(|line| cut(line) == it.text));
            seen.or_else(|| lines.iter().position(|line| cut(line) == it.text))
        });
        row.it.places.extend(part.map(|it| DocPlace {
            comment: id,
            part: small(it),
        }));
        let it = DocComment {
            id,
            doc,
            home,
            author: by,
            at: real_time(),
            body: body.clone(),
            passage: passage.map(|it| it.text.clone()),
            answers: Vec::new(),
            resolved: None,
        };
        let is_deleted = false;
        self.docs.comments.insert(id, Kept { it, is_deleted });
        self.note_doc_comment(id, false);
        if part.is_some() {
            self.note_doc(doc, true);
        }
        self.tell_doc_comment(by, id, &body, &[]);
        Ok(())
    }

    fn answer_doc(&mut self, by: MemberId, id: DocCommentId, body: &str) -> Outcomes {
        let body = text(body, limits::COMMENT)?;
        let comment = self.commented(by, id)?;
        if comment.answers.len() >= limits::DOC_ANSWERS {
            return Err(FULL);
        }
        let mut part = vec![comment.author];
        part.extend(comment.answers.iter().map(|it| it.author));
        let comment = &mut self.doc_comment_mut(id).it;
        comment.resolved = None;
        comment.answers.push(DocAnswer {
            author: by,
            at: real_time(),
            body: body.clone(),
        });
        self.note_doc_comment(id, true);
        self.tell_doc_comment(by, id, &body, &part);
        Ok(())
    }

    fn set_doc_comment(&mut self, by: MemberId, id: DocCommentId, is_deleted: bool) -> Outcomes {
        let kept = self.docs.comments.get(&id).ok_or(Unavailable)?.clone();
        let row = self.seen_doc(by, kept.it.doc)?;
        if kept.it.author != by {
            return Err(Unavailable);
        }
        if kept.is_deleted == is_deleted {
            return Ok(());
        }
        let has_place = row.line(id).is_some();
        self.doc_comment_mut(id).is_deleted = is_deleted;
        self.note_doc_comment(id, is_deleted);
        if has_place {
            self.note_doc(kept.it.doc, true);
        }
        Ok(())
    }

    /// `part` are those who said something below it before.
    fn tell_doc_comment(&mut self, by: MemberId, id: DocCommentId, body: &str, part: &[MemberId]) {
        let comment = self.doc_comment(id).clone();
        let scope = comment.home.scope();
        let people = self.members.values().filter(|it| it.is_active);
        let people: Vec<_> = people.map(|it| it.id).collect();
        let seeing = people.into_iter().filter(|it| self.sees(*it, scope));
        let people: Vec<_> = seeing.collect();
        let called = self.called(by, body, &people);
        let began = self.docs.rows[&comment.doc].it.author;
        for who in people.into_iter().filter(|it| *it != by) {
            let about = About::DocComment(id);
            let known = self.row_of(who, about).map(|it| &it.it);
            let stays = known.is_some_and(|it| it.reason == InboxReason::Mention && is_unread(it));
            let reason = if called.contains(&who) {
                InboxReason::Mention
            } else if part.contains(&who) {
                InboxReason::Reply
            } else if began == who {
                InboxReason::DocComment
            } else {
                continue;
            };
            let reason = if stays { InboxReason::Mention } else { reason };
            self.raise(who, (about, Class::Words), reason, by, real_time());
        }
    }

    // Sharing

    pub(super) fn share_doc(&self, by: MemberId, id: DocId) -> Outcomes<DocLink> {
        let row = self.docs.rows.get(&id).filter(|it| !it.is_deleted);
        let doc = &row.ok_or(Unavailable)?.it;
        let is_mine = matches!(
            doc.home,
            DocHome::Project { project } if self.projects[&project].1.is_some()
        );
        if is_mine || !self.sees(by, doc.home.scope()) {
            return Err(Unavailable);
        }
        Ok(DocLink {
            doc: id,
            home: doc.home,
            was: doc.now.title.clone(),
        })
    }
}

fn is_unread(it: &wire::InboxItem) -> bool {
    !it.is_read && !it.is_cleared
}
