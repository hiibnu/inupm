//! Items as their member gets them: in pages, and in what is told about them.

use std::collections::{BTreeSet, HashMap};

use inupm_protocol::{
    InboxFilter, InboxItem, InboxItemId, InboxPlace, InboxSource, InboxStretch, InboxSubject,
    MemberId, Record, RecordKey, RunSubject, Scope, Seq, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use crate::{
    Error, Result, docs, rules,
    workspaces::{timestamp, visible, word},
};

/// An item with where its source is, from the view `known_items`.
#[derive(FromRow)]
pub struct Row {
    pub id: i64,
    member_id: i64,
    reason: String,
    message_id: Option<i64>,
    task_id: Option<i64>,
    comment_id: Option<i64>,
    approval_id: Option<i64>,
    doc_id: Option<i64>,
    doc_comment_id: Option<i64>,
    goal_id: Option<i64>,
    check_in_id: Option<i64>,
    from_id: i64,
    at: OffsetDateTime,
    raised: i64,
    shown_at: OffsetDateTime,
    later_until: Option<OffsetDateTime>,
    is_read: bool,
    is_cleared: bool,
    for_day: Option<time::Date>,
    conversation_id: Option<i64>,
    thread_id: Option<i64>,
    project_id: Option<i64>,
    /// Of the rule that caused it.
    pub rule_id: Option<i64>,
    #[sqlx(flatten)]
    told: FromRule,
}

/// What a rule told someone, and nothing for every other item.
#[derive(FromRow)]
struct FromRule {
    run_id: Option<i64>,
    #[sqlx(rename = "told")]
    text: Option<String>,
    #[sqlx(rename = "told_about")]
    about: Option<Json<RunSubject>>,
}

impl Row {
    fn source(&self) -> Result<InboxSource> {
        if let (Some(rule), Some(run), Some(Json(subject))) =
            (self.rule_id, self.told.run_id, self.told.about)
        {
            return Ok(InboxSource::Rule {
                rule: rule.try_into()?,
                run: run.try_into()?,
                subject,
            });
        }
        if let (Some(message), Some(conversation)) = (self.message_id, self.conversation_id) {
            return Ok(InboxSource::Message {
                conversation: conversation.try_into()?,
                message: message.try_into()?,
                thread: self.thread_id.map(TryInto::try_into).transpose()?,
            });
        }
        if let (Some(doc), Some(comment)) = (self.doc_id, self.doc_comment_id) {
            return Ok(InboxSource::DocComment {
                doc: doc.try_into()?,
                home: docs::home(self.conversation_id, self.project_id)?,
                comment: comment.try_into()?,
            });
        }
        if let (Some(goal), Some(check_in)) = (self.goal_id, self.check_in_id) {
            return Ok(InboxSource::CheckIn {
                goal: goal.try_into()?,
                check_in: check_in.try_into()?,
            });
        }
        if let Some(approval) = self.approval_id {
            let approval = approval.try_into()?;
            return Ok(InboxSource::Approval { approval });
        }
        let (Some(task), Some(project)) = (self.task_id, self.project_id) else {
            return Err(Error::Bug("an item about nothing"));
        };
        let (task, project) = (task.try_into()?, project.try_into()?);
        Ok(match self.comment_id {
            Some(comment) => InboxSource::Comment {
                task,
                project,
                comment: comment.try_into()?,
            },
            None => InboxSource::Task { task, project },
        })
    }

    pub fn member(&self) -> Result<MemberId> {
        Ok(self.member_id.try_into()?)
    }

    pub fn scope(&self) -> Result<Scope> {
        Ok(self.source()?.scope())
    }

    fn item(&self, rules: &rules::Names) -> Result<InboxItem> {
        Ok(InboxItem {
            id: self.id.try_into()?,
            reason: word(&self.reason)?,
            source: self.source()?,
            from: self.from_id.try_into()?,
            rule: rules::named(rules, self.rule_id)?,
            text: self.told.text.clone().unwrap_or_default(),
            at: timestamp(self.at),
            raised: Seq(self.raised.try_into()?),
            shown_at: timestamp(self.shown_at),
            later: self.later_until.map(timestamp),
            is_read: self.is_read,
            is_cleared: self.is_cleared,
        })
    }
}

fn subject(source: InboxSource) -> InboxSubject {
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

/// The records whose change says something about an item.
fn causes(row: &Row, id: InboxItemId, source: InboxSource) -> Vec<RecordKey> {
    let mut causes = vec![RecordKey::InboxItem { id }];
    match source {
        InboxSource::Message { message, .. } => causes.push(RecordKey::Message { id: message }),
        InboxSource::Task { task, .. } => causes.push(RecordKey::Task { id: task }),
        InboxSource::Comment { task, comment, .. } => {
            causes.push(RecordKey::Task { id: task });
            causes.push(RecordKey::Comment { id: comment });
        }
        InboxSource::Approval { approval } => causes.push(RecordKey::Approval { id: approval }),
        InboxSource::DocComment { doc, comment, .. } => {
            causes.push(RecordKey::Doc { id: doc });
            causes.push(RecordKey::DocComment { id: comment });
        }
        // A goal goes and comes with an event for each of its check-ins.
        InboxSource::CheckIn { check_in, .. } => causes.push(RecordKey::CheckIn { id: check_in }),
        // Nothing else says anything about what a rule told.
        InboxSource::Rule { .. } | InboxSource::Unknown => {}
    }
    if row.for_day.is_some()
        && let Scope::Project { id } = source.scope()
    {
        causes.push(RecordKey::Project { id });
    }
    causes
}

/// What happened that items can be about.
#[derive(Default)]
pub struct About {
    pub messages: BTreeSet<i64>,
    pub comments: BTreeSet<i64>,
    pub tasks: BTreeSet<i64>,
    /// Whether one is archived decides about the dates in it.
    pub projects: BTreeSet<i64>,
    pub approvals: BTreeSet<i64>,
    pub docs: BTreeSet<i64>,
    pub doc_comments: BTreeSet<i64>,
    pub check_ins: BTreeSet<i64>,
    pub items: BTreeSet<i64>,
}

impl About {
    pub fn add(&mut self, key: RecordKey) {
        match key {
            RecordKey::Message { id } => self.messages.insert(id.into()),
            RecordKey::Comment { id } => self.comments.insert(id.into()),
            RecordKey::Task { id } => self.tasks.insert(id.into()),
            RecordKey::Project { id } => self.projects.insert(id.into()),
            RecordKey::Approval { id } => self.approvals.insert(id.into()),
            RecordKey::Doc { id } => self.docs.insert(id.into()),
            RecordKey::DocComment { id } => self.doc_comments.insert(id.into()),
            RecordKey::CheckIn { id } => self.check_ins.insert(id.into()),
            RecordKey::InboxItem { id } => self.items.insert(id.into()),
            _ => false,
        };
    }
}

/// Items of some people that are about what happened, also those that are no
/// record.
const DIRECT: &str = "
    SELECT * FROM known_items WHERE workspace_id = $1 AND id IN (
        SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND member_id = ANY($2) AND message_id = ANY($3)
        UNION SELECT i.id FROM comments c JOIN inbox_items i
            ON i.workspace_id = c.workspace_id AND i.task_id = c.task_id
                AND i.comment_id = c.id
        WHERE c.workspace_id = $1 AND c.id = ANY($4) AND i.member_id = ANY($2)
        UNION SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND member_id = ANY($2) AND task_id = ANY($5)
        UNION SELECT i.id FROM tasks t JOIN inbox_items i
            ON i.workspace_id = t.workspace_id AND i.task_id = t.id
        WHERE t.workspace_id = $1 AND t.project_id = ANY($6) AND i.for_day IS NOT NULL
            AND i.member_id = ANY($2)
        UNION SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND member_id = ANY($2) AND id = ANY($7)
        UNION SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND member_id = ANY($2) AND approval_id = ANY($8)
        UNION SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND member_id = ANY($2) AND doc_id = ANY($9)
        UNION SELECT i.id FROM doc_comments c JOIN inbox_items i
            ON i.workspace_id = c.workspace_id AND i.doc_id = c.doc_id
                AND i.doc_comment_id = c.id
        WHERE c.workspace_id = $1 AND c.id = ANY($10) AND i.member_id = ANY($2)
        UNION SELECT i.id FROM check_ins c JOIN inbox_items i
            ON i.workspace_id = c.workspace_id AND i.goal_id = c.goal_id
                AND i.check_in_id = c.id
        WHERE c.workspace_id = $1 AND c.id = ANY($11) AND i.member_id = ANY($2)
    )
";
/// So many items of one rule come along with one that is told. Each holds its
/// text, and there is no end to them as there is to what people say in a thread.
const TOLD_ALONG: i64 = 20;
/// Everything about the same subjects that is a record. Of a rule what happened
/// ($10), and the newest that were not cleared.
const BESIDE: &str = "
    SELECT * FROM known_items WHERE workspace_id = $1 AND is_living AND id IN (
        SELECT i.id FROM messages m JOIN inbox_items i
            ON i.workspace_id = m.workspace_id AND i.message_id = m.id
        WHERE m.workspace_id = $1 AND m.id = ANY($3) AND i.member_id = ANY($2)
        UNION SELECT i.id FROM messages m JOIN inbox_items i
            ON i.workspace_id = m.workspace_id AND i.message_id = m.id
        WHERE m.workspace_id = $1 AND m.thread_id = ANY($3) AND i.member_id = ANY($2)
        UNION SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND task_id = ANY($4) AND member_id = ANY($2)
        UNION SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND approval_id = ANY($5) AND member_id = ANY($2)
        UNION SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND doc_id = ANY($6) AND member_id = ANY($2)
        UNION SELECT id FROM inbox_items
        WHERE workspace_id = $1 AND goal_id = ANY($7) AND member_id = ANY($2)
        UNION SELECT id FROM (
            SELECT id, row_number() OVER (
                PARTITION BY member_id, rule_id ORDER BY shown_at DESC, id DESC
            ) AS nth
            FROM inbox_items
            WHERE workspace_id = $1 AND rule_id = ANY($8) AND member_id = ANY($2)
                AND run_id IS NOT NULL AND NOT is_cleared
        ) AS newest WHERE nth <= $9
        UNION SELECT unnest($10::bigint[])
    )
";

/// Items of several people, found by what happened.
#[derive(Default)]
pub struct Items {
    /// Those that are records now, with everything else about the same subject:
    /// a row that comes up again must be whole, also for a device that never
    /// loaded the page where it was.
    pub records: Vec<(MemberId, InboxItem)>,
    /// By what happened, also those that are no record.
    told: HashMap<(MemberId, RecordKey), Vec<(InboxItemId, InboxSubject)>>,
    living: HashMap<(MemberId, InboxSubject), Vec<InboxItemId>>,
}

impl Items {
    pub async fn load(
        conn: &mut PgConnection,
        workspace: WorkspaceId,
        readers: &[MemberId],
        about: &About,
    ) -> Result<Self> {
        let mut found = Self::default();
        let ids = |of: &BTreeSet<i64>| of.iter().copied().collect::<Vec<_>>();
        let readers: Vec<_> = readers.iter().copied().map(i64::from).collect();
        let is_none = [
            &about.messages,
            &about.comments,
            &about.tasks,
            &about.projects,
            &about.approvals,
            &about.docs,
            &about.doc_comments,
            &about.check_ins,
            &about.items,
        ];
        if is_none.iter().all(|it| it.is_empty()) {
            return Ok(found);
        }
        let query = sqlx::query_as::<_, Row>(DIRECT).bind(i64::from(workspace));
        let query = query.bind(&readers).bind(ids(&about.messages));
        let query = query.bind(ids(&about.comments)).bind(ids(&about.tasks));
        let query = query.bind(ids(&about.projects)).bind(ids(&about.items));
        let query = query.bind(ids(&about.approvals)).bind(ids(&about.docs));
        let query = query
            .bind(ids(&about.doc_comments))
            .bind(ids(&about.check_ins));
        let direct = query.fetch_all(&mut *conn).await?;
        let [mut threads, mut tasks, mut approvals] = [const { BTreeSet::new() }; 3];
        let [mut docs, mut goals, mut rules] = [const { BTreeSet::new() }; 3];
        let mut told = Vec::new();
        for row in &direct {
            let (member, id) = (row.member_id.try_into()?, row.id.try_into()?);
            let source = row.source()?;
            let subject = subject(source);
            match subject {
                InboxSubject::Thread { message } => threads.insert(i64::from(message)),
                InboxSubject::Task { task } => tasks.insert(i64::from(task)),
                InboxSubject::Approval { approval } => approvals.insert(i64::from(approval)),
                InboxSubject::Doc { doc } => docs.insert(i64::from(doc)),
                InboxSubject::Goal { goal } => goals.insert(i64::from(goal)),
                InboxSubject::Rule { rule } => {
                    told.push(row.id);
                    rules.insert(i64::from(rule))
                }
                InboxSubject::Unknown => false,
            };
            for cause in causes(row, id, source) {
                let told = found.told.entry((member, cause)).or_default();
                told.push((id, subject));
            }
            found.living.entry((member, subject)).or_default();
        }
        if direct.is_empty() {
            return Ok(found);
        }
        let query = sqlx::query_as::<_, Row>(BESIDE).bind(i64::from(workspace));
        let query = query.bind(&readers).bind(ids(&threads)).bind(ids(&tasks));
        let query = query
            .bind(ids(&approvals))
            .bind(ids(&docs))
            .bind(ids(&goals))
            .bind(ids(&rules));
        let query = query.bind(TOLD_ALONG).bind(told);
        let beside = query.fetch_all(&mut *conn).await?;
        let by = beside.iter().filter_map(|it| it.rule_id);
        let names = rules::names(conn, workspace, by).await?;
        for row in beside {
            let member = row.member_id.try_into()?;
            let item = row.item(&names)?;
            // Only what they hear something of.
            if let Some(living) = found.living.get_mut(&(member, subject(item.source))) {
                living.push(item.id);
                found.records.push((member, item));
            }
        }
        Ok(found)
    }

    /// The items of someone that a change of this record says something about.
    pub fn told(&self, reader: MemberId, about: RecordKey) -> &[(InboxItemId, InboxSubject)] {
        self.told.get(&(reader, about)).map_or(&[], Vec::as_slice)
    }

    /// Everything of the same row that is a record.
    pub fn beside(&self, reader: MemberId, subject: InboxSubject) -> &[InboxItemId] {
        let known = self.living.get(&(reader, subject));
        known.map_or(&[], Vec::as_slice)
    }

    /// Whoever hears of any item.
    pub fn readers(&self) -> BTreeSet<MemberId> {
        self.living.keys().map(|it| it.0).collect()
    }
}

/// One page of an inbox.
pub struct Listed {
    pub items: Vec<InboxItem>,
    /// What the first items of the rows are about.
    pub messages: Vec<i64>,
    pub comments: Vec<i64>,
    pub stretch: InboxStretch,
}

/// The rows of a list after `before`, each with all of its items, that the
/// reader sees now. `None` for a filter that nobody knows.
pub async fn page(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    filter: InboxFilter,
    before: Option<InboxPlace>,
) -> Result<Option<Listed>> {
    let is_later = filter == InboxFilter::Later;
    if filter == InboxFilter::Unknown {
        return Ok(None);
    }
    // Nobody has much more than `INBOX_KEPT` of them, so the rows are made here.
    let find = "
        SELECT * FROM known_items
        WHERE workspace_id = $1 AND member_id = $2 AND is_living AND NOT is_cleared
            AND (later_until IS NOT NULL) = $3
            AND (NOT $4 OR reason = 'mention') AND (NOT $5 OR task_id IS NOT NULL)
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(workspace));
    let query = query.bind(i64::from(reader)).bind(is_later);
    let query = query.bind(filter == InboxFilter::Mentions);
    let query = query.bind(filter == InboxFilter::Tasks);
    let rows = query.fetch_all(&mut *conn).await?;
    let by = rows.iter().filter_map(|it| it.rule_id);
    let names = rules::names(conn, workspace, by).await?;
    let items = rows.iter().map(|it| it.item(&names));
    let mut items = items.collect::<Result<Vec<_>>>()?;
    let scopes = items.iter().map(|it| it.source.scope()).collect();
    let visible = visible(conn, workspace, &[reader], Some(&scopes)).await?;
    items.retain(|it| visible.sees(reader, it.source.scope()));
    let place = |it: &InboxItem| InboxPlace {
        at: it.later.unwrap_or(it.shown_at),
        item: it.id,
    };
    let is_before = |one: &InboxPlace, other: &InboxPlace| {
        if one.at == other.at {
            one.item > other.item
        } else {
            (one.at < other.at) == is_later
        }
    };
    items.sort_by(|one, other| {
        let (one, other) = (place(one), place(other));
        is_before(&other, &one).cmp(&is_before(&one, &other))
    });
    let mut places = HashMap::new();
    let mut groups = Vec::<Vec<InboxItem>>::new();
    for item in items {
        let nth = *places
            .entry(subject(item.source))
            .or_insert_with(|| groups.len());
        match groups.get_mut(nth) {
            Some(group) => group.push(item),
            None => groups.push(vec![item]),
        }
    }
    if let Some(before) = before {
        groups.retain(|it| is_before(&before, &place(&it[0])));
    }
    let next = groups.get(limits::INBOX_ROWS).is_some();
    groups.truncate(limits::INBOX_ROWS);
    let next = groups.last().filter(|_| next).map(|it| place(&it[0]));
    let mut listed = Listed {
        items: Vec::new(),
        messages: Vec::new(),
        comments: Vec::new(),
        stretch: InboxStretch { filter, next },
    };
    for group in groups {
        let is_said = |it: &&InboxItem| it.reason != inupm_protocol::InboxReason::Reaction;
        match group.iter().find(is_said).unwrap_or(&group[0]).source {
            InboxSource::Message { message, .. } => listed.messages.push(message.into()),
            InboxSource::Comment { comment, .. } => listed.comments.push(comment.into()),
            // A document comes with its place, and its comments with it. So do
            // the goals.
            InboxSource::Task { .. }
            | InboxSource::Approval { .. }
            | InboxSource::DocComment { .. }
            | InboxSource::CheckIn { .. }
            | InboxSource::Rule { .. }
            | InboxSource::Unknown => {}
        }
        listed.items.extend(group);
    }
    Ok(Some(listed))
}

impl Listed {
    pub fn records(&self) -> impl Iterator<Item = Record> {
        self.items.iter().cloned().map(Record::InboxItem)
    }
}
