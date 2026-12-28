//! The page that finds what was said, in conversations and in threads.

mod filters;
mod row;
mod view;

use gpui_kit::{App, KeyBinding, actions};
use inupm_ui::cmd;

pub use view::{Edge, FoundRow, SearchEvent, SearchKind, SearchView};

actions!(
    search,
    [SelectNext, SelectPrevious, OpenResult, ClearSearch, Focus]
);

/// Around the whole page. The keyboard stays in the field while the selection
/// moves through the results.
const CONTEXT: &str = "MessageSearch";

/// Registers the shortcuts. Call once at startup.
pub fn init(cx: &mut App) {
    // More specific than the bindings of the field itself.
    let field = format!("{CONTEXT} > Input");
    let field = Some(field.as_str());
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, field),
        KeyBinding::new("up", SelectPrevious, field),
        KeyBinding::new("enter", OpenResult, field),
        KeyBinding::new("escape", ClearSearch, field),
        KeyBinding::new(cmd!("f"), Focus, field),
        KeyBinding::new(cmd!("f"), Focus, Some(CONTEXT)),
    ]);
}
