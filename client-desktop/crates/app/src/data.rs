//! Where everything is kept, and how it leaves and returns as one file.

use std::{
    env, fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::SystemTime,
};

use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, Styled, WeakEntity, Window,
    component::{ActiveTheme, Disableable, WindowExt, button::Button},
    div,
};
use inupm_domain::{FileDamage, SavedFile, Workspace};
use inupm_settings::{block, note, row, rows};
use inupm_ui::{TypeScale, notice, text, text_count, text_with, text_with_all};

use crate::{
    shell::{Form, Shell},
    store,
};

/// Identifies the last notice about data, so that the next one replaces it.
struct DataNotice;

/// What replaces everything.
enum Next {
    Sample,
    File(Box<SavedFile>),
}

/// The part of the settings about data.
pub struct DataManager {
    workspace: Entity<Workspace>,
    shell: WeakEntity<Shell>,
    /// While a file is written or read, nothing else starts.
    is_working: bool,
}

impl DataManager {
    pub fn new(workspace: Entity<Workspace>, shell: WeakEntity<Shell>) -> Self {
        Self {
            workspace,
            shell,
            is_working: false,
        }
    }

    fn tell(words: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let words = notice(move || words.clone());
        window.push_notification(words.id::<DataNotice>().autohide(true), cx);
    }

    fn export(window: &mut Window, cx: &mut Context<Self>) {
        let home = env::var_os("HOME").map_or_default(PathBuf::from);
        let name = format!("{}.{}", text("data.export_name"), store::ENDING);
        let path = cx.prompt_for_new_path(&home.join("Documents"), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let writing = this.update(cx, |this, cx| {
                this.is_working = true;
                cx.notify();
                let workspace = this.workspace.read(cx).clone();
                let (files, path) = (store::files_folder(cx), path.clone());
                cx.background_spawn(async move { store::export(&workspace, &files, &path) })
            });
            // An error means the view closed.
            let Ok(writing) = writing else {
                return;
            };
            let written = writing.await;
            // An error means the view closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.is_working = false;
                cx.notify();
                let file = name_of(&path);
                let words = match written {
                    Ok(0) => text_with("data.exported", "file", &file),
                    Ok(missing) => text_count(
                        "data.exported_without_one",
                        "data.exported_without",
                        missing as u64,
                    ),
                    Err(_) => text_with("data.export_failed", "file", &file),
                };
                Self::tell(words, window, cx);
            });
        })
        .detach();
    }

    fn import(window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(text("data.import_choose")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let reading = this.update(cx, |this, cx| {
                this.is_working = true;
                cx.notify();
                let (files, path) = (store::files_folder(cx), path.clone());
                cx.background_spawn(async move { read(&path, &files) })
            });
            // An error means the view closed.
            let Ok(reading) = reading else {
                return;
            };
            let found = reading.await;
            // An error means the view closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.is_working = false;
                cx.notify();
                let name = name_of(&path);
                match found {
                    Ok(file) => this.confirm_import(file, &name, window, cx),
                    Err(words) => Self::tell(text_with(words, "file", &name), window, cx),
                }
            });
        })
        .detach();
    }

    fn confirm_import(
        &self,
        file: SavedFile,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names = file
            .names(self.workspace.read(cx).account_email())
            .join(", ");
        let words = if names.is_empty() {
            text_with("data.import_others", "file", name)
        } else {
            text_with_all("data.import_body", &[("file", name), ("names", &names)])
        };
        let next = Next::File(Box::new(file));
        self.confirm(
            "data.import_title",
            words,
            "data.import_confirm",
            next,
            window,
            cx,
        );
    }

    fn confirm(
        &self,
        title: &str,
        words: SharedString,
        confirm: &'static str,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = cx.new(|cx| Question::new(words, cx));
        let focus = question.focus_handle(cx);
        let shell = self.shell.clone();
        // The dialog may ask twice before it closes.
        let next = std::cell::Cell::new(Some(next));
        Form {
            title: text(title),
            confirm,
            body: question.into(),
            focus: Box::new(move |window, cx| focus.focus(window, cx)),
            submit: Rc::new(move |window, cx| {
                if let Some(next) = next.take() {
                    // An error means the window closed.
                    _ = shell.update(cx, |shell, cx| shell.change_data(next, window, cx));
                }
                true
            }),
        }
        .open(window, cx);
    }
}

impl Shell {
    /// Replaces every workspace, once a copy of them is safe.
    fn change_data(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        self.finish(window, cx);
        let (file, done) = match next {
            Next::Sample => (None, "data.sample_done"),
            Next::File(file) => (Some(*file), "data.import_done"),
        };
        let ready = store::prepare_change(self.workspace().read(cx), file, cx);
        cx.spawn_in(window, async move |this, cx| {
            let ready = ready.await;
            // An error means the window closed.
            _ = this.update_in(cx, |shell, window, cx| {
                let words = match ready {
                    Ok(file) => {
                        let next = file.map(|file| file.resume(SystemTime::now()).0);
                        let now = shell.workspace().read(cx);
                        let next = match next {
                            Some(next) => now.succeeded_by(next),
                            None => now.clone().with_fresh_sample(),
                        };
                        shell.show_data(next, window, cx);
                        done
                    }
                    Err(_) => "data.copy_failed",
                };
                let words = notice(move || text(words));
                window.push_notification(words.id::<DataNotice>().autohide(true), cx);
            });
        })
        .detach();
    }
}

fn read(path: &Path, files: &Path) -> Result<SavedFile, &'static str> {
    let bytes = fs::read(path).map_err(|_| "data.import_unreadable")?;
    SavedFile::read(&bytes, files).map_err(|damage| match damage {
        FileDamage::Broken => "data.import_broken",
        FileDamage::Newer => "data.import_newer",
    })
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// The path as people know it, with their own folder as a tilde.
fn short(path: &Path) -> SharedString {
    let home = env::var_os("HOME").map(PathBuf::from);
    let inside = home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned));
    let short = inside.map_or(path.to_owned(), |inside| Path::new("~").join(inside));
    short.to_string_lossy().into_owned().into()
}

impl Render for DataManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(folder) = store::folder_in_use(cx).map(Arc::<Path>::from) else {
            return block("data.title", None, cx).child(note(text("data.in_memory"), cx));
        };
        let hint = |words: &str| Some(text(words));
        let button = |id: &'static str, label: &str| Button::new(id).outline().label(text(label));
        let place = short(&folder);
        let reveal =
            button("reveal-data", "files.reveal").on_click(move |_, _, cx| cx.reveal_path(&folder));
        let export = button("export-data", "data.export_action")
            .disabled(self.is_working)
            .on_click(cx.listener(|_, _, window, cx| Self::export(window, cx)));
        let import = button("import-data", "data.import_action")
            .disabled(self.is_working)
            .on_click(cx.listener(|_, _, window, cx| Self::import(window, cx)));
        let sample = button("restore-sample", "data.sample_action")
            .disabled(self.is_working)
            .on_click(cx.listener(|this, _, window, cx| {
                let words = text("data.sample_body");
                let confirm = "data.sample_confirm";
                this.confirm(
                    "data.sample_title",
                    words,
                    confirm,
                    Next::Sample,
                    window,
                    cx,
                );
            }));
        if self.workspace.read(cx).is_on_server() {
            // Everything else is about workspaces that are only here.
            let place = row(text("data.place"), Some(place), reveal, cx);
            return block("data.title", Some("data.server_hint"), cx).child(rows([place], cx));
        }
        let lines = [
            row(text("data.place"), Some(place), reveal, cx),
            row(text("data.export"), hint("data.export_hint"), export, cx),
            row(text("data.import"), hint("data.import_hint"), import, cx),
            row(text("data.sample"), hint("data.sample_hint"), sample, cx),
        ];
        block("data.title", Some("data.hint"), cx).child(rows(lines, cx))
    }
}

/// What a dialog asks before something that cannot be undone.
pub(crate) struct Question {
    words: SharedString,
    focus: FocusHandle,
}

impl Question {
    pub(crate) fn new(words: SharedString, cx: &mut Context<Self>) -> Self {
        Self {
            words,
            focus: cx.focus_handle(),
        }
    }
}

impl Focusable for Question {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Question {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w_full()
            .track_focus(&self.focus)
            .type_row()
            .text_color(cx.theme().muted_foreground)
            .child(self.words.clone())
    }
}
