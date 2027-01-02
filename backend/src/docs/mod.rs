//! Documents of channels and projects. The only place that writes them.
//! Sections 89 to 93 of `docs/ARCHITECTURE.md`.

mod comments;
mod forget;
mod places;
mod records;
mod versions;
mod writing;

use inupm_protocol::{Command, DocHome, DocId, RecordKey, Scope};
use sqlx::FromRow;
use time::OffsetDateTime;

use crate::{
    Result,
    chat::Room,
    own,
    tasks::Workplace,
    workspaces::{Change, Step, Stop},
};

pub use forget::forget;
pub use records::{home, load};
pub use versions::{page, scope_of};

/// Every command about a document. The others go on to what belongs to one
/// person.
pub async fn run(change: &mut Change<'_>, command: &Command) -> Step {
    match command {
        Command::CreateDoc { id, home, text } => writing::create(change, *id, *home, text).await,
        Command::WriteDoc {
            doc,
            from,
            to,
            guessed,
            restores,
        } => writing::write(change, *doc, [from, to], guessed, *restores).await,
        Command::DeleteDoc { doc, only_if_blank } => {
            writing::delete(change, *doc, *only_if_blank).await
        }
        Command::RestoreDoc { doc } => writing::restore(change, *doc).await,
        Command::CommentDoc {
            id,
            doc,
            passage,
            body,
        } => comments::add(change, *id, *doc, passage.as_ref(), body).await,
        Command::AnswerDocComment { comment, body } => {
            comments::answer(change, *comment, body).await
        }
        Command::ResolveDocComment {
            comment,
            is_resolved,
        } => comments::resolve(change, *comment, *is_resolved).await,
        Command::DeleteDocComment { comment } => comments::delete(change, *comment).await,
        Command::RestoreDocComment { comment } => comments::restore(change, *comment).await,
        other => own::run(change, other).await,
    }
}

/// The two columns of a home.
fn columns(home: DocHome) -> (Option<i64>, Option<i64>) {
    match home {
        DocHome::Channel { conversation } => (Some(conversation.into()), None),
        DocHome::Project { project } => (None, Some(project.into())),
        DocHome::Unknown => (None, None),
    }
}

/// Whether whoever changes something may write documents there. Guests may say
/// something about those of a project, and no more.
async fn may_write(change: &mut Change<'_>, home: DocHome) -> Step {
    may_say(change, home).await?;
    if let DocHome::Project { project } = home {
        Workplace::find(change, project).await?;
    }
    Ok(())
}

async fn may_say(change: &mut Change<'_>, home: DocHome) -> Step {
    match home {
        DocHome::Channel { conversation } => {
            let room = Room::find(change, conversation).await?;
            let is_open = room.is_channel() && room.may_write();
            is_open.then_some(()).ok_or(Stop::UNAVAILABLE)
        }
        DocHome::Project { project } => Workplace::seen(change, project).await.map(|_| ()),
        DocHome::Unknown => Err(Stop::INVALID),
    }
}

/// A document as commands look at it, without its text.
#[derive(FromRow)]
struct Head {
    id: i64,
    conversation_id: Option<i64>,
    project_id: Option<i64>,
    deleted_at: Option<OffsetDateTime>,
}

impl Head {
    /// Also a deleted one, where whoever changes something may write.
    async fn find(change: &mut Change<'_>, id: DocId) -> Step<Self> {
        let doc = Self::read(change, id).await?;
        may_write(change, doc.home()?).await?;
        Ok(doc)
    }

    /// One that they may say something about.
    async fn seen(change: &mut Change<'_>, id: DocId) -> Step<Self> {
        let doc = Self::read(change, id).await?;
        may_say(change, doc.home()?).await?;
        let is_there = doc.deleted_at.is_none();
        is_there.then_some(doc).ok_or(Stop::UNAVAILABLE)
    }

    async fn read(change: &mut Change<'_>, id: DocId) -> Step<Self> {
        let find = "
            SELECT id, conversation_id, project_id, deleted_at FROM docs
            WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as::<_, Self>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        found.ok_or(Stop::UNAVAILABLE)
    }

    async fn living(change: &mut Change<'_>, id: DocId) -> Step<Self> {
        let doc = Self::find(change, id).await?;
        let is_there = doc.deleted_at.is_none();
        is_there.then_some(doc).ok_or(Stop::UNAVAILABLE)
    }

    fn home(&self) -> Result<DocHome> {
        home(self.conversation_id, self.project_id)
    }

    fn scope(&self) -> Result<Scope> {
        Ok(self.home()?.scope())
    }

    fn key(&self) -> Result<RecordKey> {
        Ok(RecordKey::Doc {
            id: self.id.try_into()?,
        })
    }

    fn note(&self, change: &mut Change<'_>) -> Result<()> {
        change.changed(self.key()?, self.scope()?);
        Ok(())
    }
}

/// A document as a message names it.
pub struct Named {
    pub id: i64,
    pub title: String,
}

/// What to call a document in a message that shows it. `None` if it is not
/// there, private, or out of sight of whoever sends the message.
pub async fn name_to_share(change: &mut Change<'_>, id: DocId) -> Result<Option<Named>> {
    let find = "
        SELECT d.conversation_id, d.project_id, d.title FROM docs d
            LEFT JOIN projects p ON p.workspace_id = d.workspace_id AND p.id = d.project_id
        WHERE d.workspace_id = $1 AND d.id = $2 AND d.deleted_at IS NULL AND p.keeper_id IS NULL
    ";
    let query = sqlx::query_as::<_, (Option<i64>, Option<i64>, String)>(find);
    let query = query.bind(change.workspace_id()).bind(i64::from(id));
    let found = query.fetch_optional(&mut *change.conn).await?;
    let Some((conversation, project, title)) = found else {
        return Ok(None);
    };
    let is_seen = change.sees(home(conversation, project)?.scope()).await?;
    let id = id.into();
    Ok(is_seen.then_some(Named { id, title }))
}
