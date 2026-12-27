use inupm_protocol::{Seq, Snapshot};

use super::{
    epoch, look,
    news::{Records, Wanted},
};
use crate::{
    Result,
    api::{App, Reader},
    workspaces::visible,
};

/// Everything that a reader sees at one moment. `None` if they are not in the
/// workspace any more.
pub async fn snapshot(app: &App, reader: Reader) -> Result<Option<Snapshot>> {
    let Reader { workspace, member } = reader;
    let (mut tx, counter) = look(&app.pool, workspace).await?;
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
        capabilities: app.capabilities(),
        scopes: scopes.into_iter().map(content).collect(),
    }))
}
