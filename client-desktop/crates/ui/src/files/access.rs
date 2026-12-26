//! Everything that touches the disk. All of it happens in the background.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    App, ClipboardEntry, ClipboardItem, Context, Entity, ExternalPaths, Image, ImageFormat,
    InteractiveElement, IntoElement, MouseMoveEvent, ParentElement, PathPromptOptions,
    PlatformInput, SharedString, Styled, TestSupportExt, Window, canvas,
    component::{ActiveTheme, WindowExt, h_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Attachment, FilePlace, FileProblem, FileSource, NewFile, Workspace};

use super::server::{bytes_of, download_file, is_on_server};
use crate::{
    Elevation, TypeScale, ask_for_paths, moment_label, notice, text, text_with, undo_button,
};

/// Files that can be attached, and why others cannot.
#[derive(Clone, Debug, Default)]
pub struct Picked {
    pub files: Vec<NewFile>,
    pub problems: Vec<(SharedString, FileProblem)>,
}

/// What was copied elsewhere and can be attached.
pub enum Clip {
    Paths(Vec<PathBuf>),
    Picture(Image),
}

/// Identify the notifications of this module.
struct Failed;
struct Removed;

fn problem_of(error: &io::Error) -> FileProblem {
    match error.kind() {
        io::ErrorKind::NotFound => FileProblem::Missing,
        _ => FileProblem::Unreadable,
    }
}

fn read_one(path: &Path, name: &str) -> Result<NewFile, FileProblem> {
    let facts = fs::metadata(path).map_err(|error| problem_of(&error))?;
    if facts.is_dir() {
        return Err(FileProblem::Folder);
    }
    // Opening anything else, such as a pipe, can wait forever.
    if !facts.is_file() {
        return Err(FileProblem::Unreadable);
    }
    FileProblem::check_size(facts.len())?;
    // Only opening shows whether this program may read it.
    fs::File::open(path).map_err(|error| problem_of(&error))?;
    Ok(NewFile {
        name: name.into(),
        size: facts.len(),
        source: FileSource::Path(path.into()),
    })
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn read_all(paths: &[PathBuf]) -> Picked {
    let mut picked = Picked::default();
    for path in paths {
        let name = name_of(path);
        match read_one(path, &name) {
            Ok(file) => picked.files.push(file),
            Err(problem) => picked.problems.push((name.into(), problem)),
        }
    }
    picked
}

/// Looks at files in the background and goes on with what can be attached.
pub fn read_later<V: 'static>(
    paths: Vec<PathBuf>,
    window: &mut Window,
    cx: &mut Context<V>,
    done: impl FnOnce(&mut V, Picked, &mut Window, &mut Context<V>) + 'static,
) {
    let reading = cx
        .background_executor()
        .spawn(async move { read_all(&paths) });
    cx.spawn_in(window, async move |this, cx| {
        let picked = reading.await;
        // An error means the view closed.
        _ = this.update_in(cx, |this, window, cx| done(this, picked, window, cx));
    })
    .detach();
}

/// Asks the system for files.
pub fn choose_files<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    done: impl FnOnce(&mut V, Picked, &mut Window, &mut Context<V>) + 'static,
) {
    let options = PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(text("files.choose")),
    };
    let paths = ask_for_paths(options, cx);
    cx.spawn_in(window, async move |this, cx| {
        let Some(paths) = paths.await else {
            return;
        };
        // An error means the view closed.
        _ = this.update_in(cx, |_, window, cx| read_later(paths, window, cx, done));
    })
    .detach();
}

/// Files or a picture in the clipboard. Copied text wins over a picture of it.
pub fn clipped(cx: &App) -> Option<Clip> {
    let entries = cx.read_from_clipboard()?.into_entries();
    let mut picture = None;
    let mut has_text = false;
    for entry in entries {
        match entry {
            ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => {
                return Some(Clip::Paths(paths.paths().to_vec()));
            }
            ClipboardEntry::Image(image) => picture = Some(image),
            ClipboardEntry::String(words) => has_text |= !words.text().trim().is_empty(),
            ClipboardEntry::ExternalPaths(_) => {}
        }
    }
    picture.filter(|_| !has_text).map(Clip::Picture)
}

fn ending(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
    }
}

impl Picked {
    /// A copied picture has no name, so it is called after the time.
    pub fn pasted(image: &Image, data: &Workspace) -> Self {
        let time = moment_label(data.now()).replace([':', ' '], ".");
        let name = text_with("files.pasted", "time", &time);
        let name = format!("{name}.{}", ending(image.format()));
        let size = image.bytes().len() as u64;
        match FileProblem::check_size(size) {
            Ok(()) => Self {
                files: vec![NewFile::from_bytes(name, image.bytes())],
                problems: Vec::new(),
            },
            Err(problem) => Self {
                files: Vec::new(),
                problems: vec![(name.into(), problem)],
            },
        }
    }
}

/// Says in one sentence why a file was not attached.
pub fn problem_words(name: &str, problem: FileProblem) -> SharedString {
    let key = match problem {
        FileProblem::Missing => "files.missing",
        FileProblem::Unreadable => "files.unreadable",
        FileProblem::Folder => "files.folder",
        FileProblem::Empty => "files.empty",
        FileProblem::TooLarge => "files.too_large",
        FileProblem::TooMany => "files.too_many",
        FileProblem::Offline => "files.offline",
        FileProblem::Gone => "files.gone",
    };
    text_with(key, "name", name)
}

pub fn attach_label() -> SharedString {
    text("files.attach")
}

/// Where a file is on the disk. What is not there yet is written next to other
/// temporary files, because other programs can only open what is on the disk.
fn on_disk(file: &Attachment) -> Result<PathBuf, FileProblem> {
    match &file.source {
        FileSource::Path(path) => {
            fs::metadata(path).map_err(|error| problem_of(&error))?;
            Ok(path.to_path_buf())
        }
        FileSource::Bytes(bytes) => {
            let folder = std::env::temp_dir().join("inupm").join(format!(
                "{}-{}",
                std::process::id(),
                file.id.0
            ));
            let name = name_of(Path::new(&*file.name));
            let path = folder.join(name);
            let written = fs::create_dir_all(&folder).and_then(|()| fs::write(&path, bytes));
            written.map_err(|_| FileProblem::Unreadable)?;
            Ok(path)
        }
        FileSource::Server { .. } => Err(FileProblem::Offline),
    }
}

pub(super) fn say(problem: FileProblem, name: &str, window: &mut Window, cx: &mut App) {
    let name = name.to_owned();
    let note = notice(move || problem_words(&name, problem)).id::<Failed>();
    window.push_notification(note.autohide(true), cx);
}

fn with_path(
    file: &Attachment,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&Path, &mut App) + 'static,
) {
    let (file, name) = (file.clone(), file.name.clone());
    let path = cx
        .background_executor()
        .spawn(async move { on_disk(&file) });
    window
        .spawn(cx, async move |cx| {
            let path = path.await;
            // An error means the window closed.
            _ = cx.update(|window, cx| match path {
                Ok(path) => then(&path, cx),
                Err(problem) => say(problem, &name, window, cx),
            });
        })
        .detach();
}

/// Opens a file with the program the system has for it. One on a server has to
/// be somewhere on this computer first, and the person says where.
pub fn open_file(file: &Attachment, window: &mut Window, cx: &mut App) {
    if is_on_server(file) {
        download_file(file, window, cx);
        return;
    }
    with_path(file, window, cx, |path, cx| cx.open_with_system(path));
}

/// Shows where a file is.
pub fn reveal_file(file: &Attachment, window: &mut Window, cx: &mut App) {
    if is_on_server(file) {
        download_file(file, window, cx);
        return;
    }
    with_path(file, window, cx, |path, cx| cx.reveal_path(path));
}

/// Reads the whole file. Only for pictures, whose size has a limit.
pub(super) fn read_bytes(file: &Attachment, most: u64) -> Result<Arc<[u8]>, FileProblem> {
    if file.size > most {
        return Err(FileProblem::TooLarge);
    }
    match &file.source {
        FileSource::Bytes(bytes) => Ok(bytes.clone()),
        FileSource::Path(path) => {
            let size = fs::metadata(path)
                .map_err(|error| problem_of(&error))?
                .len();
            // It may have grown since it was attached.
            if size > most {
                return Err(FileProblem::TooLarge);
            }
            let bytes = fs::read(path).map_err(|error| problem_of(&error))?;
            Ok(bytes.into())
        }
        FileSource::Server { .. } => Err(FileProblem::Offline),
    }
}

/// The format of a picture, by its first bytes.
pub(super) fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    let starts: [(&[u8], ImageFormat); 7] = [
        (b"\x89PNG", ImageFormat::Png),
        (b"\xff\xd8\xff", ImageFormat::Jpeg),
        (b"GIF8", ImageFormat::Gif),
        (b"BM", ImageFormat::Bmp),
        (b"II*\0", ImageFormat::Tiff),
        (b"MM\0*", ImageFormat::Tiff),
        (b"\0\0\x01\0", ImageFormat::Ico),
    ];
    if let Some((_, format)) = starts.iter().find(|(start, _)| bytes.starts_with(start)) {
        return Some(*format);
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Some(ImageFormat::Webp);
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    head.contains("<svg").then_some(ImageFormat::Svg)
}

/// Puts a picture in the clipboard, to be pasted anywhere.
pub fn copy_picture(file: &Attachment, window: &mut Window, cx: &mut App) {
    let name = file.name.clone();
    let bytes = bytes_of(file, super::picture::LARGEST, cx);
    let bytes = cx.background_executor().spawn(bytes);
    window
        .spawn(cx, async move |cx| {
            let bytes = bytes.await;
            // An error means the window closed.
            _ = cx.update(|window, cx| {
                let image = bytes.and_then(|bytes| {
                    let format = format_of(&bytes).ok_or(FileProblem::Unreadable)?;
                    Ok(Image::from_bytes(format, bytes.to_vec()))
                });
                match image {
                    Ok(image) => cx.write_to_clipboard(ClipboardItem::new_image(&image)),
                    Err(problem) => say(problem, &name, window, cx),
                }
            });
        })
        .detach();
}

/// Takes a file away and offers to undo it.
pub fn remove_file(
    workspace: &Entity<Workspace>,
    place: FilePlace,
    file: &Attachment,
    window: &mut Window,
    cx: &mut App,
) {
    let removed = workspace.update(cx, |data, cx| {
        cx.notify();
        data.remove_file(place, file.id)
    });
    let Some(removed) = removed else {
        return;
    };
    let (workspace, name) = (workspace.clone(), file.name.clone());
    let undo = notice(move || text_with("files.removed", "name", &name))
        .id1::<Removed>(("file-removed", file.id.0))
        .action(undo_button("undo-remove-file", move |_, cx| {
            workspace.update(cx, |data, cx| {
                if data.restore_file(&removed) {
                    cx.notify();
                }
            });
        }))
        .autohide(true);
    window.push_notification(undo, cx);
}

/// After a key was pressed nothing counts as below the pointer until it moves,
/// and files that are held above the window do not count as moving it. This moves
/// it for them, so that they can be dropped.
fn wake_pointer() -> impl IntoElement {
    let listen = |_, (), window: &mut Window, _: &mut App| {
        window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() && cx.has_active_drag() && window.last_input_was_keyboard() {
                let event = event.clone();
                window.defer(cx, move |window, cx| {
                    window.dispatch_event(PlatformInput::MouseMove(event), cx);
                });
            }
        });
    };
    canvas(|_, _, _| {}, listen).absolute().size_0()
}

/// Lets files be dropped anywhere on a surface, and says so while they are held
/// above it. The surface has to be relative and complete, because what is added
/// later would lie above the sentence.
pub fn drop_area<E: InteractiveElement + ParentElement + Styled + FluentBuilder>(
    surface: E,
    words: SharedString,
    drop: impl Fn(Vec<PathBuf>, &mut Window, &mut App) + 'static,
    cx: &App,
) -> E {
    let theme = cx.theme();
    surface
        .on_drop(move |paths: &ExternalPaths, window, cx| {
            drop(paths.paths().to_vec(), window, cx);
        })
        .child(wake_pointer())
        .child(
            div()
                .id("drop-hint")
                .test_support()
                .absolute()
                .inset_0()
                .p_3()
                // The corners of the page, which clips nothing.
                .rounded(rems(1.25))
                .bg(theme.background.opacity(0.86))
                .invisible()
                // Not by group: that style alone never notices the pointer.
                .drag_over::<ExternalPaths>(|style, _, _, _| style.visible())
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(rems(1.))
                        .border_2()
                        .border_dashed()
                        .border_color(theme.ring)
                        .child(
                            h_flex()
                                .px_5()
                                .py_3()
                                .rounded_full()
                                .bg(theme.popover)
                                .raised(cx)
                                .type_row()
                                .child(words)
                                .into_any_element(),
                        ),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("inupm-test-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("a place for test files");
        folder
    }

    #[test]
    fn only_files_with_something_in_them_are_attached() {
        let folder = folder("read");
        let (full, empty) = (folder.join("isi.txt"), folder.join("kosong.txt"));
        fs::write(&full, "halo").expect("written");
        fs::write(&empty, "").expect("written");
        let missing = folder.join("hilang.txt");
        let picked = read_all(&[full.clone(), empty, missing, folder.clone()]);
        assert_eq!(picked.files.len(), 1);
        assert_eq!(
            (&*picked.files[0].name, picked.files[0].size),
            ("isi.txt", 4)
        );
        let problems: Vec<_> = picked
            .problems
            .iter()
            .map(|(_, problem)| *problem)
            .collect();
        assert_eq!(
            problems,
            [
                FileProblem::Empty,
                FileProblem::Missing,
                FileProblem::Folder
            ]
        );
        fs::remove_dir_all(folder).expect("removed");
    }

    #[test]
    fn a_picture_is_known_by_its_first_bytes() {
        assert_eq!(format_of(b"GIF89a"), Some(ImageFormat::Gif));
        assert_eq!(format_of(b"RIFF1234WEBPVP8 "), Some(ImageFormat::Webp));
        assert_eq!(format_of(b"<?xml?><svg/>"), Some(ImageFormat::Svg));
        assert_eq!(format_of(b"halo"), None);
        assert_eq!(format_of(b""), None);
    }
}
