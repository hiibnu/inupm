//! Sessions. Signing in comes in step 2.

use inupm_protocol::{MemberId, Membership, WorkspaceId};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::Result;

/// What only the device knows. It has no `Debug` and is never stored.
pub struct Token([u8; 32]);

impl Token {
    /// 64 lowercase hex digits.
    pub fn read(text: &str) -> Option<Self> {
        let digit = |it: u8| match it {
            b'0'..=b'9' => Some(it - b'0'),
            b'a'..=b'f' => Some(it - b'a' + 10),
            _ => None,
        };
        let mut token = [0; 32];
        if text.len() != 2 * token.len() {
            return None;
        }
        for (byte, pair) in token.iter_mut().zip(text.as_bytes().as_chunks().0) {
            let [high, low] = *pair;
            *byte = digit(high)? << 4 | digit(low)?;
        }
        Some(Self(token))
    }

    #[cfg(debug_assertions)]
    pub fn random() -> Result<Self> {
        let mut token = [0; 32];
        getrandom::fill(&mut token)?;
        Ok(Self(token))
    }

    #[cfg(debug_assertions)]
    pub fn reveal(&self) -> String {
        let digit = |it: u8| char::from(b"0123456789abcdef"[usize::from(it)]);
        let digits = self
            .0
            .iter()
            .flat_map(|it| [digit(it >> 4), digit(it & 15)]);
        digits.collect()
    }

    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0).into()
    }
}

/// The account of a session that was not ended.
pub async fn account(pool: &PgPool, token: &Token) -> Result<Option<i64>> {
    let account = "SELECT account_id FROM sessions WHERE token_hash = $1 AND revoked_at IS NULL";
    let query = sqlx::query_scalar(account).bind(token.hash());
    Ok(query.fetch_optional(pool).await?)
}

/// Who an account is in a workspace, if they are still in it.
pub async fn membership(
    pool: &PgPool,
    account: i64,
    workspace: WorkspaceId,
) -> Result<Option<MemberId>> {
    let member = "
        SELECT id FROM members WHERE workspace_id = $1 AND account_id = $2 AND is_active
    ";
    let query = sqlx::query_scalar::<_, i64>(member);
    let query = query.bind(i64::from(workspace)).bind(account);
    let member = query.fetch_optional(pool).await?;
    Ok(member.map(MemberId::try_from).transpose()?)
}

pub async fn memberships(pool: &PgPool, account: i64) -> Result<Vec<Membership>> {
    let memberships = "
        SELECT workspaces.id, members.id, workspaces.name
        FROM members JOIN workspaces ON workspaces.id = members.workspace_id
        WHERE members.account_id = $1 AND members.is_active
        ORDER BY workspaces.id
    ";
    let query = sqlx::query_as::<_, (i64, i64, String)>(memberships).bind(account);
    let rows = query.fetch_all(pool).await?;
    rows.into_iter()
        .map(|(workspace, member, name)| {
            Ok(Membership {
                workspace: workspace.try_into()?,
                member: member.try_into()?,
                name,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_read_only_as_it_was_written() {
        let token = Token::random().unwrap();
        let text = token.reveal();
        assert_eq!(Token::read(&text).unwrap().hash(), token.hash());
        assert!(Token::read(&text[1..]).is_none());
        assert!(Token::read(&"G".repeat(64)).is_none());
        assert!(Token::read(&"A".repeat(64)).is_none());
        assert!(Token::read(&"é".repeat(32)).is_none());
    }
}
