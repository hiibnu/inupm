use gpui_kit::{App, SharedString, assets::IconName as AppIcon, component::Icon};
use inupm_domain::Conversation;

use crate::{IconTile, app_tokens, text_count};

/// The picture of a channel or a group. A direct chat shows the portrait of
/// the other person instead. `size` is in rem.
pub fn conversation_tile(chat: &Conversation, size: f32, cx: &App) -> IconTile {
    let icon = match (chat.is_channel(), chat.is_private) {
        (true, false) => AppIcon::Hash,
        (true, true) => AppIcon::Lock,
        (false, _) => AppIcon::Users,
    };
    IconTile::new(Icon::new(icon), app_tokens(cx).pastel(chat.id.0), size)
}

/// How many people are in a conversation, in words.
pub fn member_count(chat: &Conversation) -> SharedString {
    let count = chat.members.len() as u64;
    text_count("channel.one_member", "channel.members", count)
}
