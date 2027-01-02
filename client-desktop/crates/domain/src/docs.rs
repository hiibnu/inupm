//! Documents: pages that belong to a channel or a project and outlast the talk
//! there.

use crate::codec::stored;
use inupm_protocol::{self as wire, Capability, limits};
use std::{cmp::Reverse, ops::Range, sync::Arc};

use crate::{
    ConversationId, Cue, Destination, DocCommentId, DocId, DocVersionId, MemberId, MessagePath,
    Moment, ProjectId, Query, TaskId, Workspace, merge, page,
};

/// Changes by one person within this time are one version.
const SITTING: u32 = 30;

/// What a document belongs to. Whoever sees that sees the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocHome {
    Channel(ConversationId),
    Project(ProjectId),
}

/// The whole document as someone left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocVersion {
    pub id: DocVersionId,
    /// May be empty while someone is writing the first words.
    pub title: Arc<str>,
    pub body: Arc<str>,
    pub by: MemberId,
    /// When this version began, and when it was changed last.
    pub from: Moment,
    pub at: Moment,
    /// When the version was made that this one brought back.
    pub restored: Option<Moment>,
}

/// The part of a document that a comment is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    /// What it says, or said when it was last there.
    pub text: Arc<str>,
    /// Its place among the parts. `None` once it is gone.
    pub part: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocAnswer {
    pub author: MemberId,
    pub at: Moment,
    pub body: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocComment {
    pub id: DocCommentId,
    pub author: MemberId,
    pub at: Moment,
    pub body: Arc<str>,
    /// `None` if it is about the whole page.
    pub passage: Option<Passage>,
    pub answers: Vec<DocAnswer>,
    /// Who said that it is dealt with.
    pub resolved: Option<MemberId>,
    pub(crate) is_deleted: bool,
}

#[derive(Clone, Debug)]
pub struct Doc {
    pub id: DocId,
    pub home: DocHome,
    pub author: MemberId,
    /// The oldest first and never empty. The last one is what it says now. On a
    /// server it is the only one, and the others are in [`Loaded::older`].
    pub(crate) versions: Vec<DocVersion>,
    pub(crate) comments: Vec<DocComment>,
    pub(crate) is_deleted: bool,
    pub(crate) loaded: Loaded,
}

/// What only the copy of a server needs to know about a document. It is not in
/// a file.
#[derive(Clone, Debug, Default)]
pub(crate) struct Loaded {
    /// What it was written from, as long as nobody changed it here since.
    pub from: Option<Records>,
    /// The versions before the one of now that are here, the newest first.
    pub older: Vec<DocVersion>,
    /// The version that was just brought back.
    pub restores: Option<DocVersionId>,
    /// The last versions that were brought back here.
    undos: Vec<Undo>,
    /// The server did not say yet that it has the text.
    pub is_waiting: bool,
}

/// The records behind a document, and the time zone they were written in.
#[derive(Clone, Debug)]
pub(crate) struct Records {
    pub doc: Arc<wire::Doc>,
    pub comments: Vec<Arc<wire::DocComment>>,
    pub utc_offset: i64,
}

#[derive(Clone, Debug)]
struct Undo {
    made: DocVersionId,
    /// The title and the text that came back, and those from before.
    brought: wire::DocText,
    before: wire::DocText,
}

/// A notice offers to take back only the last ones.
const MOST_UNDOS: usize = 10;

/// What a shared document is called. The message still says it after the
/// document is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedDoc {
    pub id: DocId,
    pub title: Arc<str>,
}

impl SharedDoc {
    /// One in a home out of sight, of which this device knows nothing.
    pub(crate) fn unseen() -> Self {
        Self {
            id: DocId(0),
            title: "".into(),
        }
    }

    pub fn is_unseen(&self) -> bool {
        self.id == DocId(0)
    }
}

impl Doc {
    /// What it says now.
    pub fn now(&self) -> &DocVersion {
        // There is always one, see `Workspace::create_doc`.
        &self.versions[self.versions.len() - 1]
    }

    pub fn title(&self) -> &Arc<str> {
        &self.now().title
    }

    pub fn body(&self) -> &Arc<str> {
        &self.now().body
    }

    /// Every version, the newest first. On a server those that are here, see
    /// [`Workspace::past_versions`].
    pub fn versions(&self) -> impl Iterator<Item = &DocVersion> {
        self.versions.iter().rev().chain(&self.loaded.older)
    }

    pub fn version(&self, id: DocVersionId) -> Option<&DocVersion> {
        self.versions().find(|version| version.id == id)
    }

    pub(crate) fn text(&self) -> wire::DocText {
        text_of(self.now())
    }

    /// The oldest first, also those that are dealt with.
    pub fn comments(&self) -> impl Iterator<Item = &DocComment> {
        self.comments.iter().filter(|comment| !comment.is_deleted)
    }

    pub fn comment(&self, id: DocCommentId) -> Option<&DocComment> {
        self.comments().find(|comment| comment.id == id)
    }

    pub fn open_comments(&self) -> impl Iterator<Item = &DocComment> {
        self.comments().filter(|comment| comment.resolved.is_none())
    }

    /// Lets the comments stay with their passages after the text changed.
    fn follow_passages(&mut self, before: &str) {
        let texts = |body: &str| -> Vec<Arc<str>> {
            let parts = page::parts(body).into_iter();
            parts.map(|part| part.text.into()).collect()
        };
        let (old, new) = (texts(before), texts(self.body()));
        let places = page::follow(&old, &new);
        let passages = self.comments.iter_mut();
        for passage in passages.filter_map(|comment| comment.passage.as_mut()) {
            passage.part = match passage.part {
                Some(part) => places.get(part).copied().flatten(),
                // It may have come back.
                None => new.iter().position(|text| *text == passage.text),
            };
            if let Some(text) = passage.part.and_then(|part| new.get(part)) {
                passage.text = text.clone();
            }
        }
    }
}

impl Workspace {
    fn sees_home(&self, home: DocHome) -> bool {
        match home {
            DocHome::Channel(chat) => self.is_visible(chat),
            DocHome::Project(project) => self.project(project).is_some(),
        }
    }

    /// Whether the current member may write documents there. Guests only read
    /// those of a project and comment on them.
    pub fn can_write_docs(&self, home: DocHome) -> bool {
        let can_work = match home {
            DocHome::Channel(_) => true,
            DocHome::Project(project) => self.can_work_in(project),
        };
        can_work && self.can_comment_docs(home)
    }

    pub fn can_comment_docs(&self, home: DocHome) -> bool {
        if !self.offers(Capability::Documents) {
            return false;
        }
        match home {
            DocHome::Channel(chat) => {
                let is_channel = self
                    .conversation(chat)
                    .is_some_and(crate::Conversation::is_channel);
                is_channel && self.can_write(chat)
            }
            DocHome::Project(project) => self.is_project_open(project),
        }
    }

    pub fn doc(&self, id: DocId) -> Option<&Doc> {
        let doc = self.docs.iter().find(|doc| doc.id == id)?;
        (!doc.is_deleted && self.sees_home(doc.home)).then_some(doc)
    }

    fn writable_doc(&mut self, id: DocId) -> Option<&mut Doc> {
        let home = self.doc(id)?.home;
        if !self.can_write_docs(home) {
            return None;
        }
        self.any_doc_mut(id)
    }

    fn commentable_doc(&mut self, id: DocId) -> Option<&mut Doc> {
        let home = self.doc(id)?.home;
        if !self.can_comment_docs(home) {
            return None;
        }
        self.any_doc_mut(id)
    }

    /// Also a deleted one.
    fn any_doc_mut(&mut self, id: DocId) -> Option<&mut Doc> {
        let doc = self.docs.iter_mut().find(|doc| doc.id == id)?;
        doc.loaded.from = None;
        Some(doc)
    }

    /// A server keeps no text with the character zero.
    fn sound(&self, text: &str) -> String {
        if self.is_on_server() {
            text.replace('\0', "")
        } else {
            text.to_owned()
        }
    }

    /// A title is always one line, and no longer than a server takes.
    fn doc_title(&self, typed: &str) -> Arc<str> {
        let title = limits::clean_title(&self.sound(typed));
        let end = title.char_indices().nth(limits::DOC_TITLE);
        match end.filter(|_| self.is_on_server()) {
            Some((end, _)) => title[..end].trim_end().into(),
            None => title.into(),
        }
    }

    pub(crate) fn next_doc_id(&mut self) -> u64 {
        let id = self.mint_id();
        id.unwrap_or_else(|| self.next_keep())
    }

    /// Every document that can be opened, the one changed last first.
    pub fn all_docs(&self) -> Vec<&Doc> {
        let docs = self.docs.iter();
        let mut docs: Vec<_> = docs
            .filter(|doc| !doc.is_deleted && self.sees_home(doc.home))
            .collect();
        docs.sort_by_key(|doc| Reverse((doc.now().at, doc.id)));
        docs
    }

    /// The documents in one place. A channel also shows those of its project.
    pub fn docs_in(&self, home: DocHome) -> Vec<&Doc> {
        let project = match home {
            DocHome::Channel(chat) => self.channel_project(chat).map(DocHome::Project),
            DocHome::Project(_) => None,
        };
        let mut docs = self.all_docs();
        docs.retain(|doc| doc.home == home || Some(doc.home) == project);
        docs
    }

    /// Documents whose title or text fits, those with the words in the title
    /// first. An empty query lets all through.
    pub fn find_docs(&self, home: Option<DocHome>, query: &Query) -> Vec<&Doc> {
        let mut docs = match home {
            Some(home) => self.docs_in(home),
            None => self.all_docs(),
        };
        if query.is_blank() {
            return docs;
        }
        docs.retain(|doc| {
            let text = format!("{} {}", doc.title(), page::page_text(doc.body()));
            query.score(&text).is_some()
        });
        docs.sort_by_key(|doc| Reverse(query.score(doc.title())));
        docs
    }

    pub fn create_doc(&mut self, home: DocHome, title: &str, body: &str) -> Option<DocId> {
        self.create_doc_by(home, title, body, (self.me, self.now()))
    }

    pub(crate) fn create_doc_by(
        &mut self,
        home: DocHome,
        title: &str,
        body: &str,
        (by, at): (MemberId, Moment),
    ) -> Option<DocId> {
        if !self.can_write_docs(home) {
            return None;
        }
        let id = DocId(self.next_doc_id());
        let first = if self.is_on_server() {
            1
        } else {
            self.next_keep()
        };
        let version = DocVersion {
            id: DocVersionId(first),
            title: self.doc_title(title),
            body: self.sound(body).into(),
            by,
            from: at,
            at,
            restored: None,
        };
        self.docs.push(Doc {
            id,
            home,
            author: by,
            versions: vec![version],
            comments: Vec::new(),
            is_deleted: false,
            loaded: Loaded::default(),
        });
        Some(id)
    }

    /// Keeps what someone typed. One sitting is one version, and what another
    /// person left stays as it was.
    pub fn write_doc(&mut self, id: DocId, title: &str, body: &str) -> bool {
        self.write_doc_by(id, title, body, (self.me, self.now()))
    }

    /// Keeps what was typed right before the place of the document was closed.
    pub fn write_last_words(&mut self, id: DocId, title: &str, body: &str) -> bool {
        self.put_words(id, title, body, (self.me, self.now()))
    }

    pub(crate) fn write_doc_by(
        &mut self,
        id: DocId,
        title: &str,
        body: &str,
        by: (MemberId, Moment),
    ) -> bool {
        self.writable_doc(id).is_some() && self.put_words(id, title, body, by)
    }

    fn put_words(
        &mut self,
        id: DocId,
        title: &str,
        body: &str,
        (by, at): (MemberId, Moment),
    ) -> bool {
        let next = self.next_version(id);
        let (title, body) = (self.doc_title(title), self.sound(body));
        let is_on_server = self.is_on_server();
        let mut docs = self.docs.iter_mut();
        let Some(doc) = docs.find(|doc| doc.id == id && !doc.is_deleted) else {
            return false;
        };
        let last = doc.now();
        if last.title == title && *last.body == *body {
            return false;
        }
        let goes_on =
            last.by == by && last.restored.is_none() && at.minutes_since(last.from) < SITTING;
        let (from, id) = if goes_on {
            (last.from, last.id)
        } else {
            (at, next)
        };
        let before = last.body.clone();
        if is_on_server {
            doc.versions.clear();
            (doc.loaded.from, doc.loaded.restores) = (None, None);
        } else if goes_on {
            doc.versions.pop();
        }
        doc.versions.push(DocVersion {
            id,
            title,
            body: body.into(),
            by,
            from,
            at,
            restored: None,
        });
        doc.follow_passages(&before);
        true
    }

    /// The server counts them itself, so there this is a guess.
    fn next_version(&mut self, id: DocId) -> DocVersionId {
        if self.is_on_server() {
            let doc = self.docs.iter().find(|doc| doc.id == id);
            return DocVersionId(doc.map_or(1, |doc| doc.now().id.0 + 1));
        }
        DocVersionId(self.next_keep())
    }

    /// Brings back what a document said once, as a new version on top.
    pub fn restore_version(&mut self, id: DocId, version: DocVersionId) -> Option<DocVersionId> {
        let (by, at, next) = (self.me, self.now(), self.next_version(id));
        let is_on_server = self.is_on_server();
        let doc = self.writable_doc(id)?;
        let old = doc.version(version)?.clone();
        let now = doc.now();
        if now.id == version || (&now.title, &now.body) == (&old.title, &old.body) {
            return None;
        }
        let before = now.body.clone();
        if is_on_server {
            let undo = Undo {
                made: next,
                brought: text_of(&old),
                before: text_of(now),
            };
            doc.loaded.undos.retain(|it| it.made != next);
            doc.loaded.undos.push(undo);
            let extra = doc.loaded.undos.len().saturating_sub(MOST_UNDOS);
            doc.loaded.undos.drain(..extra);
            doc.loaded.restores = Some(version);
            doc.versions.clear();
        }
        doc.versions.push(DocVersion {
            id: next,
            by,
            from: at,
            at,
            restored: Some(old.at),
            ..old
        });
        doc.follow_passages(&before);
        Some(next)
    }

    /// Takes back [`Self::restore_version`], in any order. What was written
    /// after it stays. On a server that is one more version.
    pub fn undo_restore(&mut self, id: DocId, version: DocVersionId) -> bool {
        if self.is_on_server() {
            let Some(doc) = self.writable_doc(id) else {
                return false;
            };
            let undos = &mut doc.loaded.undos;
            let Some(ix) = undos.iter().position(|it| it.made == version) else {
                return false;
            };
            let undo = undos.remove(ix);
            let text = merge::write(&undo.brought, &undo.before, &doc.text()).text;
            return self.write_doc(id, &text.title, &text.body);
        }
        let Some(doc) = self.writable_doc(id) else {
            return false;
        };
        let is_it = |it: &DocVersion| it.id == version && it.restored.is_some();
        let Some(ix) = doc.versions.iter().position(is_it).filter(|ix| *ix > 0) else {
            return false;
        };
        let before = doc.body().clone();
        doc.versions.remove(ix);
        doc.follow_passages(&before);
        true
    }

    pub fn delete_doc(&mut self, id: DocId) -> bool {
        let doc = self.writable_doc(id);
        doc.is_some_and(|doc| !std::mem::replace(&mut doc.is_deleted, true))
    }

    /// Takes back [`Self::delete_doc`].
    pub fn return_doc(&mut self, id: DocId) -> bool {
        let doc = self.any_doc_mut(id);
        doc.is_some_and(|doc| std::mem::replace(&mut doc.is_deleted, false))
    }

    // Comments

    /// Comments on one part of a document, or on the whole page. Blank text is
    /// ignored.
    pub fn comment_doc(
        &mut self,
        id: DocId,
        part: Option<usize>,
        body: &str,
    ) -> Option<DocCommentId> {
        let said = self.comment_doc_by(id, part, body, (self.me, self.now()))?;
        self.hope_for(Cue::CommentedDoc(id, said));
        Some(said)
    }

    /// Comments on a line that went while the comment was written.
    pub fn comment_doc_on_gone(
        &mut self,
        id: DocId,
        line: &str,
        body: &str,
    ) -> Option<DocCommentId> {
        let passage = Passage {
            text: line.into(),
            part: None,
        };
        let said = self.put_doc_comment(id, Some(passage), body, (self.me, self.now()))?;
        self.hope_for(Cue::CommentedDoc(id, said));
        Some(said)
    }

    pub(crate) fn comment_doc_by(
        &mut self,
        id: DocId,
        part: Option<usize>,
        body: &str,
        by: (MemberId, Moment),
    ) -> Option<DocCommentId> {
        let passage = match part {
            None => None,
            Some(ix) => Some(Passage {
                text: page::parts(self.doc(id)?.body())
                    .get(ix)?
                    .text
                    .as_str()
                    .into(),
                part: Some(ix),
            }),
        };
        self.put_doc_comment(id, passage, body, by)
    }

    fn put_doc_comment(
        &mut self,
        id: DocId,
        passage: Option<Passage>,
        body: &str,
        (author, at): (MemberId, Moment),
    ) -> Option<DocCommentId> {
        let (next, body) = (DocCommentId(self.next_doc_id()), self.sound(body));
        let body = limits::clean_text(&body);
        let doc = self.commentable_doc(id).filter(|_| !body.is_empty())?;
        doc.comments.push(DocComment {
            id: next,
            author,
            at,
            body: body.into(),
            passage,
            answers: Vec::new(),
            resolved: None,
            is_deleted: false,
        });
        self.note_doc_comment(id, next);
        Some(next)
    }

    fn doc_comment_mut(&mut self, doc: DocId, id: DocCommentId) -> Option<&mut DocComment> {
        let mut comments = self.commentable_doc(doc)?.comments.iter_mut();
        comments.find(|comment| comment.id == id)
    }

    /// Answers a comment, which also opens it again.
    pub fn answer_doc_comment(&mut self, doc: DocId, id: DocCommentId, body: &str) -> bool {
        let is_said = self.answer_doc_comment_by(doc, id, body, (self.me, self.now()));
        if is_said {
            self.hope_for(Cue::CommentedDoc(doc, id));
        }
        is_said
    }

    pub(crate) fn answer_doc_comment_by(
        &mut self,
        doc: DocId,
        id: DocCommentId,
        body: &str,
        (author, at): (MemberId, Moment),
    ) -> bool {
        let body = self.sound(body);
        let body = limits::clean_text(&body);
        let comment = self.doc_comment_mut(doc, id);
        let Some(comment) = comment.filter(|it| !it.is_deleted && !body.is_empty()) else {
            return false;
        };
        comment.resolved = None;
        comment.answers.push(DocAnswer {
            author,
            at,
            body: body.into(),
        });
        self.note_doc_comment(doc, id);
        true
    }

    /// Whoever may only comment resolves only their own.
    pub fn can_resolve(&self, doc: DocId, comment: &DocComment) -> bool {
        let home = self.doc(doc).map(|doc| doc.home);
        home.is_some_and(|home| {
            self.can_write_docs(home) || self.can_comment_docs(home) && comment.author == self.me
        })
    }

    /// Says that a comment is dealt with, or opens it again.
    pub fn resolve_doc_comment(&mut self, doc: DocId, id: DocCommentId, is_resolved: bool) -> bool {
        let me = self.me;
        let mut comments = self.doc(doc).into_iter().flat_map(|doc| &doc.comments);
        let found = comments.find(|comment| comment.id == id);
        if !found.is_some_and(|comment| self.can_resolve(doc, comment)) {
            return false;
        }
        let comment = self.doc_comment_mut(doc, id);
        let Some(comment) = comment.filter(|it| it.resolved.is_some() != is_resolved) else {
            return false;
        };
        comment.resolved = is_resolved.then_some(me);
        true
    }

    /// Deletes one's own comment with its answers.
    pub fn delete_doc_comment(&mut self, doc: DocId, id: DocCommentId) -> bool {
        let me = self.me;
        let comment = self.doc_comment_mut(doc, id);
        comment.is_some_and(|it| it.author == me && !std::mem::replace(&mut it.is_deleted, true))
    }

    /// Takes back [`Self::delete_doc_comment`].
    pub fn return_doc_comment(&mut self, doc: DocId, id: DocCommentId) -> bool {
        let doc = self.any_doc_mut(doc);
        let mut comments = doc.into_iter().flat_map(|doc| &mut doc.comments);
        let comment = comments.find(|comment| comment.id == id);
        comment.is_some_and(|it| std::mem::replace(&mut it.is_deleted, false))
    }

    // Links

    /// Sends a document to others, with a few own words if there are any. A
    /// server refuses one that nobody else can open.
    pub fn share_doc(&mut self, id: DocId, to: Destination, note: &str) -> Option<MessagePath> {
        if self.is_on_server() && self.is_doc_mine(id) {
            return None;
        }
        let doc = self.doc(id)?;
        let title = doc.title().clone();
        self.bring(to, note, |message| {
            message.doc = Some(Arc::new(SharedDoc { id, title }));
        })
    }

    /// Whether some of the people in a conversation may not open a document.
    pub fn is_doc_private(&self, id: DocId) -> bool {
        self.doc(id).is_some_and(|doc| match doc.home {
            DocHome::Channel(chat) => self.conversation(chat).is_none_or(|it| it.is_private),
            DocHome::Project(project) => self.is_private(project),
        })
    }

    /// Whether nobody else can open a document.
    pub fn is_doc_mine(&self, id: DocId) -> bool {
        let home = self.doc(id).map(|doc| doc.home);
        matches!(home, Some(DocHome::Project(project)) if self.is_private(project))
    }

    /// The keys of tasks in a text, in order, also former ones.
    pub fn task_keys(&self, text: &str) -> Vec<(Range<usize>, TaskId)> {
        let is_word = |letter: char| letter.is_alphanumeric();
        let mut found = Vec::new();
        for (dash, _) in text.match_indices('-') {
            let before = text[..dash].rsplit(|it| !is_word(it)).next();
            let after = text[dash + 1..].split(|it| !is_word(it)).next();
            let (Some(prefix), Some(number)) = (before, after) else {
                continue;
            };
            let is_key = prefix.starts_with(char::is_alphabetic)
                && !number.is_empty()
                && number.bytes().all(|byte| byte.is_ascii_digit());
            if !is_key {
                continue;
            }
            let range = dash - prefix.len()..dash + 1 + number.len();
            let key = text[range.clone()].to_uppercase();
            let mut tasks = self.tasks();
            let task = tasks.find(|task| {
                *task.key == *key || task.former.iter().any(|former| *former.key == *key)
            });
            found.extend(task.map(|task| (range, task.id)));
        }
        found
    }

    /// Adds the key of a task to the end of the line it was made from.
    pub fn note_task_in_doc(&mut self, id: DocId, part: usize, task: TaskId) -> bool {
        let (Some(task), Some(doc)) = (self.task(task), self.doc(id)) else {
            return false;
        };
        let parts = page::parts(doc.body());
        let Some(part) = parts.get(part).filter(|it| it.kind != page::PartKind::Code) else {
            return false;
        };
        let (head, tail) = doc.body().split_at(part.source.end);
        let body = format!("{} ({}){tail}", head.trim_end(), task.key);
        let title = doc.title().clone();
        self.write_doc(id, &title, &body)
    }

    /// Takes back [`Self::note_task_in_doc`]. The key may have changed since.
    pub fn forget_task_in_doc(&mut self, id: DocId, task: TaskId) -> bool {
        let (Some(task), Some(doc)) = (self.task(task), self.doc(id)) else {
            return false;
        };
        let former = task.former.iter().rev().map(|it| &it.key);
        let marks = std::iter::once(&task.key).chain(former);
        let mut marks = marks.map(|key| format!(" ({key})"));
        let Some(mark) = marks.find(|mark| doc.body().contains(mark)) else {
            return false;
        };
        let body = doc.body().replacen(&mark, "", 1);
        let title = doc.title().clone();
        self.write_doc(id, &title, &body)
    }
}

fn text_of(version: &DocVersion) -> wire::DocText {
    wire::DocText {
        title: version.title.to_string(),
        body: version.body.to_string(),
    }
}

stored! {
    struct SharedDoc { id, title }
    struct Doc {
        id, home, author, versions, comments, is_deleted,
    } except { loaded = Loaded::default() } if (|it| !it.versions.is_empty())
    struct DocVersion { id, title, body, by, from, at, restored }
    struct DocComment { id, author, at, body, passage, answers, resolved, is_deleted }
    struct Passage { text, part }
    struct DocAnswer { author, at, body }
}

stored! {
    enum DocHome { Channel(it), Project(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TaskDraft, WorkClock, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const FINANCE: ConversationId = ConversationId(4);
    const ELSEWHERE: DocHome = DocHome::Channel(FINANCE);

    fn with_doc(body: &str) -> (Workspace, DocId) {
        let mut data = mock::workspace();
        let id = data.create_doc(ELSEWHERE, "  Rencana \n gudang ", body);
        (data, id.expect("it can be written"))
    }

    fn doc(data: &Workspace, id: DocId) -> &Doc {
        data.doc(id).expect("it is there")
    }

    fn wait(data: &mut Workspace, minutes: u32) {
        data.clock = WorkClock::starting_at(data.now().plus_minutes(minutes));
    }

    fn write(data: &mut Workspace, id: DocId, body: &str) {
        assert!(data.write_doc(id, "Rencana", body));
    }

    #[test]
    fn one_sitting_is_one_version() {
        let (mut data, id) = with_doc("a");
        assert_eq!(&**doc(&data, id).title(), "Rencana gudang");
        write(&mut data, id, "ab");
        write(&mut data, id, "abc");
        assert!(!data.write_doc(id, "Rencana", "abc"));
        assert_eq!(doc(&data, id).versions().count(), 1);
        wait(&mut data, 45);
        write(&mut data, id, "abcd");
        assert_eq!(doc(&data, id).versions().count(), 2);
        let rani = (MemberId(2), data.now());
        assert!(data.write_doc_by(id, "Rencana", "dari Rani", rani));
        write(&mut data, id, "dari saya");
        let bodies: Vec<_> = doc(&data, id).versions().map(|it| &*it.body).collect();
        assert_eq!(bodies, ["dari saya", "dari Rani", "abcd", "abc"]);
    }

    #[test]
    fn restored_versions_go_back_in_any_order() {
        for order in [[0, 1], [1, 0]] {
            let (mut data, id) = with_doc("satu");
            wait(&mut data, 45);
            write(&mut data, id, "dua");
            wait(&mut data, 45);
            write(&mut data, id, "tiga");
            let ids: Vec<_> = doc(&data, id).versions().map(|it| it.id).collect();
            assert!(data.restore_version(id, ids[0]).is_none());
            let restored = [ids[2], ids[1]]
                .map(|version| data.restore_version(id, version).expect("it is different"));
            assert_eq!(&**doc(&data, id).body(), "dua");
            for ix in order {
                assert!(data.undo_restore(id, restored[ix]));
                assert!(!data.undo_restore(id, restored[ix]));
            }
            assert_eq!(&**doc(&data, id).body(), "tiga");
            assert_eq!(doc(&data, id).versions().count(), 3);
        }
    }

    #[test]
    fn what_was_written_after_a_restore_stays() {
        let (mut data, id) = with_doc("satu");
        wait(&mut data, 45);
        write(&mut data, id, "dua");
        let first = doc(&data, id).versions().last().expect("a version").id;
        let restored = data.restore_version(id, first).expect("different");
        write(&mut data, id, "satu lagi");
        assert!(data.undo_restore(id, restored));
        assert_eq!(&**doc(&data, id).body(), "satu lagi");
    }

    #[test]
    fn a_comment_follows_its_passage() {
        let (mut data, id) = with_doc("# Judul\nBeli rak\nCat lantai");
        let comment = data.comment_doc(id, Some(1), " Berapa? ").expect("written");
        let passage = |data: &Workspace| {
            let comment = doc(data, id).comment(comment).expect("there");
            let passage = comment.passage.clone().expect("about a line");
            (passage.part, passage.text.to_string())
        };
        write(&mut data, id, "# Judul\n\nPembuka\nBeli rak\nCat lantai");
        assert_eq!(passage(&data), (Some(2), "Beli rak".into()));
        write(
            &mut data,
            id,
            "# Judul\n\nPembuka\nBeli *lima* rak\nCat lantai",
        );
        assert_eq!(passage(&data), (Some(2), "Beli lima rak".into()));
        write(&mut data, id, "# Judul\n\nPembuka\nCat lantai");
        assert_eq!(passage(&data), (None, "Beli lima rak".into()));
        write(&mut data, id, "Beli lima rak");
        assert_eq!(passage(&data), (Some(0), "Beli lima rak".into()));
        assert!(data.comment_doc(id, Some(9), "Di mana?").is_none());
        assert!(data.comment_doc(id, None, "  ").is_none());
    }

    #[test]
    fn a_comment_is_answered_and_dealt_with() {
        let (mut data, id) = with_doc("Isi");
        let comment = data.comment_doc(id, None, "Kurang jelas").expect("written");
        let open = |data: &Workspace| doc(data, id).open_comments().count();
        assert!(data.resolve_doc_comment(id, comment, true));
        assert!(!data.resolve_doc_comment(id, comment, true));
        assert_eq!(open(&data), 0);
        assert!(data.answer_doc_comment(id, comment, "Masih"));
        assert_eq!(open(&data), 1);
        assert!(data.delete_doc_comment(id, comment));
        assert_eq!(doc(&data, id).comments().count(), 0);
        assert!(!data.answer_doc_comment(id, comment, "Halo"));
        assert!(data.return_doc_comment(id, comment));
        assert!(!data.return_doc_comment(id, comment));
        assert_eq!(open(&data), 1);
        let rani = (MemberId(2), data.now());
        let other = data.comment_doc_by(id, None, "Punya Rani", rani);
        assert!(!data.delete_doc_comment(id, other.expect("written")));
    }

    #[test]
    fn a_document_is_as_reachable_as_its_channel() {
        let (mut data, id) = with_doc("Isi");
        data.set_archived(FINANCE, true);
        assert!(data.doc(id).is_some());
        assert!(!data.write_doc(id, "Baru", "Baru") && !data.delete_doc(id));
        assert!(data.comment_doc(id, None, "Halo").is_none());
        data.set_archived(FINANCE, false);
        let left = data.leave_chat(FINANCE).expect("it can be left");
        assert!(data.doc(id).is_none() && data.docs_in(ELSEWHERE).is_empty());
        data.undo_chat_change(&left);
        assert!(data.delete_doc(id) && data.doc(id).is_none());
        assert!(data.return_doc(id) && !data.return_doc(id));
        assert!(data.doc(id).is_some());
        // Two people need no documents of their own.
        let direct = DocHome::Channel(ConversationId(102));
        assert!(data.create_doc(direct, "a", "").is_none());
    }

    #[test]
    fn a_shared_document_keeps_its_name() {
        let (mut data, id) = with_doc("Isi");
        assert!(data.is_doc_private(id));
        let to = Destination::Conversation(LAUNCH);
        let path = data.share_doc(id, to, "").expect("sent");
        data.delete_doc(id);
        let message = data.message_at(path).expect("sent");
        assert!(message.brings_something());
        assert_eq!(message.text(), "Rencana gudang");
    }

    #[test]
    fn a_line_becomes_a_task_that_the_document_names() {
        let (mut data, id) = with_doc("Awal\n- [ ] Beli *rak*  \nAkhir");
        let draft = TaskDraft {
            title: "Beli rak".into(),
            ..TaskDraft::blank(ProjectId(1), MemberId(1))
        };
        let task = data.create_task(&draft).expect("made");
        let key = data.task(task).expect("made").key.clone();
        assert!(data.note_task_in_doc(id, 1, task));
        assert!(data.forget_task_in_doc(id, task));
        assert_eq!(&**doc(&data, id).body(), "Awal\n- [ ] Beli *rak*\nAkhir");
        assert!(!data.forget_task_in_doc(id, task));
        assert!(data.note_task_in_doc(id, 1, task));
        let body = doc(&data, id).body().clone();
        assert_eq!(
            &*body,
            format!("Awal\n- [ ] Beli *rak* ({key})\nAkhir").as_str()
        );
        let keys = data.task_keys(&body);
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].1, task);
        assert_eq!(&body[keys[0].0.clone()], &*key);
        assert_eq!(data.task_keys("covid-19 dan B-14, PG-, -3"), []);
    }

    #[test]
    fn documents_are_found_by_title_before_text() {
        let (mut data, id) = with_doc("Berisi zirkonium");
        let titled = data.create_doc(ELSEWHERE, "Zirkonium", "").expect("made");
        let found = data.find_docs(None, &Query::new("zirkonium"));
        let ids: Vec<_> = found.iter().map(|doc| doc.id).collect();
        assert_eq!(ids, [titled, id]);
        assert_eq!(
            data.find_docs(Some(ELSEWHERE), &Query::default()).len(),
            data.docs_in(ELSEWHERE).len()
        );
    }
}
