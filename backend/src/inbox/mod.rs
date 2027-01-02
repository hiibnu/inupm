//! What waits for one person: which event makes an item for whom, what they do
//! with it, and what they are told of it. Sections 49 to 53 of
//! `docs/ARCHITECTURE.md`. The words are never in an item.

mod cleaning;
mod counts;
mod dates;
mod making;
mod reading;
mod records;

use inupm_protocol::Command;

use crate::workspaces::{Change, Step, Stop};

pub use cleaning::{find_old, forget};
pub use counts::{load as load_counts, load_mentions};
pub use dates::{Whose, morning, settle};
pub use making::{
    Felt, Words, answer_taken_back, answered, asked, assigned, checked_in, commented,
    commented_doc, forget_approval, has_word, missed, reacted, said, told_by_rule,
};
pub use reading::{read_mentions, read_thread, wake};
pub use records::{About, Items, page};

/// The four commands of a member about their own inbox.
pub async fn run(change: &mut Change<'_>, command: &Command) -> Step {
    match command {
        Command::ReadInbox { about, up_to } => reading::read(change, *about, *up_to).await,
        Command::MarkInbox {
            items,
            is_read,
            up_to,
        } => reading::mark(change, items, *is_read, *up_to).await,
        Command::ClearInbox {
            items,
            is_cleared,
            up_to,
        } => reading::clear(change, items, *is_cleared, *up_to).await,
        Command::PutOff {
            items,
            until,
            up_to,
        } => reading::put_off(change, items, *until, *up_to).await,
        _ => Err(Stop::UNSUPPORTED),
    }
}
