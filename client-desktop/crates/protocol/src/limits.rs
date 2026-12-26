//! What the server accepts at most, and how texts are cleaned before they are
//! compared or stored.

/// Commands in one batch.
pub const BATCH_COMMANDS: usize = 200;
/// Bytes of a request with commands.
pub const BATCH_BYTES: usize = 2 * 1024 * 1024;
/// Members in one `AddToChannel`.
pub const ADDED_MEMBERS: usize = 200;
/// In characters.
pub const MESSAGE: usize = 20_000;
/// In characters.
pub const TASK_TITLE: usize = 500;
/// In characters.
pub const TASK_DESCRIPTION: usize = 100_000;

/// Addresses in one [`Invite`](crate::Invite).
pub const INVITED_AT_ONCE: usize = 20;
/// Of a person, in characters.
pub const PERSON_NAME: usize = 60;
/// In characters.
pub const JOB: usize = 80;
/// In characters.
pub const WORKSPACE_NAME: usize = 32;
/// In characters.
pub const CHANNEL_NAME: usize = 60;
/// In characters.
pub const PROJECT_NAME: usize = 40;
/// Of an address, in characters, as mail servers have it.
const EMAIL: usize = 254;
/// The same for what stands before the `@`.
const MAILBOX: usize = 64;

/// Whether the database can hold a text, which has no place for the character
/// zero, and whether it is short enough.
pub fn fits(text: &str, most: usize) -> bool {
    !text.contains('\0') && text.chars().nth(most).is_none()
}

/// A title is always one line without spaces to spare.
pub fn clean_title(typed: &str) -> String {
    typed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Messages and descriptions keep their lines.
pub fn clean_text(typed: &str) -> &str {
    typed.trim()
}

/// An address in the one form that is compared and stored, or nothing if it is
/// none. Only sending something proves it. Plain letters only, because two that
/// look the same must not be two accounts.
pub fn clean_email(typed: &str) -> Option<String> {
    let email = typed.trim().to_ascii_lowercase();
    let (mailbox, host) = email.split_once('@')?;
    let is_plain = |it: u8| it.is_ascii_alphanumeric() || matches!(it, b'-' | b'_' | b'+');
    let is_host = |label: &str| {
        let is_plain = |it: u8| it.is_ascii_alphanumeric() || it == b'-';
        (1..=63).contains(&label.len())
            && label.bytes().all(is_plain)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let is_good = email.len() <= EMAIL
        && mailbox.len() <= MAILBOX
        && mailbox
            .split('.')
            .all(|it| !it.is_empty() && it.bytes().all(is_plain))
        && host.contains('.')
        && host.split('.').all(is_host);
    is_good.then_some(email)
}
