//! What every capability needs: one change of a workspace at a time, who sees
//! what, and the people.

mod by_itself;
mod change;
mod emoji;
mod founding;
mod held;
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

pub use by_itself::{Deed, Moment, by_itself};
pub use change::{Acting, Alone, Change, Step, Stop, Tools, accept, access_of, lock, moment};
pub use emoji::load as load_emoji;
#[cfg(debug_assertions)]
pub use founding::{Company, add_private_project};
pub use founding::{found, may_found};
pub use held::Held;
pub use invitations::{
    Inviter, change_link, check_manager, invite, is_open_to, list, open, resend, withdraw,
};
pub use joining::{decline, invitations_for, join, look};
pub use managing::{is_manager, may, title};
pub use people::load;
pub use visible::{Visible, visible};

/// The end of the year 9999.
const LAST_MILLISECOND: i64 = 253_402_300_799_999;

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

/// The same moment for the database. What it could not hold becomes the nearest
/// one that it can.
pub fn time_of(at: Timestamp) -> Result<OffsetDateTime> {
    let millis = at.unix_millis().clamp(0, LAST_MILLISECOND);
    let nanos = i128::from(millis) * 1_000_000;
    Ok(OffsetDateTime::from_unix_timestamp_nanos(nanos)?)
}

/// Reads a word that the database allows in a column as the enum that has the
/// same word on the wire.
pub fn word<T: for<'de> Deserialize<'de>>(word: &str) -> Result<T> {
    let word: serde::de::value::StrDeserializer<'_, serde_json::Error> = word.into_deserializer();
    Ok(T::deserialize(word)?)
}
