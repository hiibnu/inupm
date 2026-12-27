//! Taking over what a device kept while the server had no place for it.

use inupm_protocol::{Kept, SavedView, limits};

use super::{settings, sidebar, views};
use crate::{
    Result,
    workspaces::{Change, Held, Step, Stop},
};

/// Nothing if a command would have been refused, because the device cannot ask
/// anyone what to do about it.
fn pass_over(done: Step) -> Result<()> {
    match done {
        Err(Stop::Failed(error)) => Err(error),
        _ => Ok(()),
    }
}

/// Adds what the member does not have yet. Whatever does not fit or is out of
/// sight is passed over, so that one thing never keeps the others away.
pub async fn take_over(change: &mut Change<'_>, kept: &Kept) -> Step {
    if kept.choices.len() > limits::KEPT_CHOICES || kept.views.len() > limits::KEPT_VIEWS {
        return Err(Stop::INVALID);
    }
    for section in &kept.sections {
        change.in_time()?;
        pass_over(sidebar::create(change, section.id, &section.name).await)?;
    }
    for choice in &kept.choices {
        change.in_time()?;
        sidebar::take(change, choice).await?;
    }
    for view in &kept.views {
        change.in_time()?;
        pass_over(take_view(change, view).await)?;
    }
    settings::take(change, &kept.settings).await
}

async fn take_view(change: &mut Change<'_>, view: &SavedView) -> Step {
    if views::is_known(change, view).await? {
        return Ok(());
    }
    // As the trigger counts it. The name can get a number.
    let bytes = "
        SELECT own_bytes('saved_views', jsonb_build_object('name', $1 || ' 200', 'setup', $2))
    ";
    if !limits::fits(&view.name, limits::MESSAGE) || !limits::fits(&view.setup, limits::VIEW_SETUP)
    {
        return Err(Stop::INVALID);
    }
    let query = sqlx::query_scalar::<_, i64>(bytes).bind(&view.name);
    let bytes = query.bind(&view.setup).fetch_one(&mut *change.conn).await?;
    if Held::read(change).await?.own + bytes > limits::OWN_BYTES {
        return Err(Stop::FULL);
    }
    views::save(change, view).await
}
