//! Files that are on a server. Who brings them is not known here.

use std::{
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use gpui_kit::{
    App, Global, SharedString, Styled, Window,
    component::{ActiveTheme, WindowExt, button::Button, notification::Notification},
};
use inupm_domain::{Attachment, FileProblem, FileSource};

use super::{
    access::{read_bytes, say},
    picture::ask_anew,
};
use crate::{ask_for_new_path, notice, text, text_with};

/// Comes later, and never waits on the thread of the interface.
pub type Fetched<T> = Pin<Box<dyn Future<Output = Result<T, FileProblem>> + Send>>;

/// Brings files of the open workspace to this computer.
pub trait ServerFiles: Send + Sync {
    /// The whole of a picture. It may be here already.
    fn picture(&self, file: &Attachment) -> Fetched<Arc<[u8]>>;
    /// Puts a file where the person wants it.
    fn download(&self, file: &Attachment, to: &Path) -> Fetched<()>;
}

#[derive(Default)]
struct Source(Option<Arc<dyn ServerFiles>>);

impl Global for Source {}

/// Whom to ask from now on.
pub fn set_server_files(files: Option<Arc<dyn ServerFiles>>, cx: &mut App) {
    cx.set_global(Source(files));
    ask_anew(cx);
}

fn source(cx: &App) -> Option<Arc<dyn ServerFiles>> {
    cx.try_global::<Source>().and_then(|it| it.0.clone())
}

pub(super) fn is_on_server(file: &Attachment) -> bool {
    matches!(file.source, FileSource::Server { .. })
}

/// Reads the whole file, wherever it is. Only for pictures, whose size has a
/// limit.
pub(super) fn bytes_of(
    file: &Attachment,
    most: u64,
    cx: &App,
) -> impl Future<Output = Result<Arc<[u8]>, FileProblem>> + Send + use<> {
    let fetched = (is_on_server(file) && file.size <= most)
        .then(|| source(cx).map(|files| files.picture(file)));
    let file = file.clone();
    async move {
        match fetched {
            Some(Some(fetched)) => fetched.await,
            Some(None) => Err(FileProblem::Offline),
            None => read_bytes(&file, most),
        }
    }
}

struct Download;

/// Asks where a file should go, and brings it there.
pub fn download_file(file: &Attachment, window: &mut Window, cx: &mut App) {
    let Some(files) = source(cx) else {
        say(FileProblem::Offline, &file.name, window, cx);
        return;
    };
    let home = std::env::home_dir().unwrap_or_default().join("Downloads");
    let asked = ask_for_new_path(&home, &file.name, cx);
    let file = file.clone();
    window
        .spawn(cx, async move |cx| {
            let Some(to) = asked.await else {
                return;
            };
            let id = file.id.0;
            let name = file.name.clone();
            // An error means the window closed, and then the file still comes.
            _ = cx.update(|window, cx| {
                let words = move || text_with("files.downloading", "name", &name);
                let note = notice(words).id1::<Download>(("download", id));
                window.push_notification(note.autohide(false), cx);
            });
            let done = files.download(&file, &to).await;
            _ = cx.update(|window, cx| {
                let note = match done {
                    Ok(()) => downloaded(file.name.as_ref().into(), to),
                    Err(problem) => failed(&file, problem),
                };
                window.push_notification(note.id1::<Download>(("download", id)), cx);
            });
        })
        .detach();
}

fn downloaded(name: SharedString, to: PathBuf) -> Notification {
    notice(move || text_with("files.downloaded", "name", &name))
        .action(move |_, _, cx| {
            let to = to.clone();
            Button::new("show-download")
                .outline()
                .border_color(cx.theme().border)
                .label(text("files.reveal"))
                .on_click(cx.listener(move |note, _, window, cx| {
                    cx.reveal_path(&to);
                    note.dismiss(window, cx);
                }))
        })
        .autohide(true)
}

fn failed(file: &Attachment, problem: FileProblem) -> Notification {
    let (file, name) = (file.clone(), file.name.clone());
    let key = match problem {
        FileProblem::Offline => "files.download_broke",
        FileProblem::Gone => "files.gone",
        _ => "files.not_saved",
    };
    let note = notice(move || text_with(key, "name", &name)).autohide(false);
    if problem == FileProblem::Gone {
        return note;
    }
    note.action(move |_, _, cx| {
        let file = file.clone();
        Button::new("download-again")
            .outline()
            .border_color(cx.theme().border)
            .label(text("files.again"))
            .on_click(cx.listener(move |note, _, window, cx| {
                note.dismiss(window, cx);
                let file = file.clone();
                window.defer(cx, move |window, cx| download_file(&file, window, cx));
            }))
    })
}
