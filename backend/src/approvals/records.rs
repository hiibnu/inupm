//! Requests as those who may read them get them.

use std::collections::HashMap;

use inupm_protocol::{
    Approval, ApprovalAnswer, ApprovalId, ApprovalKind, Approver, Day, File, MemberId, Record,
    limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::files::of_approvals;
use crate::{
    Error, Result,
    own::Which,
    rules,
    workspaces::{timestamp, word},
};

/// Bytes over the wire that all requests of one reader may take together. Others
/// decide how much is asked of someone, so asking cannot be refused for it.
const LOADED_BYTES: i64 = 8 * 1024 * 1024;

#[derive(FromRow)]
struct Row {
    /// Who gets it.
    reader_id: i64,
    id: i64,
    asked_by: i64,
    asked_at: OffsetDateTime,
    kind: String,
    from_day: Option<i32>,
    to_day: Option<i32>,
    leave_type: Option<String>,
    amount: Option<i64>,
    title: String,
    note: String,
    is_in_order: bool,
    task_id: Option<i64>,
    card_id: Option<i64>,
    rule_id: Option<i64>,
    is_withdrawn: bool,
}

#[derive(FromRow)]
struct Person {
    approval_id: i64,
    member_id: i64,
    is_yes: Option<bool>,
    reason: Option<String>,
    answered_at: Option<OffsetDateTime>,
}

/// Those that wait, those that were asked for not too long ago, and every leave
/// that can still take days of this year, each once for
/// everyone among the readers who asked or approves. Only what a rule asked for
/// has someone who is both. Of all that a reader has
/// first those that wait, then the newest, until `LOADED_BYTES`.
pub async fn load(
    conn: &mut PgConnection,
    workspace: i64,
    which: Which<'_>,
) -> Result<Vec<(MemberId, Record)>> {
    if which.is_none() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT sized.reader_id, q.* FROM (
            SELECT known.reader_id, q.id, sum(q.wire_size + (
                SELECT coalesce(sum(p.wire_size), 0) FROM approval_people p
                WHERE p.workspace_id = $1 AND p.approval_id = q.id
            ) + (
                -- As much as a file of a task takes at most.
                SELECT 1400 * count(*) FROM approval_files h
                WHERE h.workspace_id = $1 AND h.approval_id = q.id
            )) OVER (
                PARTITION BY known.reader_id ORDER BY q.is_waiting DESC, q.asked_at DESC, q.id DESC
            ) AS bytes
            FROM (
                SELECT asked_by AS reader_id, id FROM approvals
                WHERE workspace_id = $1 AND asked_by = ANY($2)
                    AND (id = ANY($3) OR asked_by = ANY($4))
                UNION SELECT member_id, approval_id FROM approval_people
                WHERE workspace_id = $1 AND member_id = ANY($2)
                    AND (approval_id = ANY($3) OR member_id = ANY($4))
            ) AS known JOIN approvals q ON q.workspace_id = $1 AND q.id = known.id
            WHERE q.is_waiting OR q.asked_at >= now() - $5 * interval '1 day'
                OR q.to_day >= (now() AT TIME ZONE 'UTC')::date - date '1970-01-01' - 366
        ) AS sized JOIN approvals q ON q.workspace_id = $1 AND q.id = sized.id
        WHERE sized.bytes <= $6 OR q.id = ANY($3)
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(workspace);
    let query = query.bind(which.readers).bind(which.ids).bind(which.whole);
    let query = query.bind(limits::APPROVAL_DAYS).bind(LOADED_BYTES);
    let rows = query.fetch_all(&mut *conn).await?;
    let ids: Vec<_> = rows.iter().map(|it| it.id).collect();
    let approvers = approvers(conn, workspace, &ids).await?;
    let files = of_approvals(conn, workspace, &ids).await?;
    let by = rows.iter().filter_map(|it| it.rule_id);
    let names = rules::names(conn, workspace.try_into()?, by).await?;
    let records = rows.into_iter().map(|row| {
        let reader = row.reader_id.try_into()?;
        let approvers = approvers.get(&row.id).cloned().unwrap_or_default();
        let files = files.get(&row.id).cloned().unwrap_or_default();
        let approval = approval(row, approvers, files, &names)?;
        Ok((reader, Record::Approval(approval)))
    });
    records.collect()
}

async fn approvers(
    conn: &mut PgConnection,
    workspace: i64,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<Approver>>> {
    let mut approvers = HashMap::<_, Vec<_>>::new();
    if ids.is_empty() {
        return Ok(approvers);
    }
    let find = "
        SELECT approval_id, member_id, is_yes, reason, answered_at FROM approval_people
        WHERE workspace_id = $1 AND approval_id = ANY($2) ORDER BY approval_id, place
    ";
    let query = sqlx::query_as::<_, Person>(find).bind(workspace).bind(ids);
    for person in query.fetch_all(conn).await? {
        let answer = match (person.is_yes, person.reason, person.answered_at) {
            (Some(is_yes), Some(reason), Some(at)) => Some(ApprovalAnswer {
                is_yes,
                reason,
                at: timestamp(at),
            }),
            _ => None,
        };
        let of = approvers.entry(person.approval_id).or_default();
        of.push(Approver {
            member: person.member_id.try_into()?,
            answer,
        });
    }
    Ok(approvers)
}

fn approval(
    row: Row,
    approvers: Vec<Approver>,
    files: Vec<File>,
    rules: &rules::Names,
) -> Result<Approval> {
    let what = match (row.kind.as_str(), row.from_day, row.to_day, row.amount) {
        ("leave", Some(from), Some(to), None) => ApprovalKind::Leave {
            from: Day::try_from(from)?,
            to: Day::try_from(to)?,
            leave: row.leave_type.as_deref().map(word).transpose()?,
        },
        ("purchase", None, None, Some(amount)) => ApprovalKind::Purchase { amount },
        ("document", ..) => ApprovalKind::Document,
        ("other", ..) => ApprovalKind::Other,
        _ => return Err(Error::Bug("a request of no kind")),
    };
    Ok(Approval {
        id: ApprovalId::try_from(row.id)?,
        by: row.asked_by.try_into()?,
        rule: rules::named(rules, row.rule_id)?,
        at: timestamp(row.asked_at),
        what,
        title: row.title,
        note: row.note,
        files,
        approvers,
        is_in_order: row.is_in_order,
        task: row.task_id.map(TryInto::try_into).transpose()?,
        card: row.card_id.map(TryInto::try_into).transpose()?,
        is_withdrawn: row.is_withdrawn,
    })
}
