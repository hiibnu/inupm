//! How often something may happen on a day in UTC.

use std::net::IpAddr;

use sqlx::PgConnection;
use time::OffsetDateTime;

use super::Keys;
use crate::{Result, api::Refused};

/// As many homes of one network may use up their limits on a day.
const HOMES: i32 = 10;

/// How often `kind` may happen for one thing.
pub struct Limit<'a> {
    /// As `daily_counts` knows it.
    pub kind: &'static str,
    /// What is counted. Only a keyed hash of it is stored.
    pub of: Vec<&'a [u8]>,
    pub most: i32,
}

/// Counts `times` more for each limit, or refuses. After a refusal the caller
/// must roll back. The order must be the same everywhere, because each row stays
/// locked until the end of the transaction.
pub async fn count(
    conn: &mut PgConnection,
    keys: &Keys,
    times: i32,
    limits: &[Limit<'_>],
) -> Result<(), Refused> {
    for limit in limits {
        if !is_within(conn, keys, times, limit).await? {
            return Err(Refused::TooMany(Some(until_tomorrow())));
        }
    }
    Ok(())
}

/// Counts and says whether it was still possible. If not, nothing was counted.
pub async fn is_within(
    conn: &mut PgConnection,
    keys: &Keys,
    times: i32,
    limit: &Limit<'_>,
) -> Result<bool> {
    let mut parts = vec![limit.kind.as_bytes()];
    parts.extend(&limit.of);
    let count = "
        INSERT INTO daily_counts (day, kind, of_mac, count)
        SELECT (now() AT TIME ZONE 'UTC')::date, $1, $2, $3 WHERE $3 <= $4
        ON CONFLICT (day, kind, of_mac) DO UPDATE SET count = daily_counts.count + $3
            WHERE daily_counts.count + $3 <= $4
        RETURNING count
    ";
    let query = sqlx::query_scalar::<_, i32>(count).bind(limit.kind);
    let query = query.bind(keys.mac("limit", &parts));
    let count = query.bind(times).bind(limit.most).fetch_optional(conn);
    Ok(count.await?.is_some())
}

/// Seconds until every count begins anew.
fn until_tomorrow() -> u32 {
    let (hour, minute, second) = OffsetDateTime::now_utc().to_hms();
    let passed = (u32::from(hour) * 60 + u32::from(minute)) * 60 + u32::from(second);
    86_400 - passed
}

/// The limits for whoever calls: for the home, and for the network around it if
/// that is not the same, or one network would be tens of thousands of callers.
pub fn of_caller<'a>(
    kind: &'static str,
    home: &'a [u8],
    network: &'a [u8],
    most: i32,
) -> impl Iterator<Item = Limit<'a>> {
    let network = (network != home).then_some((network, most * HOMES));
    let both = [(home, most)].into_iter().chain(network);
    both.map(move |(of, most)| Limit {
        kind,
        of: vec![of],
        most,
    })
}

/// What fills one mailbox under different addresses. Only for counting: the
/// addresses stay different accounts.
pub fn mailbox(email: &str) -> String {
    let Some((name, host)) = email.split_once('@') else {
        return email.to_owned();
    };
    let name = match name.split_once('+') {
        Some((name, _)) if !name.is_empty() => name,
        _ => name,
    };
    match host {
        "gmail.com" | "googlemail.com" => format!("{}@gmail.com", name.replace('.', "")),
        _ => format!("{name}@{host}"),
    }
}

/// Where a request came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller(IpAddr);

impl Caller {
    pub fn new(address: IpAddr) -> Self {
        Self(address.to_canonical())
    }

    /// Whoever has one address of IPv6 usually has the whole half of it.
    pub fn home(self) -> Vec<u8> {
        match self.0 {
            IpAddr::V4(it) => it.octets().to_vec(),
            IpAddr::V6(it) => it.octets()[..8].to_vec(),
        }
    }

    /// The largest part of IPv6 that anyone gets by just asking for it. The
    /// same as the home for IPv4.
    pub fn network(self) -> Vec<u8> {
        match self.0 {
            IpAddr::V4(it) => it.octets().to_vec(),
            IpAddr::V6(it) => it.octets()[..6].to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_home_is_one_caller() {
        let bytes = |it: &str| Caller::new(it.parse().unwrap()).home();
        assert_eq!(bytes("2001:db8:1:2::1"), bytes("2001:db8:1:2:ffff::9"));
        assert_ne!(bytes("2001:db8:1:2::1"), bytes("2001:db8:1:3::1"));
        assert_eq!(bytes("::ffff:192.0.2.1"), bytes("192.0.2.1"));
        assert_ne!(bytes("192.0.2.1"), bytes("192.0.2.2"));
        let network = |it: &str| Caller::new(it.parse().unwrap()).network();
        assert_eq!(network("2001:db8:1:2::1"), network("2001:db8:1:3::1"));
        assert_ne!(network("2001:db8:1:2::1"), network("2001:db8:2:2::1"));
        assert_eq!(network("::ffff:192.0.2.1"), bytes("192.0.2.1"));
    }

    #[test]
    fn one_mailbox_has_many_addresses() {
        for (address, expected) in [
            ("dewi+a+b@inupm.test", "dewi@inupm.test"),
            ("de.wi@inupm.test", "de.wi@inupm.test"),
            ("+dewi@inupm.test", "+dewi@inupm.test"),
            ("d.e.wi+a@googlemail.com", "dewi@gmail.com"),
        ] {
            assert_eq!(mailbox(address), expected);
        }
    }
}
