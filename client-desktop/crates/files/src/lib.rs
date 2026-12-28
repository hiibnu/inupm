//! Pictures large, and lists of all files in one place.

mod list;
mod viewer;

use gpui_kit::{App, KeyBinding, actions};
use inupm_ui::cmd;

pub use list::{FilesEvent, FilesView};
pub use viewer::{Viewer, open_viewer};

actions!(
    files,
    [
        SelectNext,
        SelectPrevious,
        OpenFile,
        VisitFile,
        ClearSearch,
        Focus,
        NextPicture,
        PreviousPicture,
        CopyPicture,
        OpenPicture,
        RevealPicture,
        VisitPicture,
    ]
);

/// Around a list. The keyboard stays in the field while the selection moves.
const LIST_CONTEXT: &str = "FileList";
pub const VIEWER_CONTEXT: &str = "FileViewer";

/// Registers the shortcuts. Call once at startup.
pub fn init(cx: &mut App) {
    // More specific than the bindings of the field itself.
    let field = format!("{LIST_CONTEXT} > Input");
    let field = Some(field.as_str());
    let viewer = Some("FileViewer && !PopupMenu");
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, field),
        KeyBinding::new("up", SelectPrevious, field),
        KeyBinding::new("enter", OpenFile, field),
        KeyBinding::new(cmd!("enter"), VisitFile, field),
        KeyBinding::new("escape", ClearSearch, field),
        KeyBinding::new(cmd!("f"), Focus, field),
        KeyBinding::new(cmd!("f"), Focus, Some(LIST_CONTEXT)),
        KeyBinding::new("right", NextPicture, viewer),
        KeyBinding::new("left", PreviousPicture, viewer),
        KeyBinding::new(cmd!("c"), CopyPicture, viewer),
        KeyBinding::new("o", OpenPicture, viewer),
        KeyBinding::new("r", RevealPicture, viewer),
        KeyBinding::new("m", VisitPicture, viewer),
    ]);
}
