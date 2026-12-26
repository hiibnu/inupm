//! Who follows a thread without having asked for it.

use std::collections::BTreeSet;

use inupm_protocol::{MemberId, MessageId, RecordKey};

use super::Head;
use crate::{Result, workspaces::Change};

/// How many calls are looked at in one text. Each one is compared with every
/// name in the company while everyone else waits for the lock.
const CALLS: usize = 100;

/// Someone replied. `root` is as it was before.
pub async fn note_reply(
    change: &mut Change<'_>,
    thread: MessageId,
    root: &Head,
    position: i64,
    body: &str,
) -> Result<()> {
    let author = change.me;
    involve(change, thread, root, &[author], false, position).await?;
    let saw = "
        UPDATE thread_marks SET seen_position = greatest(seen_position, $4)
        WHERE workspace_id = $1 AND thread_id = $2 AND member_id = $3
    ";
    let query = sqlx::query(saw).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(thread)).bind(i64::from(author));
    query.bind(position).execute(&mut *change.conn).await?;

    // The words of a deleted message call nobody any more.
    let asked = root.body.as_deref().filter(|_| root.deleted_at.is_none());
    let mut called = Called::default();
    for text in [asked, Some(body)].into_iter().flatten() {
        called.read(change, text).await?;
    }
    called.people.insert(root.author_id.try_into()?);
    called.involve(change, thread, root, position - 1).await?;
    Ok(())
}

/// Someone changed the words of a reply, or of a message with replies.
pub async fn note_edit(
    change: &mut Change<'_>,
    id: MessageId,
    head: &Head,
    body: &str,
) -> Result<()> {
    let (thread, position) = match head.thread_id {
        Some(thread) => (thread.try_into()?, head.position),
        None if head.reply_count > 0 => {
            let last =
                "SELECT last_reply_position FROM messages WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query_scalar(last).bind(i64::from(change.workspace));
            let query = query.bind(i64::from(id));
            (id, query.fetch_one(&mut *change.conn).await?)
        }
        None => return Ok(()),
    };
    let mut called = Called::default();
    called.read(change, body).await?;
    if called.involve(change, thread, head, position - 1).await? {
        // Whoever follows it from now on hears so with the counts.
        change.changed(RecordKey::Message { id: thread }, head.scope()?);
    }
    Ok(())
}

/// A text up to where it has too many calls.
fn first_calls(text: &str) -> &str {
    let end = text.match_indices('@').nth(CALLS);
    end.map_or(text, |(at, _)| &text[..at])
}

#[derive(Default)]
struct Called {
    people: BTreeSet<MemberId>,
    is_everyone: bool,
}

impl Called {
    async fn read(&mut self, change: &mut Change<'_>, text: &str) -> Result<()> {
        let text = first_calls(text);
        if !text.contains('@') {
            return Ok(());
        }
        let names =
            "SELECT id, name FROM members WHERE workspace_id = $1 AND is_active ORDER BY id";
        let query = sqlx::query_as::<_, (i64, String)>(names).bind(i64::from(change.workspace));
        let names = query.fetch_all(&mut *change.conn).await?;
        let names: Vec<_> = names
            .iter()
            .map(|(id, name)| (*id, name.as_str()))
            .collect();
        let (called, is_everyone) = inupm_domain::called(text, &names);
        for id in called {
            self.people.insert(id.try_into()?);
        }
        self.is_everyone |= is_everyone;
        Ok(())
    }

    async fn involve(
        self,
        change: &mut Change<'_>,
        thread: MessageId,
        head: &Head,
        seen: i64,
    ) -> Result<bool> {
        let people: Vec<_> = self.people.into_iter().collect();
        involve(change, thread, head, &people, self.is_everyone, seen).await
    }
}

/// Lets these people follow a thread, or everyone in the conversation. Only
/// those in it count. `head` is any message of the thread. Returns whether
/// anything is new.
async fn involve(
    change: &mut Change<'_>,
    thread: MessageId,
    head: &Head,
    people: &[MemberId],
    is_everyone: bool,
    seen: i64,
) -> Result<bool> {
    let insert = "
        INSERT INTO thread_marks AS known
            (workspace_id, member_id, thread_id, conversation_id, is_involved, seen_position)
        SELECT $1, i.member_id, $2, $3, true, $6 FROM conversation_members i
        WHERE i.workspace_id = $1 AND i.conversation_id = $3 AND ($5 OR i.member_id = ANY($4))
        ON CONFLICT (workspace_id, thread_id, member_id) DO UPDATE SET is_involved = true
            WHERE NOT known.is_involved
    ";
    let people: Vec<_> = people.iter().copied().map(i64::from).collect();
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(thread)).bind(head.conversation_id);
    let query = query.bind(people).bind(is_everyone).bind(seen.max(0));
    let done = query.execute(&mut *change.conn).await?;
    Ok(done.rows_affected() > 0)
}
