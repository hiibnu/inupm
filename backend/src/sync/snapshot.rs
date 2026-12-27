use inupm_protocol::{Seq, Snapshot};
use sqlx::PgPool;

use super::{
    CAPABILITIES, epoch, look,
    news::{Records, Wanted},
};
use crate::{Result, api::Reader, workspaces::visible};

/// Everything that a reader sees at one moment. `None` if they are not in the
/// workspace any more.
pub async fn snapshot(pool: &PgPool, reader: Reader) -> Result<Option<Snapshot>> {
    let Reader { workspace, member } = reader;
    let (mut tx, counter) = look(pool, workspace).await?;
    let visible = visible(&mut tx, workspace, &[member], None).await?;
    if !visible.is_active(member) {
        return Ok(None);
    }
    let scopes = visible.all();
    let wanted = Wanted {
        scopes: scopes.clone(),
        own_of: [member].into(),
        ..Wanted::default()
    };
    let records = Records::load(&mut tx, workspace, &[member], &wanted).await?;
    let epoch = epoch(&mut tx).await?;
    tx.commit().await?;
    let content = |scope| records.content(member, scope, &visible);
    Ok(Some(Snapshot {
        epoch,
        seq: Seq(counter.seq.try_into()?),
        me: member,
        capabilities: CAPABILITIES.to_vec(),
        scopes: scopes.into_iter().map(content).collect(),
    }))
}
