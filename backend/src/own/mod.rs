//! What a member sets up for themselves, the same on all of their devices.
//! Nobody else ever hears of any of it. Loading also has the requests for
//! approval, which several people have.

mod cleaning;
mod drafts;
mod settings;
mod sidebar;
mod taking;
mod views;

use std::collections::BTreeSet;

use inupm_protocol::{Command, DraftPlace, MemberId, Record, RecordKey, WorkspaceId, limits};
use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};

use crate::{
    Result, approvals, chat, inbox, meetings, tasks, teams,
    workspaces::{Change, Step, Stop},
};

pub use cleaning::forget;
pub use drafts::{forget_of_tasks, forget_of_threads};
pub use settings::end_quiet;

/// Commands about messages that wait, teams, rooms, and what belongs to one member.
/// The others go on to the tasks.
pub async fn run(change: &mut Change<'_>, command: &Command) -> Step {
    match command {
        Command::Schedule(new) => chat::schedule(change, new).await,
        Command::EditScheduled { message, body } => {
            chat::edit_scheduled(change, *message, body).await
        }
        Command::MoveScheduled { message, at } => chat::move_scheduled(change, *message, *at).await,
        Command::SendScheduled { message } => chat::send_now(change, *message).await,
        Command::DeleteScheduled { message } => chat::delete_scheduled(change, *message).await,
        Command::RestoreScheduled { message } => chat::restore_scheduled(change, *message).await,
        Command::CreateTeam(new) => teams::create(change, new).await,
        Command::RenameTeam {
            team,
            name,
            only_if,
        } => teams::rename(change, *team, name, only_if.as_deref()).await,
        Command::SetTeamMember {
            team,
            member,
            is_in,
        } => teams::set_member(change, *team, *member, *is_in).await,
        Command::DeleteTeam { team } => teams::delete(change, *team).await,
        Command::RestoreTeam { team } => teams::restore(change, *team).await,
        Command::CreateRoom { id, name } => meetings::create_room(change, *id, name).await,
        Command::RenameRoom { room, name } => meetings::rename_room(change, *room, name).await,
        Command::DeleteRoom { room } => meetings::delete_room(change, *room).await,
        Command::RestoreRoom { room } => meetings::restore_room(change, *room).await,
        Command::SetStar {
            conversation,
            is_starred,
        } => sidebar::star(change, *conversation, *is_starred).await,
        Command::PutInSection {
            conversation,
            section,
        } => sidebar::put(change, *conversation, *section).await,
        Command::SetAttention {
            conversation,
            to,
            muted_until,
        } => sidebar::attend(change, *conversation, *to, *muted_until).await,
        Command::CreateSection { id, name } => sidebar::create(change, *id, name).await,
        Command::RenameSection { section, name } => sidebar::rename(change, *section, name).await,
        Command::PlaceSection { section, after } => sidebar::place(change, *section, *after).await,
        Command::DeleteSection { section } => sidebar::delete(change, *section).await,
        Command::RestoreSection { section } => sidebar::restore(change, *section).await,
        Command::OrderRows { rows } => settings::order_rows(change, rows).await,
        Command::SortShelf { shelf, order } => settings::sort(change, *shelf, *order).await,
        Command::SaveView(view) => views::save(change, view).await,
        Command::RenameView { view, name } => views::rename(change, *view, name).await,
        Command::ChangeView { view, setup } => views::set_up(change, *view, setup).await,
        Command::DeleteView { view } => views::delete(change, *view).await,
        Command::RestoreView { view } => views::restore(change, *view).await,
        Command::SetDraft {
            place,
            text,
            written_at,
            over,
        } => drafts::set(change, *place, text, *written_at, *over).await,
        Command::DropWords { place, version } => drafts::drop_words(change, *place, *version).await,
        Command::AddKeyword { word, place } => settings::add(change, word, *place).await,
        Command::RemoveKeyword { word } => settings::remove(change, word).await,
        Command::SetQuiet {
            until,
            skipped_until,
        } => settings::set_quiet(change, *until, *skipped_until).await,
        Command::SetQuietHours { hours } => settings::set_hours(change, *hours).await,
        Command::ReadInbox { .. }
        | Command::MarkInbox { .. }
        | Command::ClearInbox { .. }
        | Command::PutOff { .. } => inbox::run(change, command).await,
        Command::TakeOver(kept) => taking::take_over(change, kept).await,
        other => tasks::run(change, other).await,
    }
}

/// The latest time that anything can wait for.
pub fn latest(change: &Change<'_>) -> OffsetDateTime {
    change.now + Duration::days(limits::LATER_DAYS)
}

/// Which records to read.
#[derive(Default)]
pub struct Asked {
    /// Those with these keys, of every reader who has one.
    pub keys: BTreeSet<RecordKey>,
    /// What each reader chose for these.
    pub conversations: Vec<i64>,
    /// Everything of these readers but what is in a conversation.
    pub whole: Vec<i64>,
}

/// Some of the rows of one table.
#[derive(Clone, Copy)]
pub struct Which<'a> {
    pub readers: &'a [i64],
    pub ids: &'a [i64],
    /// Of these readers all.
    pub whole: &'a [i64],
}

impl Which<'_> {
    pub fn is_none(&self) -> bool {
        self.ids.is_empty() && self.whole.is_empty()
    }
}

/// The records that belong to one person each, with that person.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    readers: &[MemberId],
    asked: &Asked,
) -> Result<Vec<(MemberId, Record)>> {
    let workspace = i64::from(workspace);
    let readers: Vec<_> = readers.iter().copied().map(i64::from).collect();
    let mut choices = asked.conversations.clone();
    let [mut sections, mut views, mut waiting, mut requests] = [const { Vec::new() }; 4];
    let mut places = drafts::Places::default();
    let mut with_settings = false;
    for key in &asked.keys {
        match *key {
            RecordKey::ChatChoice { conversation } => choices.push(conversation.into()),
            RecordKey::Section { id } => sections.push(id.into()),
            RecordKey::SavedView { id } => views.push(id.into()),
            RecordKey::Scheduled { message } => waiting.push(message.into()),
            RecordKey::Approval { id } => requests.push(id.into()),
            RecordKey::Settings => with_settings = true,
            RecordKey::Draft { place } => match place {
                DraftPlace::Conversation { id } => places.conversations.push(id.into()),
                DraftPlace::Thread { id } => places.threads.push(id.into()),
                DraftPlace::Task { id } => places.tasks.push(id.into()),
                DraftPlace::Unknown => {}
            },
            // Everything else is not of this kind.
            _ => {}
        }
    }
    let which = |ids| Which {
        readers: &readers,
        ids,
        whole: &asked.whole,
    };
    let mut found = sidebar::load_choices(conn, workspace, &readers, &choices).await?;
    found.extend(sidebar::load_sections(conn, workspace, which(&sections)).await?);
    found.extend(views::load(conn, workspace, which(&views)).await?);
    found.extend(chat::load_scheduled(conn, workspace, which(&waiting)).await?);
    found.extend(approvals::load(conn, workspace, which(&requests)).await?);
    found.extend(drafts::load(conn, workspace, &readers, &places, &asked.whole).await?);
    let of = if with_settings {
        &readers
    } else {
        &asked.whole
    };
    found.extend(settings::load(conn, workspace, of).await?);
    Ok(found)
}

/// A time that is not too far ahead.
pub fn time_ahead(change: &Change<'_>, at: inupm_protocol::Timestamp) -> Step<OffsetDateTime> {
    let at = crate::workspaces::time_of(at)?;
    (at <= latest(change)).then_some(at).ok_or(Stop::INVALID)
}
