//! The inbox: everything that concerns the current member. Also
//! the messages they saved for later, and what they did not send yet.

mod drafts;
mod row;
mod saved;
mod steps;
mod view;

use gpui_kit::{App, KeyBinding, actions};
use inupm_ui::cmd;

pub use drafts::{DraftsEvent, DraftsView};
pub use row::{RowWords, face};
pub use saved::{SavedEvent, SavedView};
pub use view::{Filter, InboxEvent, InboxView};

actions!(
    inbox,
    [
        SelectNext,
        SelectPrevious,
        NextFilter,
        PreviousFilter,
        OpenItem,
        PeekItem,
        GoToSource,
        Clear,
        ToggleRead,
        /// Puts a row off, or brings it back.
        PutOff,
        SendNow,
        Reschedule,
        Undo,
    ]
);

/// Around the list only.
const CONTEXT: &str = "InboxList";
const SAVED_CONTEXT: &str = "SavedList";
const DRAFTS_CONTEXT: &str = "DraftsList";

/// Registers the shortcuts. Call once at startup.
pub fn init(cx: &mut App) {
    let list = Some(CONTEXT);
    let saved = Some(SAVED_CONTEXT);
    let drafts = Some(DRAFTS_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, list),
        KeyBinding::new("up", SelectPrevious, list),
        KeyBinding::new("right", NextFilter, list),
        KeyBinding::new("left", PreviousFilter, list),
        KeyBinding::new("enter", OpenItem, list),
        KeyBinding::new("space", PeekItem, list),
        KeyBinding::new(cmd!("enter"), GoToSource, list),
        KeyBinding::new("e", Clear, list),
        KeyBinding::new("u", ToggleRead, list),
        KeyBinding::new("h", PutOff, list),
        KeyBinding::new(cmd!("z"), Undo, Some("Inbox")),
        KeyBinding::new("down", SelectNext, saved),
        KeyBinding::new("up", SelectPrevious, saved),
        KeyBinding::new("enter", OpenItem, saved),
        KeyBinding::new("e", Clear, saved),
        KeyBinding::new(cmd!("z"), Undo, Some("Saved")),
        KeyBinding::new("down", SelectNext, drafts),
        KeyBinding::new("up", SelectPrevious, drafts),
        KeyBinding::new("enter", OpenItem, drafts),
        KeyBinding::new("backspace", Clear, drafts),
        KeyBinding::new("delete", Clear, drafts),
        KeyBinding::new(cmd!("enter"), SendNow, drafts),
        KeyBinding::new("d", Reschedule, drafts),
        KeyBinding::new(cmd!("z"), Undo, Some("Drafts")),
    ]);
}
