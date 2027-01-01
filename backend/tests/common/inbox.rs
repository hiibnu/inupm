//! The inbox of a member, as an application holds and shows it. Written from
//! sections 50 to 52 of `docs/ARCHITECTURE.md` alone.

use std::collections::BTreeMap;

use inupm_protocol::{
    Command, InboxCounts, InboxFilter, InboxItem, InboxItemId, InboxPlace, InboxReason,
    InboxSource, InboxStretch, InboxSubject, Load, MessageId, Outcome, Page, Record, RecordKey,
    Seq, TaskId, Timestamp, limits,
};

use super::{Copy, Live, Person, World};

pub const LISTS: [InboxFilter; 4] = [
    InboxFilter::All,
    InboxFilter::Mentions,
    InboxFilter::Tasks,
    InboxFilter::Later,
];

fn nth(filter: InboxFilter) -> usize {
    LISTS.iter().position(|it| *it == filter).unwrap()
}

pub fn is_item(record: &Record) -> bool {
    matches!(record, Record::InboxItem(_))
}

pub fn subject(source: InboxSource) -> InboxSubject {
    match source {
        InboxSource::Message {
            message, thread, ..
        } => InboxSubject::Thread {
            message: thread.unwrap_or(message),
        },
        InboxSource::Task { task, .. } | InboxSource::Comment { task, .. } => {
            InboxSubject::Task { task }
        }
        InboxSource::Approval { approval } => InboxSubject::Approval { approval },
        InboxSource::DocComment { doc, .. } => InboxSubject::Doc { doc },
        InboxSource::CheckIn { goal, .. } => InboxSubject::Goal { goal },
        InboxSource::Rule { rule, .. } => InboxSubject::Rule { rule },
        InboxSource::Unknown => InboxSubject::Unknown,
    }
}

fn fits(item: &InboxItem, filter: InboxFilter) -> bool {
    let is_wanted = match filter {
        InboxFilter::All => true,
        InboxFilter::Mentions => item.reason == InboxReason::Mention,
        InboxFilter::Tasks => matches!(
            item.source,
            InboxSource::Task { .. } | InboxSource::Comment { .. }
        ),
        InboxFilter::Later => return item.later.is_some() && !item.is_cleared,
        InboxFilter::Unknown => false,
    };
    is_wanted && item.later.is_none() && !item.is_cleared
}

/// The first is the highest number.
type Order = (i64, u64);

fn order(place: InboxPlace, filter: InboxFilter) -> Order {
    let at = place.at.unix_millis();
    let at = if filter == InboxFilter::Later {
        -at
    } else {
        at
    };
    (at, place.item.get())
}

/// A row: what it is about, its place, and its items.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub about: InboxSubject,
    pub place: InboxPlace,
    pub items: Vec<InboxItem>,
}

pub fn rows_of<'a>(items: impl Iterator<Item = &'a InboxItem>, filter: InboxFilter) -> Vec<Row> {
    let place = |it: &InboxItem| InboxPlace {
        at: it.later.unwrap_or(it.shown_at),
        item: it.id,
    };
    let mut items: Vec<_> = items.filter(|it| fits(it, filter)).cloned().collect();
    items.sort_by_key(|it| std::cmp::Reverse(order(place(it), filter)));
    let mut rows = Vec::<Row>::new();
    for item in items {
        let about = subject(item.source);
        match rows.iter_mut().find(|it| it.about == about) {
            Some(row) => row.items.push(item),
            None => rows.push(Row {
                about,
                place: place(&item),
                items: vec![item],
            }),
        }
    }
    rows
}

impl Copy {
    pub fn items(&self) -> impl Iterator<Item = &InboxItem> {
        self.records.values().filter_map(|it| match it {
            Record::InboxItem(it) => Some(it),
            _ => None,
        })
    }

    pub fn item(&self, id: InboxItemId) -> Option<&InboxItem> {
        self.items().find(|it| it.id == id)
    }

    pub fn counts(&self) -> InboxCounts {
        match self.records.get(&RecordKey::InboxCounts) {
            Some(Record::InboxCounts(it)) => *it,
            _ => panic!("they are always there"),
        }
    }

    pub fn take_list(&mut self, load: &Load, stretch: Option<InboxStretch>) {
        let (Load::Inbox { filter, before }, Some(stretch)) = (load, stretch) else {
            return;
        };
        assert_eq!(stretch.filter, *filter);
        let known = self.lists.get(&nth(*filter)).copied();
        // An answer that fits nowhere any more.
        if before.is_none() || known == Some(*before) {
            self.lists.insert(nth(*filter), stretch.next);
        }
    }

    /// What it shows of a list, as far as it is there.
    pub fn rows(&self, filter: InboxFilter) -> Vec<Row> {
        let mut rows = rows_of(self.items(), filter);
        let end = self.lists.get(&nth(filter)).copied().flatten();
        if let Some(end) = end {
            rows.retain(|it| order(it.place, filter) >= order(end, filter));
        }
        rows
    }

    /// Loads the next page of a list, or the first one.
    pub async fn load_list(&mut self, live: &mut Live, filter: InboxFilter) -> Page {
        let before = self.lists.get(&nth(filter)).copied().flatten();
        self.load(live, Load::Inbox { filter, before }).await
    }
}

/// The whole list as the server gives it, page by page.
pub async fn whole(copy: &mut Copy, live: &mut Live, filter: InboxFilter) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut before = None;
    loop {
        let page = copy.load(live, Load::Inbox { filter, before }).await;
        let stretch = page.inbox.expect("it is a list");
        let items = page.records.iter().filter_map(|it| match it {
            Record::InboxItem(it) => Some(it),
            _ => None,
        });
        let items: Vec<_> = items.cloned().collect();
        let more = rows_of(items.iter(), filter);
        assert_eq!(
            more.iter().map(|it| it.items.len()).sum::<usize>(),
            items.len()
        );
        assert!(more.len() <= limits::INBOX_ROWS);
        for row in &more {
            assert!(!rows.iter().any(|it: &Row| it.about == row.about));
            must_have_words(&page, row);
        }
        rows.extend(more);
        let Some(next) = stretch.next else {
            return rows;
        };
        assert_eq!(rows.last().unwrap().place, next);
        before = Some(next);
    }
}

/// The words of the item that speaks for a row come along, with the message
/// that a reply is about.
fn must_have_words(page: &Page, row: &Row) {
    let said = |it: &&InboxItem| it.reason != InboxReason::Reaction;
    let lead = row.items.iter().find(said).unwrap_or(&row.items[0]);
    let has = |key| page.records.iter().any(|it| it.key() == key);
    match lead.source {
        InboxSource::Message {
            message, thread, ..
        } => {
            assert!(has(RecordKey::Message { id: message }));
            assert!(thread.is_none_or(|id| has(RecordKey::Message { id })));
        }
        InboxSource::Comment { comment, .. } => assert!(has(RecordKey::Comment { id: comment })),
        _ => {}
    }
}

/// Compares every list as far as it is held, and every item that a page can
/// have. `truth` begins as a snapshot. What the counts say is what the lists
/// have.
pub async fn must_match(copy: &Copy, person: &Person, truth: &mut Copy, live: &mut Live) {
    assert!(!truth.records.values().any(is_item));
    let mut known = BTreeMap::new();
    let mut counted = Vec::new();
    for filter in LISTS {
        let rows = whole(truth, live, filter).await;
        for item in rows.iter().flat_map(|it| &it.items) {
            known.insert(item.id, item.clone());
        }
        counted.push([
            rows.len(),
            rows.iter()
                .filter(|it| it.items.iter().any(|it| !it.is_read))
                .count(),
        ]);
        if let Some(end) = copy.lists.get(&nth(filter)) {
            let is_shown =
                |it: &Row| end.is_none_or(|end| order(it.place, filter) >= order(end, filter));
            let rows: Vec<_> = rows.into_iter().filter(is_shown).collect();
            assert_eq!(copy.rows(filter), rows, "{filter:?} of {:?}", person.id);
        }
    }
    counted[3][1] = counted[3][0];
    let counts = truth.counts();
    let told = [counts.all, counts.mentions, counts.tasks, counts.later];
    let told = told.map(|it| [it.rows as usize, it.unread as usize]);
    let most = limits::COUNTED as usize;
    let counted: Vec<_> = counted.iter().map(|it| it.map(|it| it.min(most))).collect();
    assert_eq!(told.to_vec(), counted);
    for item in copy.items().filter(|it| !it.is_cleared) {
        assert_eq!(known.get(&item.id), Some(item), "of {:?}", person.id);
    }
    // The other way round is what the lists above are for.
    truth.records.retain(|_, it| !is_item(it));
    let held = copy.records.iter().filter(|(_, it)| is_item(it));
    let held = held.map(|(key, it)| (*key, it.clone()));
    truth.records.extend(held);
}

pub fn reads(about: InboxSubject, up_to: Seq) -> Command {
    Command::ReadInbox { about, up_to }
}

pub fn about_task(task: TaskId) -> InboxSubject {
    InboxSubject::Task { task }
}

pub fn about_thread(message: MessageId) -> InboxSubject {
    InboxSubject::Thread { message }
}

pub fn marks(items: &[InboxItemId], is_read: bool, up_to: Seq) -> Command {
    Command::MarkInbox {
        items: items.to_vec(),
        is_read,
        up_to,
    }
}

pub fn clears(items: &[InboxItemId], is_cleared: bool, up_to: Seq) -> Command {
    Command::ClearInbox {
        items: items.to_vec(),
        is_cleared,
        up_to,
    }
}

pub fn puts_off(items: &[InboxItemId], until: Option<Timestamp>, up_to: Seq) -> Command {
    Command::PutOff {
        items: items.to_vec(),
        until,
        up_to,
    }
}

impl Person {
    /// A new copy with all of its inbox, and the connection after it.
    pub async fn inbox(&self) -> (Copy, Live) {
        let mut copy = self.copy().await;
        let mut live = self.follow(&copy).await;
        for filter in LISTS {
            loop {
                copy.load_list(&mut live, filter).await;
                if copy.lists[&nth(filter)].is_none() {
                    break;
                }
            }
        }
        (copy, live)
    }

    /// Every item that is in a list, with the lowest number first.
    pub async fn news(&self) -> Vec<InboxItem> {
        let (copy, _live) = self.inbox().await;
        copy.items().cloned().collect()
    }
}

/// The last day whose morning was told in the workspace of Rani.
pub async fn told_day(world: &World) -> i32 {
    let day = "SELECT dates_told_on - DATE '1970-01-01' FROM workspaces WHERE id = $1";
    let query = sqlx::query_scalar(day).bind(i64::from(world.rani.workspace));
    query.fetch_one(&world.pool).await.unwrap()
}

/// 08:00 of a day, counted from 1970, in the workspace of Rani.
pub async fn morning_of(world: &World, day: i32) -> Timestamp {
    let morning = "
        SELECT (extract(epoch FROM morning(DATE '1970-01-01' + $2, utc_offset_minutes)) * 1000)::bigint
        FROM workspaces WHERE id = $1
    ";
    let query = sqlx::query_scalar(morning).bind(i64::from(world.rani.workspace));
    let morning = query.bind(day).fetch_one(&world.pool).await.unwrap();
    Timestamp::from_unix_millis(morning)
}

/// A command against everything that is due at `then`, one waiting behind the
/// other for the same lock.
pub async fn against(
    world: &World,
    person: &Person,
    command: Command,
    then: Timestamp,
    is_job_first: bool,
) -> Outcome {
    let held = world.hold().await;
    let (person, pool) = (person.clone(), world.pool.clone());
    let sent = super::batch(vec![command]);
    let job = async move {
        super::own::due_at(&pool, then).await;
    };
    let ask = async move { person.send(&sent).await.outcome };
    let (job, ask) = if is_job_first {
        let job = tokio::spawn(job);
        world.wait_for_blocked(1).await;
        (job, tokio::spawn(ask))
    } else {
        let ask = tokio::spawn(ask);
        world.wait_for_blocked(1).await;
        (tokio::spawn(job), ask)
    };
    world.wait_for_blocked(2).await;
    held.commit().await.unwrap();
    job.await.unwrap();
    ask.await.unwrap()
}

/// Ends the connection that waits for a lock, as if its server had died.
pub async fn cut(world: &World) {
    world.wait_for_blocked(1).await;
    let end = "SELECT count(*) FROM (SELECT pg_terminate_backend(pid) FROM pg_stat_activity
        WHERE datname = current_database() AND wait_event_type = 'Lock') it";
    assert_eq!(world.number(end).await, 1);
}
