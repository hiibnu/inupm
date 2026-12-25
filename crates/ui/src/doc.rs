//! Documents wherever they are listed.

use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Doc, DocHome, Query, Workspace, page::page_text};

use crate::{IconTile, TypeScale, app_tokens, found_text, text, text_with_all, when_label};

/// Every row has one height, so any number of them scrolls at the same cost.
pub const DOC_ROW: f32 = 4.75;

/// What a document is called. While someone writes the first words it may have
/// no title.
pub fn doc_title(title: &str) -> SharedString {
    if title.is_empty() {
        text("doc.untitled")
    } else {
        title.to_owned().into()
    }
}

/// The channel or the project that a document belongs to.
pub fn doc_home_label(home: DocHome, data: &Workspace) -> SharedString {
    match home {
        DocHome::Channel(chat) => {
            let chat = data.conversation(chat);
            chat.map_or_default(|chat| chat.title().into())
        }
        DocHome::Project(project) => {
            let project = data.project(project);
            project.map_or_default(|project| (&project.name).into())
        }
    }
}

/// Who changed a document last, and when.
pub fn doc_changed_label(doc: &Doc, data: &Workspace) -> SharedString {
    let now = doc.now();
    let by = data.member(now.by).map_or("", |by| by.first_name());
    let when = when_label(now.at, data.now());
    text_with_all("doc.changed", &[("name", by), ("when", &when)])
}

pub fn doc_label(doc: &Doc, data: &Workspace) -> SharedString {
    let title = doc_title(doc.title());
    let home = doc_home_label(doc.home, data);
    format!("{title}, {home}, {}", doc_changed_label(doc, data)).into()
}

/// A document in a list. The caller adds what a click does, and buttons at the
/// end. `has_home` says where it belongs.
pub fn doc_row(
    doc: &Doc,
    query: &Query,
    is_selected: bool,
    has_home: bool,
    data: &Workspace,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let theme = cx.theme();
    let (muted, hover) = (theme.muted_foreground, theme.list_hover);
    let mut detail = doc_changed_label(doc, data).to_string();
    if has_home {
        detail = format!("{} · {detail}", doc_home_label(doc.home, data));
    }
    let body = page_text(doc.body());
    let excerpt = if query.is_blank() {
        // The first line that is more than a heading says the most.
        let first = body.lines().find(|line| line.contains(' '));
        first.or(body.lines().next()).unwrap_or_default().to_owned()
    } else {
        query.excerpt(&body)
    };
    h_flex()
        .id(("doc-row", doc.id.0))
        .test_support()
        .role(Role::ListBoxOption)
        .aria_label(doc_label(doc, data))
        .aria_selected(is_selected)
        .w_full()
        .h(rems(DOC_ROW))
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
        .child(IconTile::new(
            Icon::new(AppIcon::NotebookText),
            app_tokens(cx).pastel(3),
            2.75,
        ))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .type_row()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(found_text(doc_title(doc.title()), query, cx)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .max_w(rems(20.))
                                .type_meta()
                                .tabular()
                                .truncate()
                                .text_color(muted)
                                .child(detail),
                        ),
                )
                .child(
                    div()
                        .type_row()
                        .truncate()
                        .text_color(muted)
                        .child(found_text(excerpt, query, cx)),
                ),
        )
}
