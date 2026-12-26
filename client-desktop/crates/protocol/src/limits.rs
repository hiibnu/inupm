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
