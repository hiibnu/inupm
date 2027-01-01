//! What a call looks like: its page, and the bar that stays while someone works
//! elsewhere. Without a server a call is only played.

mod bar;
mod devices;
mod picture;
mod sources;
mod tile;
mod view;

use gpui_kit::{App, KeyBinding, SharedString, actions};
use inupm_domain::{Call, CallState, Workspace};
use inupm_media::Line;
use inupm_ui::{cmd, length_label, text, text_with};

pub use bar::call_bar;
pub use view::CallView;
#[cfg(test)]
pub use {sources::ask_source, view::trouble_words};

/// Around the page of a call.
pub const CALL_CONTEXT: &str = "Call";

actions!(
    calls,
    [
        /// Mutes the microphone or opens it again.
        ToggleMute,
        ToggleCamera,
        RaiseHand,
        /// Leaves the call, or declines the one that rings.
        LeaveCall
    ]
);

pub fn init(cx: &mut App) {
    let shell = Some("Shell");
    // A letter typed in a field, in a menu, or in the panel is not a command.
    let page = format!("{CALL_CONTEXT} && !PopupMenu && !PopoverContent");
    let page = Some(page.as_str());
    cx.bind_keys([
        KeyBinding::new(cmd!("shift-j"), inupm_chat::OpenCall, shell),
        KeyBinding::new(cmd!("shift-y"), ToggleMute, shell),
        KeyBinding::new(cmd!("shift-e"), LeaveCall, shell),
        KeyBinding::new("m", ToggleMute, page),
        KeyBinding::new("v", ToggleCamera, page),
        KeyBinding::new("h", RaiseHand, page),
    ]);
}

/// How long it runs, or what it waits for.
pub fn call_time(call: &Call, data: &Workspace) -> SharedString {
    match call.state {
        CallState::Ringing => text("call.ringing"),
        CallState::Running if call.minutes(data.now()) == 0 => text("call.just_began"),
        _ => length_label(call.minutes(data.now())),
    }
}

/// How this device is connected, while it is not.
pub fn line_words(line: Option<Line>) -> Option<SharedString> {
    match line? {
        Line::Connecting => Some(text("call.connecting")),
        Line::Reconnecting => Some(text("call.reconnecting")),
        Line::Connected | Line::Ended(_) => None,
    }
}

/// The room of the office that it is in.
pub fn call_room(call: &Call, data: &Workspace) -> Option<SharedString> {
    let mut rooms = data.floor().rooms.iter();
    let room = rooms.find(|room| Some(room.id) == call.room)?;
    Some(text_with("call.in_room", "room", &room.name))
}
