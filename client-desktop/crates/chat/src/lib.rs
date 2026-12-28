//! Conversations: the message timeline, threads, and the composer.

mod approval_slip;
mod attach;
mod call_line;
mod closed;
mod composer;
mod delivery;
mod doc_slip;
mod emoji;
mod event_line;
mod find;
mod format;
mod forward;
mod gap;
mod header;
mod host;
mod message_row;
mod message_text;
mod pick_list;
mod quote;
mod reactions;
mod slash;
mod suggest;
mod target;
mod task_finder;
mod task_slip;
mod thread;
mod timeline;
mod waiting;

use gpui_kit::{App, KeyBinding, actions};
use inupm_ui::cmd;

pub use approval_slip::approval_slip;
pub use attach::AttachForm;
pub use composer::{Composer, ComposerEvent, format_button};
pub use delivery::sending_line;
pub use doc_slip::DocSlip;
pub use emoji::{EmojiEvent, EmojiPanel};
pub use event_line::{event_line, event_text};
pub use find::FindBar;
pub use format::{Format, apply as apply_format};
pub use forward::{ForwardForm, Parcel};
pub use host::{Ask, brought_card, pinned_by};
pub use message_row::MessageRow;
pub use message_text::{MessageText, look_style, mention_style};
pub use quote::QuoteCard;
pub use reactions::{Reactable, ReactionPicker, reaction_row};
pub use slash::{SlashCommand, parse as parse_command};
pub use task_finder::TaskFinder;
pub use task_slip::TaskSlip;
pub use thread::ThreadView;
pub use timeline::{ChatEvent, ChatView, mentionable};

actions!(
    chat,
    [
        ReplyInThread,
        MakeTask,
        AttachToTask,
        AskApproval,
        EditMessage,
        DeleteMessage,
        PinMessage,
        SaveMessage,
        ForwardMessage,
        MarkUnread,
        EditLast,
        CancelEdit,
        NextPerson,
        PreviousPerson,
        MentionPerson,
        CloseSuggestions,
        DropQuestion,
        AttachFiles,
        NextEmoji,
        PreviousEmoji,
        EmojiAbove,
        EmojiBelow,
        PickEmoji,
        CloseEmoji,
        Bold,
        Italic,
        Strikethrough,
        Code,
        BulletedList,
        NumberedList,
        FindInChat,
        OpenCall,
        FindOlder,
        FindNewer,
        CloseFind,
        NextChoice,
        PreviousChoice,
        PickChoice
    ]
);

/// Around one message, active while the keyboard is on one of its controls.
const MESSAGE_CONTEXT: &str = "Message";
/// Around a field with a list below it to pick from.
const PICK_CONTEXT: &str = "PickList";

/// Registers the shortcuts. Call once at startup.
pub fn init(cx: &mut App) {
    // The menu and the reactions of a message open inside it and keep their
    // keys to themselves.
    let message = Some("Message && !PopupMenu && !PopoverContent");
    cx.bind_keys([
        KeyBinding::new("t", ReplyInThread, message),
        KeyBinding::new("k", MakeTask, message),
        KeyBinding::new("a", AttachToTask, message),
        KeyBinding::new("y", AskApproval, message),
        KeyBinding::new("e", EditMessage, message),
        KeyBinding::new("p", PinMessage, message),
        KeyBinding::new("s", SaveMessage, message),
        KeyBinding::new("f", ForwardMessage, message),
        KeyBinding::new("u", MarkUnread, message),
        KeyBinding::new("backspace", DeleteMessage, message),
        KeyBinding::new("delete", DeleteMessage, message),
        // More specific than the bindings of the field itself.
        KeyBinding::new("up", EditLast, Some("EmptyComposer > Input")),
        KeyBinding::new("escape", CancelEdit, Some("MessageEditor > Input")),
        KeyBinding::new("escape", CancelEdit, Some("MessageEditor && !PopupMenu")),
    ]);
    let find = format!("{} > Input", find::FIND_CONTEXT);
    let find = Some(find.as_str());
    cx.bind_keys([
        KeyBinding::new("enter", FindOlder, find),
        KeyBinding::new("up", FindOlder, find),
        KeyBinding::new("shift-enter", FindNewer, find),
        KeyBinding::new("down", FindNewer, find),
        KeyBinding::new("escape", CloseFind, find),
        KeyBinding::new("escape", CloseFind, Some(find::FIND_CONTEXT)),
    ]);
    let to = format!("{PICK_CONTEXT} > Input");
    let to = Some(to.as_str());
    cx.bind_keys([
        KeyBinding::new("down", NextChoice, to),
        KeyBinding::new("up", PreviousChoice, to),
        KeyBinding::new("enter", PickChoice, to),
    ]);
    let emoji = format!("{} > Input", emoji::EMOJI_CONTEXT);
    let emoji = Some(emoji.as_str());
    cx.bind_keys([
        KeyBinding::new("right", NextEmoji, emoji),
        KeyBinding::new("left", PreviousEmoji, emoji),
        KeyBinding::new("down", EmojiBelow, emoji),
        KeyBinding::new("up", EmojiAbove, emoji),
        KeyBinding::new("enter", PickEmoji, emoji),
        KeyBinding::new("escape", CloseEmoji, emoji),
        KeyBinding::new("escape", CloseEmoji, Some(emoji::EMOJI_CONTEXT)),
    ]);
    let field = Some("Writing > Input");
    // Registered last, so they win while names are offered.
    let names = Some("Mentioning > Input");
    cx.bind_keys([
        KeyBinding::new(cmd!("b"), Bold, field),
        KeyBinding::new(cmd!("i"), Italic, field),
        KeyBinding::new(cmd!("shift-x"), Strikethrough, field),
        KeyBinding::new(cmd!("e"), Code, field),
        KeyBinding::new(cmd!("shift-a"), AttachFiles, Some("Writing")),
        KeyBinding::new("escape", DropQuestion, Some("Asking > Input")),
        KeyBinding::new("down", NextPerson, names),
        KeyBinding::new("up", PreviousPerson, names),
        KeyBinding::new("enter", MentionPerson, names),
        KeyBinding::new("tab", MentionPerson, names),
        KeyBinding::new("escape", CloseSuggestions, names),
    ]);
}
