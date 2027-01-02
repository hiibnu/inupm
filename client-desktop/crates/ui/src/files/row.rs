//! A file in a list, with who added it, when, and where.

use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    component::{ActiveTheme, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{FilePlace, FoundFile, Query, Workspace};

use super::{FileThumb, size_label};
use crate::{TypeScale, found_text, text_with, when_label};

/// Every row has one height, so any number of them scrolls at the same cost.
pub const FILE_ROW: f32 = 4.25;

/// The conversation or the task that a file is in.
pub fn file_place_label(place: FilePlace, data: &Workspace) -> SharedString {
    match place {
        FilePlace::Message(path) => {
            let chat = data.conversation(path.chat);
            let title = chat.map_or_default(|chat| SharedString::from(chat.title()));
            match path.parent {
                Some(_) => text_with("search.in_thread", "place", &title),
                None => title,
            }
        }
        FilePlace::Task(task) | FilePlace::Comment(task, _) => data
            .task(task)
            .map_or_default(|task| format!("{} {}", task.key, task.title).into()),
        FilePlace::Approval(approval) => data
            .approval(approval)
            .map_or_default(|approval| SharedString::from(&approval.title)),
        FilePlace::Draft(_) => SharedString::default(),
    }
}

/// What a reader hears of a row.
pub fn file_label(found: &FoundFile, data: &Workspace) -> SharedString {
    let by = data.member(found.by).map_or("", |member| &member.name);
    let place = file_place_label(found.place, data);
    let when = when_label(found.at, data.now());
    let size = size_label(found.file.size);
    format!("{}, {size}, {by}, {when}, {place}", found.file.name).into()
}

/// The caller adds what a click does, and buttons at the end. `has_place` says
/// where the file is, in a list from several places.
pub fn file_row(
    found: &FoundFile,
    query: &Query,
    is_selected: bool,
    has_place: bool,
    data: &Workspace,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let theme = cx.theme();
    let (muted, hover) = (theme.muted_foreground, theme.list_hover);
    let by = data
        .member(found.by)
        .map_or("", |member| member.first_name());
    let mut detail = format!(
        "{} · {by} · {}",
        size_label(found.file.size),
        when_label(found.at, data.now())
    );
    if has_place {
        detail = format!("{detail} · {}", file_place_label(found.place, data));
    }
    h_flex()
        .id(("file-row", found.file.id.0))
        .test_support()
        .role(Role::ListBoxOption)
        .aria_label(file_label(found, data))
        .aria_selected(is_selected)
        .w_full()
        .h(rems(FILE_ROW))
        .px_3()
        .gap_3()
        .rounded(rems(0.75))
        .cursor_pointer()
        .map(|row| {
            if is_selected {
                row.bg(theme.list_active)
            } else {
                row.hover(|style| style.bg(hover))
            }
        })
        .child(FileThumb::new(found.file, 2.75))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .type_row()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(found_text(&found.file.name, query, cx)),
                )
                .child(
                    div()
                        .type_meta()
                        .tabular()
                        .truncate()
                        .text_color(muted)
                        .child(detail),
                ),
        )
}
