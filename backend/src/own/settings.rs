//! The one row of settings that each member has as soon as they set anything.
//! It is a record exactly as long as the row is there.

use std::collections::{BTreeMap, HashSet};

use inupm_protocol::{
    ConversationId, MemberId, MinuteOfDay, QuietHours, Record, RecordKey, RowOrder, Scope,
    Settings, Shelf, ShelfOrder, Timestamp, arrange_rows, limits,
};
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use super::{sidebar, time_ahead};
use crate::{
    Result,
    projects::is_room,
    workspaces::{Change, Step, Stop, timestamp, visible},
};

/// More than the living sections and the fixed shelves together. The database
/// holds the same.
const ORDERS: usize = 60;

#[derive(Default, FromRow)]
struct Row {
    quiet_until: Option<OffsetDateTime>,
    quiet_days: Option<i16>,
    quiet_from: Option<i16>,
    quiet_to: Option<i16>,
    skipped_until: Option<OffsetDateTime>,
    rows: Vec<i64>,
    orders: Json<Vec<ShelfOrder>>,
}

impl Row {
    async fn find(change: &mut Change<'_>) -> Result<Self> {
        let find = "SELECT * FROM member_settings WHERE workspace_id = $1 AND member_id = $2";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me));
        let row = query.fetch_optional(&mut *change.conn).await?;
        Ok(row.unwrap_or_default())
    }

    fn hours(&self) -> Result<Option<QuietHours>> {
        let (Some(days), Some(from), Some(to)) = (self.quiet_days, self.quiet_from, self.quiet_to)
        else {
            return Ok(None);
        };
        Ok(Some(QuietHours {
            days: days.try_into()?,
            from: MinuteOfDay::try_from(u16::try_from(from)?)?,
            to: MinuteOfDay::try_from(u16::try_from(to)?)?,
        }))
    }

    fn rows(&self) -> Result<Vec<ConversationId>> {
        let rows = self.rows.iter().copied().map(TryInto::try_into);
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// Makes the row if there is none, and notes that something in it changes.
/// Whoever changes keywords must call it as well.
pub async fn touch(change: &mut Change<'_>) -> Result<()> {
    let insert = "
        INSERT INTO member_settings (workspace_id, member_id) VALUES ($1, $2)
        ON CONFLICT DO NOTHING
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let done = query
        .bind(i64::from(change.me))
        .execute(&mut *change.conn)
        .await?;
    change.own(RecordKey::Settings, [done.rows_affected() == 0, true]);
    Ok(())
}

pub async fn order_rows(change: &mut Change<'_>, rows: &[ConversationId]) -> Step {
    let shelf: Vec<_> = rows.iter().map(|it| change.meant(*it)).collect();
    let is_twice = shelf.iter().collect::<HashSet<_>>().len() < shelf.len();
    if shelf.is_empty() || shelf.len() > limits::ROWS || is_twice {
        return Err(Stop::INVALID);
    }
    let shelf = seen(change, shelf).await?;
    let before = Row::find(change).await?.rows()?;
    let mut after = before.clone();
    arrange_rows(&mut after, &shelf);
    after.drain(..after.len().saturating_sub(limits::ROWS));
    if after != before {
        store_rows(change, &after).await?;
    }
    Ok(())
}

/// Those that whoever changes something sees.
async fn seen(
    change: &mut Change<'_>,
    mut rows: Vec<ConversationId>,
) -> Result<Vec<ConversationId>> {
    let scope = |id: &ConversationId| Scope::Conversation { id: *id };
    let scopes = rows.iter().map(scope).collect();
    let visible = visible(change.conn, change.workspace, &[change.me], Some(&scopes)).await?;
    rows.retain(|id| visible.sees(change.me, scope(id)));
    Ok(rows)
}

async fn store_rows(change: &mut Change<'_>, rows: &[ConversationId]) -> Result<()> {
    touch(change).await?;
    let update = "UPDATE member_settings SET rows = $3 WHERE workspace_id = $1 AND member_id = $2";
    let rows: Vec<_> = rows.iter().copied().map(i64::from).collect();
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(rows);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// The shelf that is meant. `None` for a section that is not there.
async fn shelf_meant(change: &mut Change<'_>, shelf: Shelf) -> Step<Option<Shelf>> {
    match shelf {
        Shelf::Section { id } => {
            let id = sidebar::is_living(change, id).await?;
            Ok(id.map(|id| Shelf::Section { id }))
        }
        Shelf::Unknown => Err(Stop::UNSUPPORTED),
        shelf => Ok(Some(shelf)),
    }
}

pub async fn sort(change: &mut Change<'_>, shelf: Shelf, order: RowOrder) -> Step {
    let shelf = shelf_meant(change, shelf).await?;
    let shelf = shelf.ok_or(Stop::UNAVAILABLE)?;
    let before = Row::find(change).await?.orders.0;
    let mut after = before.clone();
    match after.iter_mut().find(|it| it.shelf == shelf) {
        Some(known) => known.order = order,
        None => after.push(ShelfOrder { shelf, order }),
    }
    after.retain(|it| it.order != RowOrder::Manual);
    if after != before {
        store_orders(change, after).await?;
    }
    Ok(())
}

async fn store_orders(change: &mut Change<'_>, mut orders: Vec<ShelfOrder>) -> Step {
    if orders.len() > ORDERS {
        // Those of deleted sections, which only wait in case one comes back.
        let mut living = Vec::with_capacity(orders.len());
        for order in orders {
            if shelf_meant(change, order.shelf).await?.is_some() {
                living.push(order);
            }
        }
        orders = living;
    }
    touch(change).await?;
    let update =
        "UPDATE member_settings SET orders = $3 WHERE workspace_id = $1 AND member_id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(Json(orders));
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// Adds what a device kept where nothing is set yet.
pub async fn take(change: &mut Change<'_>, kept: &Settings) -> Step {
    let known = Row::find(change).await?;
    if known.rows.is_empty() && !kept.rows.is_empty() {
        let mut different = HashSet::new();
        let rows = kept.rows.iter().map(|it| change.meant(*it));
        let rows: Vec<_> = rows.filter(|it| different.insert(*it)).collect();
        let mut rows = seen(change, rows).await?;
        rows.drain(..rows.len().saturating_sub(limits::ROWS));
        if !rows.is_empty() {
            store_rows(change, &rows).await?;
        }
    }
    if known.orders.is_empty() {
        let mut orders = BTreeMap::new();
        let chosen = |it: &&ShelfOrder| it.order != RowOrder::Manual && it.shelf != Shelf::Unknown;
        for it in kept.orders.iter().filter(chosen).take(ORDERS) {
            if let Some(shelf) = shelf_meant(change, it.shelf).await? {
                orders.insert(shelf, it.order);
            }
        }
        if !orders.is_empty() {
            let orders = orders.into_iter();
            let orders = orders.map(|(shelf, order)| ShelfOrder { shelf, order });
            store_orders(change, orders.collect()).await?;
        }
    }
    if known.hours()?.is_none()
        && let Some(hours) = kept.quiet_hours.filter(|it| it.is_possible())
    {
        let skipped = skipped(change, kept.skipped_until)?;
        store_hours(change, Some(hours), skipped).await?;
    }
    // No device has more, and each one is a question under the lock.
    for word in kept.keywords.iter().take(limits::KEYWORDS) {
        add_keyword(change, word).await?;
    }
    Ok(())
}

/// Hours that were ended by hand, which mean something only with those hours.
fn skipped(change: &Change<'_>, until: Option<Timestamp>) -> Result<Option<OffsetDateTime>> {
    match until.map(|it| time_ahead(change, it)).transpose() {
        Ok(at) => Ok(at),
        Err(Stop::Failed(error)) => Err(error),
        Err(_) => Ok(None),
    }
}

/// The word as it is stored, if it is one.
fn keyword(typed: &str) -> Option<String> {
    let word = limits::clean_title(typed);
    let is_word = word.contains(char::is_alphanumeric) && limits::fits(&word, limits::KEYWORD);
    is_word.then_some(word)
}

/// Adds a word of a device behind the others, unless it is there, makes no
/// sense, or is one too many.
async fn add_keyword(change: &mut Change<'_>, typed: &str) -> Step {
    match add(change, typed, None).await {
        Err(Stop::Refused(_)) => Ok(()),
        done => done,
    }
}

pub async fn add(change: &mut Change<'_>, typed: &str, place: Option<u32>) -> Step {
    let word = keyword(typed).ok_or(Stop::INVALID)?;
    let known = "
        SELECT count(*), coalesce(bool_or(folded(word) = folded($3)), false)
        FROM keywords WHERE workspace_id = $1 AND member_id = $2
    ";
    let query = sqlx::query_as::<_, (i64, bool)>(known).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(&word);
    let (count, is_known) = query.fetch_one(&mut *change.conn).await?;
    if is_known {
        return Ok(());
    }
    is_room(count, limits::KEYWORDS)?;
    let insert = "
        INSERT INTO keywords (workspace_id, member_id, word, place)
        SELECT $1, $2, $3, coalesce(max(place) + 1, 0) FROM keywords
        WHERE workspace_id = $1 AND member_id = $2
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(&word);
    query.execute(&mut *change.conn).await?;
    if let Some(place) = place.map(i64::from).filter(|it| *it < count) {
        let arrange = "
            UPDATE keywords k SET place = it.place - 1 FROM (
                SELECT word, row_number() OVER (
                    ORDER BY CASE WHEN word = $3 THEN $4 ELSE nth END, word <> $3
                ) AS place
                FROM (
                    SELECT word, row_number() OVER (ORDER BY place) - 1 AS nth
                    FROM keywords WHERE workspace_id = $1 AND member_id = $2
                ) AS known
            ) AS it
            WHERE k.workspace_id = $1 AND k.member_id = $2 AND k.word = it.word
        ";
        let query = sqlx::query(arrange).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me)).bind(&word).bind(place);
        query.execute(&mut *change.conn).await?;
    }
    Ok(touch(change).await?)
}

pub async fn remove(change: &mut Change<'_>, typed: &str) -> Step {
    // What cannot be stored is not there.
    let Some(word) = keyword(typed) else {
        return Ok(());
    };
    let delete = "
        DELETE FROM keywords
        WHERE workspace_id = $1 AND member_id = $2 AND folded(word) = folded($3)
    ";
    let query = sqlx::query(delete).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(word);
    if query.execute(&mut *change.conn).await?.rows_affected() > 0 {
        touch(change).await?;
    }
    Ok(())
}

/// Pauses everything until then, or ends the pause. `skipped` is the end of the
/// weekly hours that end now as well.
pub async fn set_quiet(
    change: &mut Change<'_>,
    until: Option<Timestamp>,
    skipped: Option<Timestamp>,
) -> Step {
    let until = until.map(|it| time_ahead(change, it)).transpose()?;
    let until = until.filter(|it| *it > change.now);
    let skipped = skipped.map(|it| time_ahead(change, it)).transpose()?;
    let known = Row::find(change).await?;
    let skipped = skipped.or(known.skipped_until);
    if (until, skipped) == (known.quiet_until, known.skipped_until) {
        return Ok(());
    }
    touch(change).await?;
    let update = "
        UPDATE member_settings SET quiet_until = $3, skipped_until = $4
        WHERE workspace_id = $1 AND member_id = $2
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(until).bind(skipped);
    query.execute(&mut *change.conn).await?;
    if until.is_some() {
        change.has_time();
    }
    // The others see that someone is quiet, and never until when.
    if until.is_some() != known.quiet_until.is_some() {
        note_quiet(change);
    }
    Ok(())
}

fn note_quiet(change: &mut Change<'_>) {
    change.changed(RecordKey::Member { id: change.me }, Scope::Workspace);
}

/// The time of a pause is over.
pub async fn end_quiet(change: &mut Change<'_>) -> Step {
    let update = "
        UPDATE member_settings SET quiet_until = NULL
        WHERE workspace_id = $1 AND member_id = $2 AND quiet_until <= $3
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(change.now);
    query.execute(&mut *change.conn).await?;
    change.own(RecordKey::Settings, [true, true]);
    note_quiet(change);
    Ok(())
}

/// Other hours, which nobody has ended by hand yet.
pub async fn set_hours(change: &mut Change<'_>, hours: Option<QuietHours>) -> Step {
    if hours.is_some_and(|it| !it.is_possible()) {
        return Err(Stop::INVALID);
    }
    let known = Row::find(change).await?;
    if known.hours()? != hours || known.skipped_until.is_some() {
        store_hours(change, hours, None).await?;
    }
    Ok(())
}

async fn store_hours(
    change: &mut Change<'_>,
    hours: Option<QuietHours>,
    skipped: Option<OffsetDateTime>,
) -> Result<()> {
    touch(change).await?;
    let update = "
        UPDATE member_settings
        SET quiet_days = $3, quiet_from = $4, quiet_to = $5, skipped_until = $6
        WHERE workspace_id = $1 AND member_id = $2
    ";
    let minute = |at: MinuteOfDay| i16::try_from(at.get());
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me));
    let query = query.bind(hours.map(|it| i16::from(it.days)));
    let query = query.bind(hours.map(|it| minute(it.from)).transpose()?);
    let query = query.bind(hours.map(|it| minute(it.to)).transpose()?);
    query.bind(skipped).execute(&mut *change.conn).await?;
    Ok(())
}

#[derive(FromRow)]
struct Stored {
    member_id: i64,
    keywords: Vec<String>,
    #[sqlx(flatten)]
    row: Row,
}

pub async fn load(
    conn: &mut PgConnection,
    workspace: i64,
    members: &[i64],
) -> Result<Vec<(MemberId, Record)>> {
    if members.is_empty() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT s.*, ARRAY(
            SELECT word FROM keywords k
            WHERE k.workspace_id = s.workspace_id AND k.member_id = s.member_id ORDER BY place
        ) AS keywords
        FROM member_settings s WHERE s.workspace_id = $1 AND s.member_id = ANY($2)
    ";
    let query = sqlx::query_as::<_, Stored>(find).bind(workspace);
    let rows = query.bind(members).fetch_all(conn).await?.into_iter();
    let records = rows.map(|stored| {
        let row = stored.row;
        let record = Settings {
            keywords: stored.keywords,
            quiet_until: row.quiet_until.map(timestamp),
            quiet_hours: row.hours()?,
            skipped_until: row.skipped_until.map(timestamp),
            rows: row.rows()?,
            orders: row.orders.0,
        };
        Ok((stored.member_id.try_into()?, Record::Settings(record)))
    });
    records.collect()
}
