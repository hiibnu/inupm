//! What Google says about a person.
//!
//! The signature is not checked, because the token comes straight from the token
//! endpoint over TLS (OpenID Connect Core 3.1.3.7). A token that came any other
//! way must never be read here.

use serde::Deserialize;
use time::OffsetDateTime;

const ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];
/// In characters, as Google promises.
const LONGEST_SUB: usize = 255;

/// It has no `Debug`, because all of it is about a person.
#[derive(Deserialize)]
pub struct Claims {
    iss: String,
    aud: Audience,
    exp: i64,
    nonce: String,
    pub sub: String,
    pub email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    /// The company whose mail Google runs.
    hd: Option<String>,
    pub name: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Claims {
    pub fn read(token: &str) -> Option<Self> {
        let mut parts = token.split('.');
        let (Some(_), Some(claims), Some(_), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        serde_json::from_slice(&from_base64url(claims)?).ok()
    }

    /// Whether the clean address belongs to this person now. For a mailbox that
    /// Google does not run, `email_verified` only says that it once did: whoever
    /// has it today may be someone else.
    pub fn vouches_for(&self, email: &str) -> bool {
        let is_of_company = self.hd.as_ref().is_some_and(|it| !it.is_empty());
        let is_of_google = email.ends_with("@gmail.com") || email.ends_with("@googlemail.com");
        self.email_verified && (is_of_company || is_of_google)
    }

    /// Whether Google made this now, for us, and for this very attempt.
    pub fn check(&self, client: &str, nonce: &str) -> Result<(), &'static str> {
        let is_ours = match &self.aud {
            Audience::One(it) => it == client,
            Audience::Many(them) => matches!(&them[..], [it] if it == client),
        };
        if !ISSUERS.contains(&self.iss.as_str()) {
            Err("the ID token is from someone else")
        } else if !is_ours {
            Err("the ID token is for someone else")
        } else if self.exp <= OffsetDateTime::now_utc().unix_timestamp() {
            Err("the ID token is too old")
        } else if self.nonce != nonce {
            Err("the ID token is of another attempt")
        } else if self.sub.is_empty()
            || self.sub.contains('\0')
            || self.sub.chars().count() > LONGEST_SUB
        {
            Err("the ID token names nobody")
        } else {
            Ok(())
        }
    }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Without padding, as RFC 7636 and JWTs have it.
pub fn base64url(bytes: &[u8]) -> String {
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let mut group = [0; 4];
        group[1..=three.len()].copy_from_slice(three);
        let group = u32::from_be_bytes(group);
        for nth in 0..=three.len() {
            let digit = group >> (18 - 6 * nth) & 63;
            text.push(char::from(DIGITS[digit as usize]));
        }
    }
    text
}

pub fn from_base64url(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for four in text.as_bytes().chunks(4) {
        let mut group = 0;
        for nth in 0..4 {
            let digit = match four.get(nth) {
                Some(digit) => DIGITS.iter().position(|it| it == digit)?,
                None => 0,
            };
            group = group << 6 | u32::try_from(digit).ok()?;
        }
        let full = four.len().checked_sub(1).filter(|it| *it > 0)?;
        bytes.extend_from_slice(&group.to_be_bytes()[1..=full]);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_vouches_only_for_its_own_mailboxes() {
        let vouches = |is_verified: bool, hd: Option<&str>, email: &str| {
            let claims = serde_json::json!({
                "iss": "", "aud": "", "exp": 0, "nonce": "", "sub": "",
                "email_verified": is_verified, "hd": hd,
            });
            let claims: Claims = serde_json::from_value(claims).unwrap();
            claims.vouches_for(email)
        };
        assert!(vouches(true, None, "dewi@gmail.com"));
        assert!(vouches(true, Some("a.example"), "dewi@b.example"));
        assert!(!vouches(false, Some("a.example"), "dewi@a.example"));
        assert!(!vouches(false, None, "dewi@gmail.com"));
        assert!(!vouches(true, None, "dewi@notgmail.com"));
        assert!(!vouches(true, Some(""), "dewi@gmail.com.example"));
    }

    #[test]
    fn base64url_is_the_one_of_the_standard() {
        // RFC 4648, section 10, without the padding.
        let known = [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ];
        for (plain, coded) in known {
            assert_eq!(base64url(plain.as_bytes()), coded);
            assert_eq!(from_base64url(coded).unwrap(), plain.as_bytes());
        }
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
        for wrong in ["A", "Zm9vY", "Zg==", "Z g", "+/8"] {
            assert!(from_base64url(wrong).is_none(), "{wrong}");
        }
    }
}
