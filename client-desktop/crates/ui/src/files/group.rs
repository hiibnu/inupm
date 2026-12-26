//! The files of a message or a comment: pictures to look at, then a card for
//! everything else.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{ActiveTheme, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Attachment, FileId, FileKind, FilePlace, FileProblem, FileSource, Workspace};

use super::{
    FileCard, PictureView, Shown, file_tile, open_file, picture, picture::LARGEST, picture_size,
    problem_words, retry_picture,
};
use crate::{TypeScale, text};

/// A picture on its own. The height is known before the picture is, so nothing
/// moves once it is there.
const HEIGHT: f32 = 14.;
const WIDTH: f32 = 25.;
const LEAST_WIDTH: f32 = 9.;
/// One of several pictures.
const SQUARE: f32 = 8.5;

/// More than any camera makes.
const MOST_PIXELS: u64 = 120_000_000;

type OpenPicture = Rc<dyn Fn(FilePlace, FileId, &mut Window, &mut App)>;

/// Whether a file is shown as a picture and not as a card.
pub fn is_shown(file: &Attachment) -> bool {
    let is_picture = match file.source {
        // Someone else sent it, so its name proves nothing. A small file can
        // also hold a picture that fills the memory.
        FileSource::Server { picture } => picture
            .is_some_and(|(width, height)| u64::from(width) * u64::from(height) <= MOST_PIXELS),
        FileSource::Path(_) | FileSource::Bytes(_) => file.kind() == FileKind::Picture,
    };
    is_picture && file.size <= LARGEST
}

#[derive(IntoElement)]
pub struct FileGroup {
    workspace: Entity<Workspace>,
    place: FilePlace,
    files: Vec<Attachment>,
    on_picture: OpenPicture,
    is_quiet: bool,
}

impl FileGroup {
    /// `on_picture` shows a picture large. Other files open with the system.
    pub fn new(
        workspace: &Entity<Workspace>,
        place: FilePlace,
        files: &[Attachment],
        on_picture: impl Fn(FilePlace, FileId, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            workspace: workspace.clone(),
            place,
            files: files.to_vec(),
            on_picture: Rc::new(on_picture),
            is_quiet: false,
        }
    }

    /// Only to look at, without anything to press.
    pub fn quiet(mut self) -> Self {
        self.is_quiet = true;
        self
    }
}

impl RenderOnce for FileGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (place, workspace, is_quiet) = (self.place, self.workspace, self.is_quiet);
        let (pictures, others): (Vec<_>, Vec<_>) = self.files.into_iter().partition(is_shown);
        let is_single = pictures.len() == 1;
        let pictures: Vec<_> = pictures
            .into_iter()
            .map(|file| {
                let shown = picture(&file, window, cx);
                let is_missed = matches!(shown, Shown::Failed(FileProblem::Offline));
                let frame = frame(&file, &shown, is_single, window, cx);
                if is_quiet {
                    return frame.into_any_element();
                }
                let (open, id, ring) = (self.on_picture.clone(), file.id, cx.theme().ring);
                frame
                    .role(Role::Button)
                    .focusable()
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(|style| style.border_color(ring))
                    .on_click(move |_, window, cx| {
                        if is_missed {
                            retry_picture(id, cx);
                        } else {
                            open(place, id, window, cx);
                        }
                    })
                    .into_any_element()
            })
            .collect();
        v_flex()
            .w_full()
            .gap_2()
            .when(!pictures.is_empty(), |group| {
                group.child(h_flex().w_full().flex_wrap().gap_2().children(pictures))
            })
            .children(others.into_iter().map(|file| {
                let card = FileCard::new(&file);
                if is_quiet {
                    return card;
                }
                card.menu(&workspace, place)
                    .on_open(move |_, window, cx| open_file(&file, window, cx))
            }))
    }
}

/// Only the shape counts, so no side has to be exact.
fn narrow(side: u32) -> f32 {
    f32::from(u16::try_from(side).unwrap_or(u16::MAX))
}

fn frame(
    file: &Attachment,
    shown: &Shown,
    is_single: bool,
    window: &Window,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let id = file.id;
    let corner = rems(0.875);
    let mut width = if is_single { WIDTH } else { SQUARE };
    let ratio = match (shown, &file.source) {
        (Shown::Ready(image), _) => {
            let shape = picture_size(image);
            Some(shape.width / shape.height)
        }
        // Known before the picture is here, so that nothing moves.
        (_, FileSource::Server { picture }) => picture
            .filter(|(_, height)| *height > 0)
            .map(|(width, height)| narrow(width) / narrow(height)),
        _ => None,
    };
    if let Some(ratio) = ratio.filter(|_| is_single) {
        width = (HEIGHT * ratio).clamp(LEAST_WIDTH, WIDTH);
    }
    let theme = cx.theme();
    let (line, ground) = (theme.border, theme.muted);
    let inner = corner.to_pixels(window.rem_size()) - px(1.);
    let content = picture_body(file, shown, inner, !is_single, cx);
    div()
        .id(("picture", id.0))
        .test_support()
        .aria_label(match shown {
            Shown::Failed(problem) => failed_words(file, *problem),
            _ => SharedString::from(&file.name),
        })
        .flex_none()
        .w(rems(width))
        .max_w_full()
        .h(rems(if is_single { HEIGHT } else { SQUARE }))
        .rounded(corner)
        .border_1()
        .border_color(line)
        .bg(ground)
        .overflow_hidden()
        .child(content)
}

fn failed_words(file: &Attachment, problem: FileProblem) -> SharedString {
    match problem {
        FileProblem::TooLarge => text("files.too_large_to_show"),
        FileProblem::Offline => text("files.press_to_retry"),
        problem => problem_words(&file.name, problem),
    }
}

/// The picture, or why there is none.
pub fn picture_body(
    file: &Attachment,
    shown: &Shown,
    corner: Pixels,
    is_cut: bool,
    cx: &App,
) -> AnyElement {
    let words = match shown {
        Shown::Failed(problem) => failed_words(file, *problem),
        Shown::Ready(image) => {
            let view = PictureView::new(format!("picture-{}", file.id.0), image.clone());
            let view = view.corner(corner);
            return if is_cut { view.cut() } else { view }.into_any_element();
        }
        Shown::Loading => return div().size_full().into_any_element(),
    };
    v_flex()
        .size_full()
        .p_4()
        .gap_3()
        .items_center()
        .justify_center()
        .child(file_tile(FileKind::Picture, 2.5, cx))
        .child(
            div()
                .type_meta()
                .text_center()
                .line_clamp(3)
                .text_ellipsis()
                .text_color(cx.theme().muted_foreground)
                .child(words),
        )
        .into_any_element()
}

/// A small still picture of a file, or the tile for its kind. `size` is in rem.
#[derive(IntoElement)]
pub struct FileThumb {
    file: Attachment,
    size: f32,
}

impl FileThumb {
    pub fn new(file: &Attachment, size: f32) -> Self {
        Self {
            file: file.clone(),
            size,
        }
    }
}

impl RenderOnce for FileThumb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = is_shown(&self.file).then(|| picture(&self.file, window, cx));
        let Some(Shown::Ready(image)) = shown else {
            return file_tile(self.file.kind(), self.size, cx).into_any_element();
        };
        let corner = rems(self.size * 0.3);
        let theme = cx.theme();
        div()
            .flex_none()
            .size(rems(self.size))
            .rounded(corner)
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(
                PictureView::new(format!("thumb-{}", self.file.id.0), image)
                    .corner(corner.to_pixels(window.rem_size()) - px(1.))
                    .cut()
                    .still(),
            )
            .into_any_element()
    }
}
