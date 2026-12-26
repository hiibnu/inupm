//! Asking the system for files, and the clipboard. A script can take the place
//! of both, so that it opens no window of the system and leaves the clipboard
//! of the person alone.

use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui_kit::{App, ClipboardItem, PathPromptOptions, Task};

/// The folder of the script that plays the system. Only for the scripts in
/// `backend/scripts`.
const PLAYED: &str = "INUPM_SYSTEM";
/// What the script chose, one path in each line. Without it nothing is chosen.
const CHOSEN: &str = "chosen";
const CLIPBOARD: &str = "clipboard";

/// Release builds never look.
fn played() -> Option<PathBuf> {
    if cfg!(not(debug_assertions)) {
        return None;
    }
    std::env::var_os(PLAYED).map(Into::into)
}

fn chosen(folder: &Path) -> Option<Vec<PathBuf>> {
    let lines = fs::read_to_string(folder.join(CHOSEN)).ok()?;
    let paths: Vec<_> = lines.lines().map(PathBuf::from).collect();
    (!paths.is_empty()).then_some(paths)
}

/// Asks for files. Nothing comes back if the person changes their mind.
pub fn ask_for_paths(options: PathPromptOptions, cx: &App) -> Task<Option<Vec<PathBuf>>> {
    if let Some(folder) = played() {
        return Task::ready(chosen(&folder));
    }
    let asked = cx.prompt_for_paths(options);
    cx.background_executor()
        .spawn(async move { asked.await.ok()?.ok()? })
}

/// Asks where a new file goes.
pub fn ask_for_new_path(folder: &Path, name: &str, cx: &App) -> Task<Option<PathBuf>> {
    if let Some(played) = played() {
        return Task::ready(chosen(&played).and_then(|it| it.into_iter().next()));
    }
    let asked = cx.prompt_for_new_path(folder, Some(name));
    cx.background_executor()
        .spawn(async move { asked.await.ok()?.ok()? })
}

pub fn copy_words(words: String, cx: &App) {
    let Some(folder) = played() else {
        cx.write_to_clipboard(ClipboardItem::new_string(words));
        return;
    };
    // The script notices what is missing.
    _ = fs::write(folder.join(CLIPBOARD), words);
}

pub fn copied_words(cx: &App) -> Option<String> {
    let Some(folder) = played() else {
        return cx.read_from_clipboard()?.text();
    };
    fs::read_to_string(folder.join(CLIPBOARD)).ok()
}
