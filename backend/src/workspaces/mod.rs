//! What every capability needs: one change of a workspace at a time, who sees
//! what, and the people.

mod change;
mod founding;
mod invitations;
mod joining;
mod managing;
mod people;
mod visible;

use std::sync::{Mutex, PoisonError};

use inupm_protocol::{ContentId, IdMint, ProjectId, Timestamp};
use serde::{Deserialize, de::IntoDeserializer};
use time::OffsetDateTime;

use crate::Result;

pub use change::{Change, Step, Stop, accept, access_of};
#[cfg(debug_assertions)]
pub use founding::Company;
pub use founding::found;
pub use invitations::{Inviter, change_link, invite, list, resend, withdraw};
pub use joining::{decline, invitations_for, join, look};
pub use managing::is_manager;
pub use people::load;
pub use visible::{Visible, visible};

/// Makes the IDs of what the server itself writes.
#[derive(Default)]
pub struct Mint(Mutex<IdMint>);

impl Mint {
    pub fn next(&self, now: OffsetDateTime) -> Result<ContentId> {
        let random = getrandom::u64()?;
        let mut mint = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(mint.next(timestamp(now), random))
    }

    pub fn next_project(&self, now: OffsetDateTime) -> Result<ProjectId> {
        let random = getrandom::u64()?;
        let mut mint = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(mint.next_project(timestamp(now), random))
    }
}

pub fn timestamp(at: OffsetDateTime) -> Timestamp {
    let millis = at.unix_timestamp() * 1000 + i64::from(at.millisecond());
    Timestamp::from_unix_millis(millis)
}

/// Reads a word that the database allows in a column as the enum that has the
/// same word on the wire.
pub fn word<T: for<'de> Deserialize<'de>>(word: &str) -> Result<T> {
    let word: serde::de::value::StrDeserializer<'_, serde_json::Error> = word.into_deserializer();
    Ok(T::deserialize(word)?)
}
