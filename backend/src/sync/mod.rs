//! How everyone hears of every change that is for them.

mod ephemeral;
mod events;
mod forget;
mod hub;
mod live;
mod loads;
mod news;
mod sender;
mod snapshot;

use inupm_protocol::{Capability, Epoch, WorkspaceId};
use sqlx::{FromRow, PgConnection, PgPool, Postgres, Transaction};

use crate::Result;

pub use events::Events;
pub use forget::start as start_forgetting;
pub use hub::Hub;
pub use live::converse;
pub use news::{for_reader, named_in};
pub use snapshot::snapshot;

/// All of what this server can do.
const CAPABILITIES: [Capability; 21] = Capability::STEP_3;

/// Where a workspace stands.
#[derive(Clone, Copy, FromRow)]
struct Counter {
    seq: i64,
    forgotten_seq: i64,
}

/// Opens a view of one moment. The counter is read first, and because whoever
/// writes changes it together with the data, everything read after it is
/// exactly as it was at `seq`.
async fn look(
    pool: &PgPool,
    workspace: WorkspaceId,
) -> Result<(Transaction<'static, Postgres>, Counter)> {
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    let counter = "SELECT seq, forgotten_seq FROM workspace_counters WHERE workspace_id = $1";
    let query = sqlx::query_as(counter).bind(i64::from(workspace));
    let counter = query.fetch_one(&mut *tx).await?;
    Ok((tx, counter))
}

async fn epoch(conn: &mut PgConnection) -> Result<Epoch> {
    let query = sqlx::query_scalar::<_, Vec<u8>>("SELECT epoch FROM server_state");
    let epoch = query.fetch_one(conn).await?;
    Ok(Epoch::try_from(epoch.as_slice())?)
}
