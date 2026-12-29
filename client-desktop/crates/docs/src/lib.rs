//! Documents that belong to a channel or a project: the list of them, and one
//! to read, write, and talk about.

mod comments;
mod editor;
mod history;
mod list;
mod merging;
mod page;
mod reading;

use gpui_kit::{App, KeyBinding, actions};
use inupm_ui::cmd;

pub use list::{DocsEvent, DocsView};
pub use page::{DocEvent, DocView, Side};

actions!(
    docs,
    [
        SelectNext,
        SelectPrevious,
        OpenDoc,
        NewDoc,
        ClearSearch,
        Focus,
        NextPart,
        PreviousPart,
        ToggleCheck,
        CommentPart,
        MakeTask,
        OpenLink,
        EditDoc,
        FinishEdit,
        ShareDoc,
        ShowHistory,
        ShowComments,
        CloseSide,
        Heading,
        Checklist,
    ]
);

/// Around a list. The keyboard stays in the field while the selection moves.
const LIST_CONTEXT: &str = "DocList";
/// Around everything that shows one document.
pub const PAGE_CONTEXT: &str = "DocPage";
/// Around the lines while someone reads.
const PARTS_CONTEXT: &str = "DocParts";

/// Registers the shortcuts. Call once at startup.
pub fn init(cx: &mut App) {
    // More specific than the bindings of the field itself.
    let field = format!("{LIST_CONTEXT} > Input");
    let field = Some(field.as_str());
    let parts = Some("DocParts && !PopupMenu");
    let editor = Some("DocEditor > Input");
    // What is open in the field of the comments closes first.
    let written = "DocSide > (Input && !Mentioning && !Asking && !EmojiPanel)";
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, field),
        KeyBinding::new("up", SelectPrevious, field),
        KeyBinding::new("enter", OpenDoc, field),
        KeyBinding::new(cmd!("enter"), NewDoc, field),
        KeyBinding::new("escape", ClearSearch, field),
        KeyBinding::new(cmd!("f"), Focus, field),
        KeyBinding::new(cmd!("f"), Focus, Some(LIST_CONTEXT)),
        KeyBinding::new("down", NextPart, parts),
        KeyBinding::new("up", PreviousPart, parts),
        KeyBinding::new("space", ToggleCheck, parts),
        KeyBinding::new("c", CommentPart, parts),
        KeyBinding::new("t", MakeTask, parts),
        KeyBinding::new("o", OpenLink, parts),
        KeyBinding::new("e", EditDoc, parts),
        KeyBinding::new("enter", EditDoc, parts),
        KeyBinding::new("s", ShareDoc, parts),
        KeyBinding::new("h", ShowHistory, parts),
        KeyBinding::new("escape", CloseSide, Some("DocPage && !PopupMenu")),
        KeyBinding::new("escape", CloseSide, Some(written)),
        KeyBinding::new("escape", FinishEdit, editor),
        KeyBinding::new(cmd!("enter"), FinishEdit, editor),
        KeyBinding::new(cmd!("shift-h"), Heading, editor),
        KeyBinding::new(cmd!("shift-k"), Checklist, editor),
    ]);
}
