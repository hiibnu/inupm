//! What stands in the database in the place of secrets and addresses.

use hmac::{Hmac, KeyInit, Mac};
use inupm_protocol::Secret;
use sha2::{Digest, Sha256};

use crate::Result;

/// Fewer different bytes than this among the 32 of a key are no accident.
const DIFFERENT_BYTES: usize = 16;

/// Makes keyed hashes with `INUPM_SECRET`. It has no `Debug`.
#[derive(Clone)]
pub struct Keys(Hmac<Sha256>);

impl Keys {
    /// 64 hex digits that look random.
    pub fn read(text: &str) -> Option<Self> {
        let secret = Secret::try_from(text.to_ascii_lowercase()).ok()?;
        let mut bytes = secret.as_bytes().to_vec();
        bytes.sort_unstable();
        bytes.dedup();
        if bytes.len() < DIFFERENT_BYTES {
            return None;
        }
        Hmac::new_from_slice(secret.as_bytes()).ok().map(Self)
    }

    pub fn mac(&self, label: &str, parts: &[&[u8]]) -> [u8; 32] {
        self.over(label, parts).finalize().into_bytes().into()
    }

    /// Takes the same time whether it fits or not.
    pub fn fits(&self, label: &str, parts: &[&[u8]], mac: &[u8]) -> bool {
        self.over(label, parts).verify_slice(mac).is_ok()
    }

    /// Each part after its length, so that no two lists of parts are the same
    /// bytes.
    fn over(&self, label: &str, parts: &[&[u8]]) -> Hmac<Sha256> {
        let mut mac = self.0.clone();
        mac.update(label.as_bytes());
        mac.update(&[0]);
        for part in parts {
            let length = u32::try_from(part.len()).unwrap_or(u32::MAX);
            mac.update(&length.to_be_bytes());
            mac.update(part);
        }
        mac
    }
}

pub fn hash(secret: &Secret) -> [u8; 32] {
    Sha256::digest(secret.as_bytes()).into()
}

pub fn random_secret() -> Result<Secret> {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret)?;
    Ok(Secret::from_bytes(secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weak_key_is_none() {
        let good = "000102030405060708090a0b0c0d0e0f".repeat(2);
        assert!(Keys::read(&good).is_some());
        for weak in [
            "",
            &good[2..],
            &"0".repeat(64),
            &"0123456789abcdef".repeat(4),
        ] {
            assert!(Keys::read(weak).is_none());
        }
    }

    #[test]
    fn parts_never_run_into_each_other() {
        let keys = Keys::read(&"000102030405060708090a0b0c0d0e0f".repeat(2)).unwrap();
        assert_ne!(keys.mac("a", &[b"bc", b"d"]), keys.mac("a", &[b"b", b"cd"]));
        assert_ne!(keys.mac("a", &[b"b"]), keys.mac("ab", &[]));
        assert!(keys.fits("a", &[b"b"], &keys.mac("a", &[b"b"])));
        assert!(!keys.fits("a", &[b"b"], &keys.mac("b", &[b"b"])));
    }
}
