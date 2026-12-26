//! What a reaction can be.

use serde::{Deserialize, Serialize};

use crate::EmojiId;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Emoji {
    /// One of the six that the application draws itself.
    Drawn { name: Drawn },
    /// Any emoji of Unicode, as [`is_emoji`] accepts it.
    Plain { text: String },
    /// One of the workspace.
    Custom { id: EmojiId },
    /// The application leaves out the reaction.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drawn {
    Agree,
    Love,
    Done,
    Seen,
    Celebrate,
    Funny,
    #[serde(other)]
    Unknown,
}

/// The longest ones are families and flags.
const LONGEST: usize = 16;

/// Whether a text looks like one emoji, so that nobody writes with reactions.
/// Two in a row pass, because telling them apart needs the tables of Unicode.
pub fn is_emoji(text: &str) -> bool {
    let is_part = |it: char| {
        matches!(it,
            '0'..='9' | '#' | '*' | '\u{a9}' | '\u{ae}' | '\u{200d}'
            | '\u{203c}'..='\u{205e}' | '\u{2070}'..='\u{2bff}'
            | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}' | '\u{fe0f}'
            | '\u{1f000}'..='\u{1faff}' | '\u{e0020}'..='\u{e007f}')
    };
    let is_picture = |it: char| !it.is_ascii() && !matches!(it, '\u{200d}' | '\u{fe0f}');
    text.chars().nth(LONGEST).is_none() && text.chars().all(is_part) && text.chars().any(is_picture)
}
