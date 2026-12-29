use std::collections::HashMap;

use inupm_protocol::{
    Doc, DocAnswer, DocComment, DocHome, DocPlace, DocVersion, MemberId, Record, WorkspaceId,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use crate::{Error, Result, workspaces::timestamp};

/// From the two columns, of which one is always there.
pub fn home(conversation: Option<i64>, project: Option<i64>) -> Result<DocHome> {
    match (conversation, project) {
        (Some(id), None) => Ok(DocHome::Channel {
            conversation: id.try_into()?,
        }),
        (None, Some(id)) => Ok(DocHome::Project {
            project: id.try_into()?,
        }),
        _ => Err(Error::Bug("a document without one home")),
    }
}

/// A version as both tables have it.
#[derive(FromRow)]
pub(super) struct VersionRow {
    number: i32,
    title: String,
    body: String,
    written_by: i64,
    from_at: OffsetDateTime,
    written_at: OffsetDateTime,
    restored_at: Option<OffsetDateTime>,
}

impl VersionRow {
    pub(super) fn version(self) -> Result<DocVersion> {
        Ok(DocVersion {
            number: self.number.try_into()?,
            title: self.title,
            body: self.body,
            by: self.written_by.try_into()?,
            from: timestamp(self.from_at),
            at: timestamp(self.written_at),
            restored: self.restored_at.map(timestamp),
        })
    }
}

#[derive(FromRow)]
struct DocRow {
    id: i64,
    conversation_id: Option<i64>,
    project_id: Option<i64>,
    author_id: i64,
    #[sqlx(flatten)]
    now: VersionRow,
}

#[derive(FromRow)]
struct CommentRow {
    id: i64,
    doc_id: i64,
    conversation_id: Option<i64>,
    project_id: Option<i64>,
    author_id: i64,
    said_at: OffsetDateTime,
    body: String,
    passage: Option<String>,
    resolved_by: Option<i64>,
}

/// These documents and comments, and all of these conversations and projects.
/// Only what is there.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    [docs, comments]: [&[i64]; 2],
    [conversations, projects]: [&[i64]; 2],
) -> Result<Vec<Record>> {
    let wanted = [docs, comments, conversations, projects];
    if wanted.iter().all(|it| it.is_empty()) {
        return Ok(Vec::new());
    }
    let mut records = load_docs(conn, workspace, docs, [conversations, projects]).await?;
    records.extend(load_comments(conn, workspace, comments, [conversations, projects]).await?);
    Ok(records)
}

async fn load_docs(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: &[i64],
    [conversations, projects]: [&[i64]; 2],
) -> Result<Vec<Record>> {
    let find = "
        SELECT id, conversation_id, project_id, author_id, number, title, body, written_by,
            from_at, written_at, restored_at
        FROM docs
        WHERE workspace_id = $1 AND deleted_at IS NULL
            AND (id = ANY($2) OR conversation_id = ANY($3) OR project_id = ANY($4))
    ";
    let query = sqlx::query_as::<_, DocRow>(find).bind(i64::from(workspace));
    let query = query.bind(ids).bind(conversations).bind(projects);
    let rows = query.fetch_all(&mut *conn).await?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let places = "
        SELECT doc_id, id, part FROM doc_comments
        WHERE workspace_id = $1 AND doc_id = ANY($2) AND deleted_at IS NULL AND part IS NOT NULL
        ORDER BY id
    ";
    let ids: Vec<_> = rows.iter().map(|it| it.id).collect();
    let query = sqlx::query_as::<_, (i64, i64, i32)>(places).bind(i64::from(workspace));
    let mut places = HashMap::<_, Vec<_>>::new();
    for (doc, comment, part) in query.bind(ids).fetch_all(conn).await? {
        places.entry(doc).or_default().push(DocPlace {
            comment: comment.try_into()?,
            part: part.try_into()?,
        });
    }
    let docs = rows.into_iter().map(|row| {
        Ok(Record::Doc(Doc {
            id: row.id.try_into()?,
            home: home(row.conversation_id, row.project_id)?,
            author: row.author_id.try_into()?,
            now: row.now.version()?,
            places: places.remove(&row.id).unwrap_or_default(),
        }))
    });
    docs.collect()
}

async fn load_comments(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: &[i64],
    [conversations, projects]: [&[i64]; 2],
) -> Result<Vec<Record>> {
    let find = "
        SELECT c.id, c.doc_id, d.conversation_id, d.project_id, c.author_id, c.said_at, c.body,
            c.passage, c.resolved_by
        FROM doc_comments c JOIN docs d ON d.workspace_id = c.workspace_id AND d.id = c.doc_id
        WHERE c.workspace_id = $1 AND c.deleted_at IS NULL AND d.deleted_at IS NULL
            AND (c.id = ANY($2) OR d.conversation_id = ANY($3) OR d.project_id = ANY($4))
    ";
    let query = sqlx::query_as::<_, CommentRow>(find).bind(i64::from(workspace));
    let query = query.bind(ids).bind(conversations).bind(projects);
    let rows = query.fetch_all(&mut *conn).await?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let answers = "
        SELECT comment_id, author_id, said_at, body FROM doc_answers
        WHERE workspace_id = $1 AND comment_id = ANY($2) ORDER BY comment_id, place
    ";
    let ids: Vec<_> = rows.iter().map(|it| it.id).collect();
    let query = sqlx::query_as::<_, (i64, i64, OffsetDateTime, String)>(answers);
    let query = query.bind(i64::from(workspace)).bind(ids);
    let mut answers = HashMap::<_, Vec<_>>::new();
    for (comment, author, at, body) in query.fetch_all(conn).await? {
        answers.entry(comment).or_default().push(DocAnswer {
            author: author.try_into()?,
            at: timestamp(at),
            body,
        });
    }
    let comments = rows.into_iter().map(|row| {
        Ok(Record::DocComment(DocComment {
            id: row.id.try_into()?,
            doc: row.doc_id.try_into()?,
            home: home(row.conversation_id, row.project_id)?,
            author: row.author_id.try_into()?,
            at: timestamp(row.said_at),
            body: row.body,
            passage: row.passage,
            answers: answers.remove(&row.id).unwrap_or_default(),
            resolved: row.resolved_by.map(MemberId::try_from).transpose()?,
        }))
    });
    comments.collect()
}
