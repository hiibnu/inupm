//! Signing in with a code from a mail. Nothing here looks at an account before
//! the right code is there, so nobody can find out which addresses have one.

use inupm_protocol::{
    CodeCheck, CodeOutcome, CodeRequest, CodeSent, Secret, limits as texts,
    sign_in::{CODE_DIGITS, CODE_SECONDS, CODE_TRIES, RESEND_SECONDS},
};
use sqlx::{FromRow, PgConnection};

use super::{
    Caller, hash,
    limits::{self, Limit},
    random_secret, sign_in,
};
use crate::{
    Result,
    api::{App, Refused},
    mail,
};

const FOR_PAIR: i32 = 6;
const FOR_ADDRESS: i32 = 15;
const FOR_CALLER: i32 = 60;
const IN_ALL: i32 = 5_000;

pub async fn send(app: &App, caller: Caller, request: &CodeRequest) -> Result<CodeSent, Refused> {
    let email = texts::clean_email(&request.email).ok_or(Refused::MALFORMED)?;
    let code = random_code()?;
    let mut tx = app.pool.begin().await?;
    let email_mac = app.keys.mac("email", &[email.as_bytes()]);
    let known = match request.again {
        Some(attempt) => may_go_on(&mut tx, &attempt, &email_mac).await?,
        None => None,
    };
    let attempt = known.map_or_else(random_secret, Ok)?;
    let mailbox = limits::mailbox(&email);
    let (home, network) = (caller.home(), caller.network());
    let limit = |kind, of, most| Limit { kind, of, most };
    let mut limits = vec![
        limit("code_pair", vec![email.as_bytes(), &network], FOR_PAIR),
        limit("code_address", vec![mailbox.as_bytes()], FOR_ADDRESS),
    ];
    limits.extend(limits::of_caller("code_ip", &home, &network, FOR_CALLER));
    limits.push(limit("code_total", vec![], IN_ALL));
    limits::count(&mut tx, &app.keys, 1, &limits).await?;
    // Also for an attempt that goes on, whose wrong tries stay.
    let store = "
        INSERT INTO sign_in_attempts (secret_hash, email_mac, code_mac, sent_at, expires_at)
        VALUES ($1, $2, $3, now(), now() + make_interval(secs => $4))
        ON CONFLICT (secret_hash) DO UPDATE SET code_mac = excluded.code_mac,
            sent_at = excluded.sent_at, expires_at = excluded.expires_at
    ";
    let code_mac = app.keys.mac("code", &[attempt.as_bytes(), code.as_bytes()]);
    let query = sqlx::query(store).bind(hash(&attempt));
    let query = query.bind(&email_mac[..]).bind(&code_mac[..]);
    query
        .bind(f64::from(CODE_SECONDS))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let mail = mail::code(request.language, &code);
    app.mailer.send(&email, mail).await?;
    Ok(CodeSent { attempt })
}

/// The same attempt, if it still counts and the last code is not too fresh.
async fn may_go_on(
    conn: &mut PgConnection,
    attempt: &Secret,
    email_mac: &[u8],
) -> Result<Option<Secret>, Refused> {
    let find = "
        SELECT ceil(extract(epoch FROM sent_at - clock_timestamp()) + $3)::integer
        FROM sign_in_attempts
        WHERE secret_hash = $1 AND email_mac = $2 AND used_at IS NULL AND wrong_tries < $4
        FOR UPDATE
    ";
    let query = sqlx::query_scalar::<_, i32>(find).bind(hash(attempt));
    let query = query.bind(email_mac).bind(f64::from(RESEND_SECONDS));
    let wait = query
        .bind(i16::from(CODE_TRIES))
        .fetch_optional(conn)
        .await?;
    match wait.map(u32::try_from) {
        None => Ok(None),
        Some(Ok(wait)) if wait > 0 => Err(Refused::TooMany(Some(wait))),
        Some(_) => Ok(Some(*attempt)),
    }
}

#[derive(FromRow)]
struct Attempt {
    email_mac: Vec<u8>,
    code_mac: Vec<u8>,
    wrong_tries: i16,
    is_used: bool,
    is_late: bool,
}

pub async fn check(app: &App, check: &CodeCheck) -> Result<CodeOutcome, Refused> {
    let email = texts::clean_email(&check.email).ok_or(Refused::MALFORMED)?;
    let is_code =
        check.code.len() == CODE_DIGITS && check.code.bytes().all(|it| it.is_ascii_digit());
    if !is_code {
        return Err(Refused::MALFORMED);
    }
    let mut tx = app.pool.begin().await?;
    let secret_hash = hash(&check.attempt);
    let find = "
        SELECT email_mac::bytea, code_mac::bytea, wrong_tries, used_at IS NOT NULL AS is_used,
            expires_at <= clock_timestamp() AS is_late
        FROM sign_in_attempts WHERE secret_hash = $1 FOR UPDATE
    ";
    let query = sqlx::query_as::<_, Attempt>(find).bind(&secret_hash[..]);
    let Some(attempt) = query.fetch_optional(&mut *tx).await? else {
        return Ok(CodeOutcome::Expired);
    };
    if !app
        .keys
        .fits("email", &[email.as_bytes()], &attempt.email_mac)
    {
        return Ok(CodeOutcome::Expired);
    }
    let most = i16::from(CODE_TRIES);
    if attempt.is_used || attempt.wrong_tries >= most {
        return Ok(CodeOutcome::Void);
    }
    if attempt.is_late {
        return Ok(CodeOutcome::Expired);
    }
    let parts = [&check.attempt.as_bytes()[..], check.code.as_bytes()];
    if !app.keys.fits("code", &parts, &attempt.code_mac) {
        let count = "
            UPDATE sign_in_attempts SET wrong_tries = wrong_tries + 1 WHERE secret_hash = $1
        ";
        let query = sqlx::query(count).bind(&secret_hash[..]);
        query.execute(&mut *tx).await?;
        tx.commit().await?;
        let left = u8::try_from(most - attempt.wrong_tries - 1)?;
        return Ok(match left {
            0 => CodeOutcome::Void,
            left => CodeOutcome::Wrong { left },
        });
    }
    let used = "UPDATE sign_in_attempts SET used_at = now() WHERE secret_hash = $1";
    let query = sqlx::query(used).bind(&secret_hash[..]);
    query.execute(&mut *tx).await?;
    let account = account_of(&mut tx, &email).await?;
    let signed_in = sign_in(app, &mut tx, account).await?;
    tx.commit().await?;
    Ok(CodeOutcome::SignedIn(signed_in))
}

/// The one with this address, which is proven. Makes it if there is none.
async fn account_of(conn: &mut PgConnection, email: &str) -> Result<i64> {
    let insert = "INSERT INTO accounts (email) VALUES ($1) ON CONFLICT (email) DO NOTHING";
    sqlx::query(insert).bind(email).execute(&mut *conn).await?;
    let query = sqlx::query_scalar("SELECT id FROM accounts WHERE email = $1").bind(email);
    Ok(query.fetch_one(conn).await?)
}

/// Every one as likely as any other.
fn random_code() -> Result<String> {
    loop {
        let number = getrandom::u32()? >> 12;
        if number < 1_000_000 {
            return Ok(format!("{number:0CODE_DIGITS$}"));
        }
    }
}
