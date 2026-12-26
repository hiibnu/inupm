//! How a file looks where only its name matters.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Attachment, FileId, FileKind, FilePlace, Workspace};

use super::{
    copy_picture, download_file, is_shown, open_file, remove_file, reveal_file,
    server::is_on_server,
};
use crate::{Elevation, IconTile, TypeScale, app_tokens, decimal_mark, text};

/// Such as "1,2 MB".
pub fn size_label(bytes: u64) -> SharedString {
    const UNITS: [&str; 3] = ["KB", "MB", "GB"];
    if bytes < 1000 {
        return format!("{bytes} B").into();
    }
    let mut tenths = bytes.saturating_mul(10) / 1000;
    let mut unit = 0;
    while tenths >= 10_000 && unit + 1 < UNITS.len() {
        tenths /= 1000;
        unit += 1;
    }
    let (whole, rest) = (tenths / 10, tenths % 10);
    let unit = UNITS[unit];
    if whole >= 100 || rest == 0 {
        format!("{whole} {unit}").into()
    } else {
        format!("{whole}{}{rest} {unit}", decimal_mark()).into()
    }
}

pub fn file_kind_label(kind: FileKind) -> SharedString {
    text(match kind {
        FileKind::Picture => "files.kind_picture",
        FileKind::Document => "files.kind_document",
        FileKind::Sheet => "files.kind_sheet",
        FileKind::Slides => "files.kind_slides",
        FileKind::Media => "files.kind_media",
        FileKind::Archive => "files.kind_archive",
        FileKind::Other => "files.kind_other",
    })
}

/// A tile that says what kind of file it is. `size` is in rem.
pub fn file_tile(kind: FileKind, size: f32, cx: &App) -> IconTile {
    let (icon, colour) = match kind {
        FileKind::Picture => (AppIcon::Image, 4),
        FileKind::Document => (AppIcon::FileText, 1),
        FileKind::Sheet => (AppIcon::FileSpreadsheet, 2),
        FileKind::Slides => (AppIcon::Presentation, 3),
        FileKind::Media => (AppIcon::FilePlay, 5),
        FileKind::Archive => (AppIcon::FileArchive, 0),
        FileKind::Other => (AppIcon::File, 0),
    };
    IconTile::new(Icon::new(icon), app_tokens(cx).pastel(colour), size)
}

/// What can be done with a file wherever it is shown.
pub fn file_menu(
    menu: PopupMenu,
    workspace: &Entity<Workspace>,
    place: FilePlace,
    file: &Attachment,
    cx: &App,
) -> PopupMenu {
    let item = |label: &str, run: fn(&Attachment, &mut Window, &mut App)| {
        let file = file.clone();
        PopupMenuItem::new(text(label)).on_click(move |_, window, cx| run(&file, window, cx))
    };
    let can_remove = workspace.read(cx).can_remove_file(place, file.id);
    let (workspace, gone) = (workspace.clone(), file.clone());
    let is_away = is_on_server(file);
    menu.when(is_away, |menu| {
        menu.item(item("files.download", download_file))
    })
    .when(!is_away, |menu| {
        menu.item(item("files.open", open_file))
            .item(item("files.reveal", reveal_file))
    })
    .when(is_shown(file), |menu| {
        menu.item(item("files.copy", copy_picture))
    })
    .when(can_remove, |menu| {
        menu.separator()
            .item(
                PopupMenuItem::new(text("files.remove")).on_click(move |_, window, cx| {
                    remove_file(&workspace, place, &gone, window, cx);
                }),
            )
    })
}

type OpenHandler = Rc<dyn Fn(FileId, &mut Window, &mut App)>;

/// A file as a small raised card: what kind it is, its name, and its size.
#[derive(IntoElement)]
pub struct FileCard {
    file: Attachment,
    /// Says more than the size, for example who added it.
    detail: Option<SharedString>,
    menu: Option<(Entity<Workspace>, FilePlace)>,
    on_open: Option<OpenHandler>,
    preview: Option<AnyElement>,
}

impl FileCard {
    pub fn new(file: &Attachment) -> Self {
        Self {
            file: file.clone(),
            detail: None,
            menu: None,
            on_open: None,
            preview: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Stands in front instead of the tile for its kind.
    pub fn preview(mut self, preview: impl IntoElement) -> Self {
        self.preview = Some(preview.into_any_element());
        self
    }

    /// Adds a button with everything that can be done with the file.
    pub fn menu(mut self, workspace: &Entity<Workspace>, place: FilePlace) -> Self {
        self.menu = Some((workspace.clone(), place));
        self
    }

    pub fn on_open(mut self, open: impl Fn(FileId, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(open));
        self
    }
}

impl RenderOnce for FileCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
        let id = self.file.id;
        let size = size_label(self.file.size);
        let detail = match self.detail {
            Some(detail) => format!("{size} · {detail}").into(),
            None => size,
        };
        let name = SharedString::from(&self.file.name);
        let label = format!("{name}, {detail}");
        let menu = self.menu.map(|(workspace, place)| {
            let file = self.file.clone();
            div()
                .flex_none()
                // The card behind it opens the file.
                .occlude()
                .child(
                    Button::new(("file-menu", id.0))
                        .ghost()
                        .icon(IconName::Ellipsis)
                        .text_color(muted)
                        .accessibility_label(text("files.more"))
                        .tooltip(text("files.more"))
                        .dropdown_menu(move |menu, _, cx| {
                            file_menu(menu, &workspace, place, &file, cx)
                        }),
                )
        });
        let front = self
            .preview
            .unwrap_or_else(|| file_tile(self.file.kind(), 2.5, cx).into_any_element());
        let words = h_flex().flex_1().min_w_0().gap_3().child(front).child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .type_row()
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(name),
                )
                .child(
                    div()
                        .pt(rems(0.0625))
                        .type_meta()
                        .tabular()
                        .truncate()
                        .text_color(muted)
                        .child(detail),
                ),
        );
        h_flex()
            .w_full()
            .max_w(rems(24.))
            .relative()
            .rounded(rems(1.))
            .bg(theme.popover)
            .raised(cx)
            .child(match self.on_open {
                None => words.p(rems(0.625)).into_any_element(),
                Some(open) => words
                    .id(("file", id.0))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(label)
                    .focusable()
                    .tab_index(0)
                    .cursor_pointer()
                    .p(rems(0.625))
                    .when(menu.is_some(), Styled::pr_12)
                    .rounded(rems(1.))
                    .border_1()
                    .border_color(theme.border)
                    .hover(|style| style.bg(hover))
                    .focus_visible(|style| style.border_color(ring))
                    .on_click(move |_, window, cx| open(id, window, cx))
                    .into_any_element(),
            })
            .children(menu.map(|menu| div().absolute().right_2().child(menu)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        let label = |bytes| size_label(bytes).replace(',', ".");
        assert_eq!(label(0), "0 B");
        assert_eq!(label(999), "999 B");
        assert_eq!(label(1000), "1 KB");
        assert_eq!(label(1240), "1.2 KB");
        assert_eq!(label(345_678), "345 KB");
        assert_eq!(label(999_999), "999 KB");
        assert_eq!(label(1_000_000), "1 MB");
        assert_eq!(label(2_540_000_000), "2.5 GB");
    }
}
