//! What a message says where there is no room for its card.

use std::borrow::Cow;

use inupm_domain::Message;

use crate::text;

/// Everything there is to read in it, also when all it brings is a task, a
/// request for approval, or a document that is out of sight.
pub fn message_words(message: &Message) -> Cow<'_, str> {
    let words = message.text();
    if !words.is_empty() {
        words
    } else if message.shared.as_ref().is_some_and(|it| it.is_unseen()) {
        Cow::Owned(text("share.unseen").to_string())
    } else if message.asked.as_ref().is_some_and(|it| it.is_unseen()) {
        Cow::Owned(text("approval.unseen").to_string())
    } else if let Some(doc) = &message.doc {
        let is_unseen = doc.is_unseen();
        Cow::Owned(
            text(if is_unseen {
                "doc.unseen"
            } else {
                "doc.untitled"
            })
            .to_string(),
        )
    } else {
        words
    }
}
