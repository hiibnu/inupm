//! What a document said before, and bringing it back.

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{ActiveTheme, WindowExt, button::Button, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Doc, DocVersion, DocVersionId, Moment};
use inupm_ui::{
    PersonToken, TokenSize, TypeScale, date_label, moment_label, more_button, notice,
    rest_to_come_line, text, text_with, text_with_all, undo_button,
};

use crate::page::DocView;

/// Identifies the notification that offers undo.
struct Restored;

/// Such as "kemarin 14.05", for the middle of a sentence.
fn time_label(at: Moment, now: Moment) -> String {
    let day = date_label(at, now);
    let is_near = at.day() == now.day() || at.day() + 1 == now.day();
    let day = if is_near {
        day.to_lowercase()
    } else {
        day.to_string()
    };
    format!("{day} {}", moment_label(at))
}

fn capital(words: &str) -> SharedString {
    let mut letters = words.chars();
    let first = letters.next().map(char::to_uppercase);
    let first = first.into_iter().flatten();
    first.chain(letters).collect::<String>().into()
}

impl DocView {
    fn view_version(&mut self, id: DocVersionId, cx: &mut Context<Self>) {
        let is_now = self.doc(cx).is_some_and(|doc| doc.now().id == id);
        self.viewing = (!is_now).then_some(id);
        self.selected = None;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((version, at)) = self
            .viewing
            .and_then(|id| Some((id, self.doc(cx)?.version(id)?.at)))
        else {
            return;
        };
        let when = time_label(at, self.workspace.read(cx).now());
        let doc = self.id;
        let made = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.restore_version(doc, version)
        });
        self.viewing = None;
        self.reading.focus(window, cx);
        cx.notify();
        let Some(made) = made else {
            return;
        };
        let workspace = self.workspace.clone();
        let undo = notice(move || text_with("doc.restored", "when", &when))
            .id1::<Restored>(("doc-restored", made.0))
            .action(undo_button("undo-restore-doc", move |_, cx| {
                workspace.update(cx, |data, cx| {
                    if data.undo_restore(doc, made) {
                        cx.notify();
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    // Drawing

    /// Says that the text is an older one, and what can be done about it.
    pub(crate) fn render_viewing(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        let version = self.doc(cx)?.version(self.viewing?)?;
        let by = data.member(version.by).map_or("", |by| by.first_name());
        let when = time_label(version.at, data.now());
        let words = text_with_all("doc.viewing", &[("when", &when), ("name", by)]);
        let theme = cx.theme();
        let can_write = self.can_write(cx);
        Some(
            h_flex()
                .id("doc-viewing")
                .test_support()
                .role(Role::Status)
                .aria_label(words.clone())
                .flex_none()
                .flex_wrap()
                .mx_4()
                .mt_4()
                .pl_4()
                .pr_2()
                .py_2()
                .gap_2()
                .rounded(rems(0.875))
                .bg(theme.muted)
                .child(div().flex_1().min_w(rems(12.)).type_row().child(words))
                .child(
                    Button::new("back-to-now")
                        .outline()
                        .border_color(theme.border)
                        .label(text("doc.back_to_now"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.viewing = None;
                            this.reading.focus(window, cx);
                            cx.notify();
                        })),
                )
                .when(can_write, |bar| {
                    bar.child(
                        Button::new("restore-version")
                            .outline()
                            .border_color(theme.border)
                            .label(text("doc.restore"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.restore(window, cx);
                            })),
                    )
                }),
        )
    }

    pub(crate) fn render_history(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let doc = self.doc(cx);
        let versions = doc.into_iter().flat_map(Doc::versions);
        let rows: Vec<_> = versions
            .enumerate()
            .map(|(ix, version)| self.render_version(version, ix == 0, cx))
            .collect();
        let data = self.workspace.read(cx);
        let past = data.past_versions(self.id);
        // Whatever is number one has nothing before it.
        let is_first = doc.is_some_and(|doc| doc.now().id == DocVersionId(1));
        let is_to_come = data.is_on_server() && past.is_none() && !is_first;
        let to_come = is_to_come.then(|| rest_to_come_line(data, cx));
        let more = past.filter(|past| !past.is_whole && !is_first).map(|past| {
            more_button(
                "more-versions",
                text("history.load_more"),
                past.is_loading,
                data,
            )
            .border_color(cx.theme().border)
            .on_click(cx.listener(|this, _, _, cx| {
                let id = this.id;
                this.workspace.update(cx, |data, cx| {
                    if data.load_more_versions(id) {
                        cx.notify();
                    }
                });
            }))
        });
        v_flex()
            .size_full()
            .key_context("DocSide")
            .child(Self::render_side_title(text("doc.history"), cx))
            .child(
                v_flex()
                    .id("doc-versions")
                    .test_support()
                    .role(Role::ListBox)
                    .aria_label(text("doc.history"))
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .pb_4()
                    .overflow_y_scroll()
                    .track_scroll(&self.history_scroll)
                    .children(rows)
                    .children(to_come.map(|line| div().px_3().py_2().child(line)))
                    .children(more.map(|more| h_flex().px_3().pt_2().child(more))),
            )
    }

    fn render_version(&self, version: &DocVersion, is_now: bool, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = version.id;
        let is_shown = self.viewing.map_or(is_now, |viewing| viewing == id);
        let by = data.member(version.by);
        let name = by.map_or("", |by| by.first_name());
        let when = capital(&time_label(version.at, data.now()));
        let detail = match (is_now, version.restored) {
            (_, Some(from)) => {
                let from = time_label(from, data.now());
                text_with("doc.restored_from", "when", &from)
            }
            (true, None) => text("doc.now"),
            (false, None) => SharedString::default(),
        };
        let spoken = text_with_all("doc.version", &[("when", &when), ("name", name)]);
        let theme = cx.theme();
        let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
        let detail = (!detail.is_empty()).then_some(detail);
        h_flex()
            .id(("doc-version", id.0))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(spoken)
            .aria_selected(is_shown)
            .focusable()
            .tab_index(0)
            .flex_none()
            .w_full()
            .items_start()
            .px_3()
            .py_2p5()
            .gap_3()
            .rounded(rems(0.75))
            .border_1()
            .border_color(theme.transparent)
            .cursor_pointer()
            .map(|row| {
                if is_shown {
                    row.bg(theme.list_active)
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
            .focus_visible(|style| style.border_color(ring))
            .on_click(cx.listener(move |this, _, _, cx| this.view_version(id, cx)))
            .children(by.map(|by| PersonToken::new(by).size(TokenSize::Medium)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .type_row()
                            .tabular()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(when),
                    )
                    .child(div().type_meta().text_color(muted).child(name.to_owned()))
                    .children(
                        detail.map(|detail| div().type_meta().text_color(muted).child(detail)),
                    ),
            )
            .into_any_element()
    }
}
