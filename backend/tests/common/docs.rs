//! What people do with documents. Written from sections 89 to 92 of
//! `docs/ARCHITECTURE.md` alone.

use inupm_protocol::{
    Command, ConversationId, Doc, DocComment, DocCommentId, DocHome, DocId, DocText, DocVersion,
    InboxItem, InboxSubject, Load, NewMessage, Passage, ProjectId, Record, RecordKey,
};

use super::{Copy, Person, content, inbox::subject, message_id};

/// Everything that is written in documents, so that nothing is left behind by
/// what was refused.
pub const DOC_ROWS: &str = "SELECT (SELECT count(*) FROM docs)
    + (SELECT count(*) FROM doc_versions) + (SELECT count(*) FROM doc_comments)
    + (SELECT count(*) FROM doc_answers) + (SELECT count(*) FROM messages)
    + (SELECT count(*) FROM inbox_items)";

pub fn doc_id() -> DocId {
    content().into()
}

pub fn doc_comment_id() -> DocCommentId {
    content().into()
}

pub fn in_channel(conversation: ConversationId) -> DocHome {
    DocHome::Channel { conversation }
}

pub fn in_project(project: ProjectId) -> DocHome {
    DocHome::Project { project }
}

pub fn text(title: &str, body: &str) -> DocText {
    DocText {
        title: title.to_owned(),
        body: body.to_owned(),
    }
}

pub fn text_of(version: &DocVersion) -> DocText {
    text(&version.title, &version.body)
}

pub fn creates_doc(id: DocId, home: DocHome, title: &str, body: &str) -> Command {
    Command::CreateDoc {
        id,
        home,
        text: text(title, body),
    }
}

pub fn writes(doc: DocId, from: &DocText, to: &DocText) -> Command {
    Command::WriteDoc {
        doc,
        from: from.clone(),
        to: to.clone(),
        guessed: Vec::new(),
        restores: None,
    }
}

pub fn brings_back(doc: DocId, from: &DocText, to: &DocText, number: u32) -> Command {
    Command::WriteDoc {
        doc,
        from: from.clone(),
        to: to.clone(),
        guessed: Vec::new(),
        restores: Some(number),
    }
}

pub fn deletes_doc(doc: DocId) -> Command {
    Command::DeleteDoc {
        doc,
        only_if_blank: false,
    }
}

pub fn drops_if_blank(doc: DocId) -> Command {
    Command::DeleteDoc {
        doc,
        only_if_blank: true,
    }
}

pub fn passage(part: u32, text: &str) -> Passage {
    Passage {
        text: text.to_owned(),
        part,
    }
}

pub fn remarks(id: DocCommentId, doc: DocId, line: Option<Passage>, body: &str) -> Command {
    Command::CommentDoc {
        id,
        doc,
        passage: line,
        body: body.to_owned(),
    }
}

pub fn responds(comment: DocCommentId, body: &str) -> Command {
    Command::AnswerDocComment {
        comment,
        body: body.to_owned(),
    }
}

pub fn resolves(comment: DocCommentId, is_resolved: bool) -> Command {
    Command::ResolveDocComment {
        comment,
        is_resolved,
    }
}

pub fn shows(conversation: ConversationId, doc: DocId) -> NewMessage {
    NewMessage {
        shares_doc: Some(doc),
        ..NewMessage::text(message_id(), conversation, "")
    }
}

pub fn about_doc(doc: DocId) -> InboxSubject {
    InboxSubject::Doc { doc }
}

/// Every command about a document and a comment on it.
pub fn every_command(doc: DocId, comment: DocCommentId) -> Vec<Command> {
    vec![
        writes(doc, &text("", ""), &text("Baru", "Baru")),
        deletes_doc(doc),
        drops_if_blank(doc),
        Command::RestoreDoc { doc },
        remarks(doc_comment_id(), doc, None, "Hai"),
        remarks(doc_comment_id(), doc, Some(passage(0, "satu")), "Hai"),
        responds(comment, "Hai"),
        resolves(comment, true),
        resolves(comment, false),
        Command::DeleteDocComment { comment },
        Command::RestoreDocComment { comment },
    ]
}

impl Person {
    pub async fn begin_doc(&self, home: DocHome, title: &str, body: &str) -> DocId {
        let id = doc_id();
        self.act(creates_doc(id, home, title, body)).await;
        id
    }

    pub async fn reads_doc(&self, id: DocId) -> Doc {
        let copy = self.copy().await;
        copy.doc(id).expect("they see it").clone()
    }

    /// Goes on from what it says now.
    pub async fn rewrites(&self, doc: DocId, body: &str) {
        let now = text_of(&self.reads_doc(doc).await.now);
        self.act(writes(doc, &now, &text(&now.title, body))).await;
    }

    pub async fn remark(&self, doc: DocId, line: Option<Passage>, body: &str) -> DocCommentId {
        let id = doc_comment_id();
        self.act(remarks(id, doc, line, body)).await;
        id
    }

    pub async fn reads_remark(&self, id: DocCommentId) -> DocComment {
        let copy = self.copy().await;
        copy.remark(id).expect("they see it").clone()
    }

    /// One page of versions, and whether there are older ones.
    pub async fn versions(&self, doc: DocId, before: Option<u32>) -> (Vec<DocVersion>, bool) {
        let page = self.look_up(Load::DocVersions { doc, before }).await;
        assert_eq!(page.records, []);
        (page.versions, page.has_older)
    }
}

impl Copy {
    pub fn doc(&self, id: DocId) -> Option<&Doc> {
        match self.records.get(&RecordKey::Doc { id })? {
            Record::Doc(it) => Some(it),
            _ => None,
        }
    }

    pub fn docs(&self) -> impl Iterator<Item = &Doc> {
        self.records.values().filter_map(|it| match it {
            Record::Doc(it) => Some(it),
            _ => None,
        })
    }

    pub fn remark(&self, id: DocCommentId) -> Option<&DocComment> {
        match self.records.get(&RecordKey::DocComment { id })? {
            Record::DocComment(it) => Some(it),
            _ => None,
        }
    }

    pub fn remarks(&self) -> impl Iterator<Item = &DocComment> {
        self.records.values().filter_map(|it| match it {
            Record::DocComment(it) => Some(it),
            _ => None,
        })
    }

    pub fn items_on(&self, doc: DocId) -> Vec<&InboxItem> {
        let items = self.items();
        items
            .filter(|it| subject(it.source) == about_doc(doc))
            .collect()
    }

    /// Which line a comment is about.
    pub fn place(&self, id: DocCommentId) -> Option<u32> {
        let doc = self.doc(self.remark(id)?.doc)?;
        doc.places
            .iter()
            .find(|it| it.comment == id)
            .map(|it| it.part)
    }
}
