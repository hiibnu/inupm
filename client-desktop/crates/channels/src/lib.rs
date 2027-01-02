//! Starting conversations: the page with every channel, and the forms for a
//! new channel and a new chat.

mod browse;
mod edit_channel;
mod fields;
mod new_channel;
mod picker;

use gpui_kit::{App, KeyBinding, actions};
use inupm_ui::cmd;

pub use browse::{ChannelsEvent, ChannelsView, Shown};
pub use edit_channel::EditChannel;
pub use fields::switch_row;
pub use new_channel::NewChannel;
pub use picker::PeoplePicker;

actions!(
    channels,
    [
        SelectNext,
        SelectPrevious,
        OpenChannel,
        JoinChannel,
        ClearSearch,
        Focus,
        NextPerson,
        PreviousPerson,
        PickPerson,
        RemoveLastPerson
    ]
);

/// Around the page. The keyboard stays in its field while the selection moves.
const PAGE_CONTEXT: &str = "Channels";
/// Around the field that finds people.
const PICKER_CONTEXT: &str = "PeoplePicker";

/// Registers the shortcuts. Call once at startup.
pub fn init(cx: &mut App) {
    // More specific than the bindings of the fields themselves.
    let page = format!("{PAGE_CONTEXT} > Input");
    let page = Some(page.as_str());
    let picker = format!("{PICKER_CONTEXT} > Input");
    let picker = Some(picker.as_str());
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, page),
        KeyBinding::new("up", SelectPrevious, page),
        KeyBinding::new("enter", OpenChannel, page),
        KeyBinding::new(cmd!("enter"), JoinChannel, page),
        KeyBinding::new("escape", ClearSearch, page),
        KeyBinding::new(cmd!("f"), Focus, page),
        KeyBinding::new(cmd!("f"), Focus, Some(PAGE_CONTEXT)),
        KeyBinding::new("down", NextPerson, picker),
        KeyBinding::new("up", PreviousPerson, picker),
        KeyBinding::new("enter", PickPerson, picker),
        KeyBinding::new("backspace", RemoveLastPerson, picker),
    ]);
}
