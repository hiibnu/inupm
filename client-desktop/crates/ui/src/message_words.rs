//! What a message says where there is no room for its card.

use std::borrow::Cow;

use inupm_domain::Message;

use crate::text;

/// Everything there is to read in it, also when all it brings is a task that is
/// out of sight.
pub fn message_words(message: &Message) -> Cow<'_, str> {
    let words = message.text();
    let is_unseen = message.shared.as_ref().is_some_and(|it| it.is_unseen());
    if words.is_empty() && is_unseen {
        Cow::Owned(text("share.unseen").to_string())
    } else {
        words
    }
}
