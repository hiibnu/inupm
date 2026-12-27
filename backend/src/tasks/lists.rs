//! The order of a few things below one other: fields, steps, and the tags of a
//! task.

use inupm_protocol::Rank;

use crate::{
    Error,
    workspaces::{Change, Step, Stop},
};

/// Where a list is stored. The parameters are the workspace and what it belongs
/// to.
pub struct List {
    /// The ID and the rank of all in it, also of deleted ones, in their order.
    order: &'static str,
    /// Gives each its number in the order times the third parameter.
    spread: &'static str,
}

impl List {
    pub const FIELDS: Self = Self {
        order: "
            SELECT id, rank FROM fields WHERE workspace_id = $1 AND project_id = $2 ORDER BY rank
        ",
        spread: "
            UPDATE fields SET rank = spread.nth * $3
            FROM (
                SELECT id, row_number() OVER (ORDER BY rank) AS nth FROM fields
                WHERE workspace_id = $1 AND project_id = $2
            ) AS spread
            WHERE fields.workspace_id = $1 AND fields.id = spread.id
        ",
    };
    pub const STEPS: Self = Self {
        order: "
            SELECT id, rank FROM task_steps WHERE workspace_id = $1 AND task_id = $2 ORDER BY rank
        ",
        spread: "
            UPDATE task_steps SET rank = spread.nth * $3
            FROM (
                SELECT id, row_number() OVER (ORDER BY rank) AS nth FROM task_steps
                WHERE workspace_id = $1 AND task_id = $2
            ) AS spread
            WHERE task_steps.workspace_id = $1 AND task_steps.id = spread.id
        ",
    };
    /// Of the sidebar. They belong to a member.
    pub const SECTIONS: Self = Self {
        order: "
            SELECT id, rank FROM sections WHERE workspace_id = $1 AND member_id = $2 ORDER BY rank
        ",
        spread: "
            UPDATE sections SET rank = spread.nth * $3
            FROM (
                SELECT id, row_number() OVER (ORDER BY rank) AS nth FROM sections
                WHERE workspace_id = $1 AND member_id = $2
            ) AS spread
            WHERE sections.workspace_id = $1 AND sections.id = spread.id
        ",
    };
    pub const TAGS: Self = Self {
        order: "
            SELECT tag_id, rank FROM task_tags WHERE workspace_id = $1 AND task_id = $2
            ORDER BY rank
        ",
        spread: "
            UPDATE task_tags SET rank = spread.nth * $3
            FROM (
                SELECT tag_id, row_number() OVER (ORDER BY rank) AS nth FROM task_tags
                WHERE workspace_id = $1 AND task_id = $2
            ) AS spread
            WHERE task_tags.workspace_id = $1 AND task_tags.task_id = $2
                AND task_tags.tag_id = spread.tag_id
        ",
    };
}

#[derive(Clone, Copy)]
pub enum Spot {
    /// Behind one of the list, which may be deleted, or first.
    After(Option<i64>),
    Before(i64),
    Last,
}

/// The ID and the rank of whatever stands on both sides of a place.
type Neighbours = (Option<(i64, i64)>, Option<(i64, i64)>);

/// The rank of a place. `None` if `moving` stands there already.
pub async fn rank_in(
    change: &mut Change<'_>,
    list: &List,
    of: i64,
    spot: Spot,
    moving: i64,
) -> Step<Option<i64>> {
    let query = sqlx::query_as::<_, (i64, i64)>(list.order).bind(change.workspace_id());
    let mut order = query.bind(of).fetch_all(&mut *change.conn).await?;
    let place = |id| order.iter().position(|it| it.0 == id);
    // How many stand before it.
    let nth = match spot {
        Spot::After(None) => 0,
        Spot::After(Some(id)) => place(id).ok_or(Stop::UNAVAILABLE)? + 1,
        Spot::Before(id) => place(id).ok_or(Stop::UNAVAILABLE)?,
        Spot::Last => order.len(),
    };
    let neighbours = |order: &[(i64, i64)]| -> Neighbours {
        let before = nth.checked_sub(1).and_then(|it| order.get(it).copied());
        (before, order.get(nth).copied())
    };
    let (before, next) = neighbours(&order);
    if [before, next].iter().flatten().any(|it| it.0 == moving) {
        return Ok(None);
    }
    let between = |(before, next): Neighbours| {
        Rank::between(before.map(|it| Rank(it.1)), next.map(|it| Rank(it.1)))
    };
    if let Some(rank) = between((before, next)) {
        return Ok(Some(rank.0));
    }
    let query = sqlx::query(list.spread)
        .bind(change.workspace_id())
        .bind(of);
    query.bind(Rank::GAP).execute(&mut *change.conn).await?;
    for (it, nth) in order.iter_mut().zip(1..) {
        it.1 = nth * Rank::GAP;
    }
    let rank = between(neighbours(&order));
    let rank = rank.ok_or(Error::Bug("no room in a list that was spread out"))?;
    Ok(Some(rank.0))
}
