//! Parts of a history that a reader asks for over the open connection.

use std::collections::BTreeSet;

use inupm_protocol::{
    InboxStretch, Lane, Load, MemberId, MessageId, Page, Position, Record, Scope, Seq, TaskId,
    ThreadPlace, WorkspaceId, limits,
};
use sqlx::PgConnection;

use super::news::{for_reader, named_in};
use crate::{
    Result,
    chat::{self, Rows, Threads},
    docs, inbox, rules, tasks,
    workspaces::{Visible, visible},
};

/// What was found for a load: stretches, whatever is in them, and where the
/// next page begins.
#[derive(Default)]
struct Found {
    parts: Vec<Rows>,
    pieces: Vec<i64>,
    /// Threads of which the reader hears what they have to do with them.
    threads: Vec<i64>,
    next: Option<ThreadPlace>,
    /// The messages about a task, in their order, and for the first page how
    /// many there are.
    talk: Vec<MessageId>,
    count: Option<u32>,
    /// Items with the comments that stand for them, and where their list ends.
    items: Vec<Record>,
    inbox: Option<InboxStretch>,
}

/// `conn` must show the workspace as it was at `at`, up to where the reader has
/// everything. Whatever is out of sight or not there is an empty page.
pub async fn answer(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    at: Seq,
    request: u32,
    load: &Load,
) -> Result<Page> {
    if let Some(page) = tasks_page(conn, workspace, reader, load).await? {
        return Ok(Page {
            request,
            at,
            ..page
        });
    }
    let found = find(conn, workspace, reader, load).await?;
    let mut ids: Vec<_> = found.parts.iter().flat_map(|it| &it.ids).copied().collect();
    ids.extend(&found.pieces);
    ids.sort_unstable();
    ids.dedup();
    let mut messages = chat::load_messages(conn, workspace, &ids).await?;
    // The stretches name them already, the pieces do not.
    let above = messages.iter().filter_map(|it| it.reply);
    let above: BTreeSet<_> = above.map(|it| i64::from(it.thread)).collect();
    let above: Vec<_> = above.into_iter().filter(|it| !ids.contains(it)).collect();
    messages.extend(chat::load_messages(conn, workspace, &above).await?);
    let messages: Vec<_> = messages.into_iter().map(Record::Message).collect();
    let mut scopes: BTreeSet<_> = messages.iter().flat_map(named_in).collect();
    // The pieces can be from anywhere.
    scopes.extend(messages.iter().map(Record::scope));
    let visible = visible(conn, workspace, &[reader], Some(&scopes)).await?;
    let messages = messages
        .iter()
        .filter(|it| visible.sees(reader, it.scope()));
    let mut records: Vec<_> = messages
        .map(|it| for_reader(it, reader, &visible))
        .collect();
    let threads = Threads::Under(&found.threads);
    let marks = chat::load_thread_marks(conn, workspace, &[reader], threads).await?;
    let marks = marks.into_iter().filter_map(|(_, _, it)| it);
    records.extend(marks.map(Record::ThreadMark));
    records.extend(found.items);
    Ok(Page {
        request,
        at,
        stretches: found.parts.iter().map(|it| it.stretch).collect(),
        records,
        next: found.next,
        messages: found.talk,
        count: found.count,
        inbox: found.inbox,
        ..Page::default()
    })
}

/// The loads about tasks and documents, whose answers are no messages.
async fn tasks_page(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    load: &Load,
) -> Result<Option<Page>> {
    let mut page = Page::default();
    match load {
        Load::Comments { task, before } => {
            if is_seen(conn, workspace, reader, *task).await? {
                let (ids, stretch) = tasks::comment_page(conn, workspace, *task, *before).await?;
                let comments = tasks::load_comments(conn, workspace, &ids).await?;
                page.records = comments.into_iter().map(Record::Comment).collect();
                page.comments = Some(stretch);
            }
        }
        Load::CommentPieces { comments } => {
            if comments.len() <= limits::PIECES {
                let ids: Vec<_> = comments.iter().map(|it| i64::from(*it)).collect();
                let comments = tasks::load_comments(conn, workspace, &ids).await?;
                let comments: Vec<_> = comments.into_iter().map(Record::Comment).collect();
                let scopes = comments.iter().map(Record::scope).collect();
                let visible = visible(conn, workspace, &[reader], Some(&scopes)).await?;
                let seen = comments.into_iter();
                let seen = seen.filter(|it| visible.sees(reader, it.scope()));
                page.records = seen.collect();
            }
        }
        Load::History { task, before } => {
            if is_seen(conn, workspace, reader, *task).await? {
                let visible = visible(conn, workspace, &[reader], None).await?;
                let projects = projects_in(&visible);
                let history =
                    tasks::history_page(conn, workspace, reader, &projects, *task, *before);
                (page.changes, page.count) = history.await?;
            }
        }
        Load::LatestChanges { project } => {
            let visible = visible(conn, workspace, &[reader], None).await?;
            if visible.sees(reader, Scope::Project { id: *project }) {
                let projects = projects_in(&visible);
                let latest = tasks::latest(conn, workspace, reader, &projects, *project);
                page.changes = latest.await?;
            }
        }
        Load::TasksIn { conversation } => {
            let place = Scope::Conversation { id: *conversation };
            let visible = visible(conn, workspace, &[reader], None).await?;
            if visible.sees(reader, place) {
                let projects = projects_in(&visible);
                page.tasks = chat::tasks_in(conn, workspace, *conversation, &projects).await?;
            }
        }
        Load::DocVersions { doc, before } => {
            if let Some(scope) = docs::scope_of(conn, workspace, *doc).await? {
                let scopes = [scope].into();
                let visible = visible(conn, workspace, &[reader], Some(&scopes)).await?;
                if visible.sees(reader, scope) {
                    let versions = docs::page(conn, workspace, *doc, *before);
                    (page.versions, page.has_older) = versions.await?;
                }
            }
        }
        Load::RuleRuns { rule } => {
            if let Some(scope) = rules::scope_of(conn, workspace, *rule).await? {
                let scopes = [scope].into();
                let visible = visible(conn, workspace, &[reader], Some(&scopes)).await?;
                if visible.sees(reader, scope) {
                    page.runs = rules::runs(conn, workspace, *rule).await?;
                }
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(page))
}

/// Whether a task is there and in sight.
async fn is_seen(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    task: TaskId,
) -> Result<bool> {
    let living = tasks::living_projects(conn, workspace, &[task]).await?;
    let Some((_, id)) = living.first() else {
        return Ok(false);
    };
    let scope = Scope::Project { id: *id };
    let visible = visible(conn, workspace, &[reader], Some(&[scope].into())).await?;
    Ok(visible.sees(reader, scope))
}

fn projects_in(visible: &Visible) -> Vec<i64> {
    let projects = visible.all().into_iter().filter_map(|scope| match scope {
        Scope::Project { id } => Some(id.into()),
        _ => None,
    });
    projects.collect()
}

fn conversations_in(visible: &Visible) -> Vec<i64> {
    let places = visible.all().into_iter().filter_map(|scope| match scope {
        Scope::Conversation { id } => Some(id.into()),
        _ => None,
    });
    places.collect()
}

async fn find(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    load: &Load,
) -> Result<Found> {
    let mut found = Found::default();
    let lane = match load {
        Load::Latest { lane }
        | Load::Earlier { lane, .. }
        | Load::Later { lane, .. }
        | Load::Around { lane, .. } => *lane,
        Load::Messages { messages } => {
            if messages.len() <= limits::PIECES {
                found.pieces = messages.iter().map(|it| i64::from(*it)).collect();
            }
            return Ok(found);
        }
        Load::Threads { before } => {
            let (lanes, next) = chat::followed(conn, workspace, reader, *before).await?;
            for lane in lanes {
                let part = chat::end_of(conn, workspace, lane, limits::THREAD_REPLIES).await?;
                found.parts.push(part);
                found.threads.extend(lane.thread.map(i64::from));
            }
            found.next = next;
            return Ok(found);
        }
        Load::Talk { task, before } => {
            if is_seen(conn, workspace, reader, *task).await? {
                let visible = visible(conn, workspace, &[reader], None).await?;
                let places = conversations_in(&visible);
                let talk = chat::about(conn, workspace, *task, &places, *before);
                (found.talk, found.count) = talk.await?;
                found.pieces = found.talk.iter().map(|it| i64::from(*it)).collect();
            }
            return Ok(found);
        }
        Load::Inbox { filter, before } => {
            let page = inbox::page(conn, workspace, reader, *filter, *before).await?;
            if let Some(page) = page {
                found.items = page.records().collect();
                let comments = tasks::load_comments(conn, workspace, &page.comments).await?;
                found
                    .items
                    .extend(comments.into_iter().map(Record::Comment));
                found.pieces = page.messages;
                found.inbox = Some(page.stretch);
            }
            return Ok(found);
        }
        Load::Comments { .. }
        | Load::CommentPieces { .. }
        | Load::History { .. }
        | Load::LatestChanges { .. }
        | Load::TasksIn { .. }
        | Load::DocVersions { .. }
        | Load::RuleRuns { .. }
        | Load::Unknown => return Ok(found),
    };
    let Some(last) = last_in(conn, workspace, reader, lane).await? else {
        return Ok(found);
    };
    let part = match *load {
        Load::Earlier { before, .. } if before.0 > 0 => {
            Some(chat::earlier(conn, workspace, lane, before).await?)
        }
        Load::Later { after, .. } if after <= last => {
            Some(chat::later(conn, workspace, lane, after).await?)
        }
        Load::Around { message, .. } => chat::around(conn, workspace, lane, message).await?,
        Load::Latest { .. } => Some(chat::end_of(conn, workspace, lane, limits::PAGE).await?),
        _ => None,
    };
    if part.is_some() {
        found.threads.extend(lane.thread.map(i64::from));
    }
    found.parts.extend(part);
    Ok(found)
}

/// The last position in the conversation of a lane that the reader sees.
async fn last_in(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    lane: Lane,
) -> Result<Option<Position>> {
    let scope = Scope::Conversation {
        id: lane.conversation,
    };
    let visible = visible(conn, workspace, &[reader], Some(&[scope].into())).await?;
    if !visible.sees(reader, scope) {
        return Ok(None);
    }
    chat::find_lane(conn, workspace, lane).await
}
