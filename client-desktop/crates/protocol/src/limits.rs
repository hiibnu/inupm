//! What the server accepts at most, and how texts are cleaned before they are
//! compared or stored.

/// Commands in one batch.
pub const BATCH_COMMANDS: usize = 200;
/// Bytes of a request with commands.
pub const BATCH_BYTES: usize = 2 * 1024 * 1024;
/// Members in one `AddToChannel` or `CreateChannel`.
pub const ADDED_MEMBERS: usize = 200;
/// In characters.
pub const MESSAGE: usize = 20_000;
/// In characters.
pub const TASK_TITLE: usize = 500;
/// In characters.
pub const TASK_DESCRIPTION: usize = 100_000;

/// Messages in one [`Page`](crate::Page) of a lane, and in the timeline of a
/// conversation in a snapshot.
pub const PAGE: usize = 50;
/// Bytes of texts in one of them. The message that goes above it is the last.
pub const PAGE_BYTES: usize = 512 * 1024;
/// Messages in one [`Load::Messages`](crate::Load::Messages).
pub const PIECES: usize = 50;
/// Threads in one [`Load::Threads`](crate::Load::Threads).
pub const THREADS: usize = 15;
/// Replies that come with each of them.
pub const THREAD_REPLIES: usize = 3;
/// Loads that wait for an answer on one connection.
pub const LOADS: usize = 8;
/// Names in [`Replies`](crate::Replies).
pub const REPLY_AUTHORS: usize = 5;
/// Nothing is counted further than this.
pub const COUNTED: u32 = 1_000;
/// Seconds between two frames that say someone is writing.
pub const TYPING_EVERY: u64 = 3;
/// Seconds until such a frame means nothing any more.
pub const TYPING_COUNTS: u64 = 6;

/// People in a group, with the one who starts it.
pub const GROUP: usize = 50;
/// Of a channel, in characters.
pub const CHANNEL_DESCRIPTION: usize = 1_000;
/// Different reactions to one message.
pub const REACTIONS: usize = 50;
/// Pins in one conversation.
pub const PINS: usize = 200;
/// Messages that one person saved in a workspace.
pub const SAVED: usize = 1_000;
/// What someone says they are doing, in characters.
pub const STATUS: usize = 100;
/// Each part of [`Contact`](crate::Contact), in characters.
pub const CONTACT: usize = 120;

/// Files in one message, without those of a quote.
pub const FILES: usize = 10;
/// Bytes of a file in a message.
pub const FILE_BYTES: u64 = 500 * 1024 * 1024;
/// In characters.
pub const FILE_NAME: usize = 255;
/// Bytes of a photo, and of an emoji.
pub const PICTURE_BYTES: u64 = 512 * 1024;
/// Pixels along each side of a photo or an emoji.
pub const PICTURE_SIDE: u32 = 1_024;
/// In characters.
pub const EMOJI_NAME: usize = 24;
/// Emoji of a workspace that are not deleted.
pub const EMOJI: usize = 500;

/// Of what someone looks for, in characters.
pub const SEARCH: usize = 200;
/// What one page of a search holds.
pub const FOUND: usize = 30;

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

/// The last part of a path, without anything that a system could take for more
/// than a name: slashes, control characters, and signs that turn the direction
/// of writing. Empty if nothing is left.
pub fn clean_file_name(typed: &str) -> String {
    let is_plain = |it: &char| {
        !it.is_control()
            && !matches!(it, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let name = typed.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = clean_title(&name.chars().filter(is_plain).collect::<String>());
    let is_only_dots = name.chars().all(|it| it == '.');
    if is_only_dots { String::new() } else { name }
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
