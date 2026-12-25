//! How much a conversation may say, wherever that is chosen.

use gpui_kit::{
    AnyElement, App, ElementId, IntoElement, ParentElement, SharedString, Styled, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::Button,
        h_flex,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
};
use inupm_domain::{Attention, Conversation, ConversationId, ConversationKind, Moment, Workspace};

use crate::{end_label, text, text_with, text_with_all};

/// What someone chose for a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hearing {
    /// From now on.
    Level(Attention),
    /// Only for a while.
    MutedUntil(Moment),
}

impl Hearing {
    pub fn apply(self, id: ConversationId, data: &mut Workspace) -> bool {
        match self {
            Self::Level(level) => data.set_attention(id, level),
            Self::MutedUntil(until) => data.mute_until(id, until),
        }
    }
}

fn level_label(level: Attention) -> SharedString {
    text(match level {
        Attention::All => "notify.all",
        Attention::Mentions => "notify.mentions",
        Attention::Nothing => "notify.nothing",
    })
}

/// Nobody is mentioned in a chat between two, so it says everything or nothing.
fn levels(chat: &Conversation) -> &'static [Attention] {
    if matches!(chat.kind, ConversationKind::Direct(_)) {
        &[Attention::All, Attention::Nothing]
    } else {
        &Attention::ALL
    }
}

/// The level that is offered for the one that applies.
fn shown_level(chat: &Conversation) -> Attention {
    let level = chat.attention();
    if levels(chat).contains(&level) {
        level
    } else {
        Attention::Nothing
    }
}

/// What a conversation may say now.
pub fn attention_label(chat: &Conversation, now: Moment) -> SharedString {
    match chat.muted_until() {
        Some(until) => text_with("notify.muted_until", "at", &end_label(until, now)),
        None => level_label(shown_level(chat)),
    }
}

/// Fills a menu with the levels and the ways to mute for a while.
pub fn attention_menu(
    menu: PopupMenu,
    chat: &Conversation,
    now: Moment,
    pick: impl Fn(Hearing, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    let muted = chat.muted_until().map(|_| attention_label(chat, now));
    let is_timed = muted.is_some();
    let current = shown_level(chat);
    let item = |label: SharedString, hearing: Hearing| {
        let pick = pick.clone();
        PopupMenuItem::new(label).on_click(move |_, window, cx| pick(hearing, window, cx))
    };
    let menu = match muted {
        Some(muted) => menu.label(muted),
        None => menu,
    };
    let menu = levels(chat).iter().fold(menu, |menu, level| {
        let item = item(level_label(*level), Hearing::Level(*level));
        menu.item(item.checked(!is_timed && *level == current))
    });
    let (tomorrow, _) = now.next_mornings();
    menu.separator()
        .item(item(
            text("notify.hour"),
            Hearing::MutedUntil(now.plus_minutes(60)),
        ))
        .item(item(text("notify.tomorrow"), Hearing::MutedUntil(tomorrow)))
}

/// A button that says what a conversation may tell about, and changes it.
pub fn attention_button(
    id: impl Into<ElementId>,
    chat: &Conversation,
    now: Moment,
    pick: impl Fn(Hearing, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let level = attention_label(chat, now);
    let label = text_with_all("notify.of", &[("name", &chat.title()), ("level", &level)]);
    let chat = chat.clone();
    Button::new(id)
        .outline()
        .border_color(theme.border)
        .accessibility_label(label)
        .child(
            h_flex().gap_1p5().child(level).child(
                Icon::new(IconName::ChevronDown)
                    .xsmall()
                    .text_color(theme.muted_foreground),
            ),
        )
        .dropdown_menu(move |menu, _, _| attention_menu(menu, &chat, now, pick.clone()))
        .into_any_element()
}
