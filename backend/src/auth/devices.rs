//! Where an account is signed in. Section 121 of `docs/ARCHITECTURE.md`.

use inupm_protocol::{Device, Devices, SignedInDevice, System, limits};
use sqlx::PgPool;
use time::OffsetDateTime;

use super::Session;
use crate::{
    Result,
    api::Refused,
    workspaces::{timestamp, word},
};

/// Notes what the session is on.
pub async fn name(pool: &PgPool, session: Session, device: &Device) -> Result<(), Refused> {
    let name = &device.name;
    let is_good = limits::fits(name, limits::DEVICE_NAME)
        && limits::clean_title(name) == *name
        && !name.chars().any(char::is_control);
    if !is_good {
        return Err(Refused::MALFORMED);
    }
    let system = match device.system {
        System::Macos => Some("macos"),
        System::Windows => Some("windows"),
        System::Linux => Some("linux"),
        System::Unknown => None,
    };
    let update = "
        UPDATE sessions SET system = $2, device_name = nullif($3, '')
        WHERE id = $1 AND (system, device_name) IS DISTINCT FROM ($2, nullif($3, ''))
    ";
    let query = sqlx::query(update).bind(session.id);
    query.bind(system).bind(name).execute(pool).await?;
    Ok(())
}

type Row = (i64, OffsetDateTime, Option<String>, Option<String>);

pub async fn list(pool: &PgPool, session: Session) -> Result<Devices> {
    let all = "
        SELECT id, created_at, system, device_name FROM sessions
        WHERE account_id = $1 AND revoked_at IS NULL AND expires_at > now()
        ORDER BY created_at DESC, id DESC
    ";
    let query = sqlx::query_as::<_, Row>(all).bind(session.account);
    let rows = query.fetch_all(pool).await?.into_iter();
    let devices = rows.map(|(id, since, system, name)| {
        let system = system.as_deref().map(word).transpose()?;
        Ok(SignedInDevice {
            id: id.try_into()?,
            since: timestamp(since),
            is_this: id == session.id,
            device: Device {
                system: system.unwrap_or_default(),
                name: name.unwrap_or_default(),
            },
        })
    });
    Ok(Devices {
        devices: devices.collect::<Result<_>>()?,
    })
}
