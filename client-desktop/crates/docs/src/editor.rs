//! Writing a document. What is typed is kept by itself, a moment after the
//! last key and whenever the field is left.

use std::{ops::Range, sync::Arc, time::Duration};

use gpui_kit::{
    App, Context, Focusable, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, Redo, Textarea, Undo},
        v_flex,
    },
    div, relative, rems,
};
use inupm_chat::{Bold, BulletedList, Code, Format, Italic, NumberedList, Strikethrough};
use inupm_chat::{apply_format, format_button};
use inupm_domain::{
    DocId, Workspace,
    markup::{Bullet, list_prefix},
    merge::merge,
    page,
};
use inupm_ui::{TypeScale, text};

use crate::{
    Checklist, FinishEdit, Heading,
    page::{COLUMN, DocView},
};

/// Typing rests this long before it is kept, and this long before a server gets
/// it.
const REST: Duration = Duration::from_millis(700);
const SERVER_REST: Duration = Duration::from_secs(2);

/// What a line starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineMark {
    Heading,
    Check,
    Quote,
}

impl LineMark {
    fn mark(self) -> &'static str {
        match self {
            Self::Heading => "# ",
            Self::Check => "- [ ] ",
            Self::Quote => "> ",
        }
    }

    fn is_on(self, line: &str) -> bool {
        match self {
            Self::Heading => line.starts_with('#') && mark_length(line) > 0,
            Self::Check => list_prefix(line).is_some_and(|it| mark_length(line) > it.len),
            Self::Quote => line.starts_with('>'),
        }
    }
}

/// How much of a line is a mark of any kind, without what is indented.
fn mark_length(line: &str) -> usize {
    let marks = line.bytes().take_while(|byte| *byte == b'#').count();
    if (1..=3).contains(&marks) && line[marks..].starts_with(' ') {
        return marks + 1;
    }
    if let Some(rest) = line.strip_prefix('>') {
        return line.len() - rest.trim_start_matches(' ').len();
    }
    let Some(prefix) = list_prefix(line) else {
        return 0;
    };
    let rest = &line[prefix.len..];
    let has_box = ["[ ] ", "[x] ", "[X] "]
        .into_iter()
        .any(|it| rest.starts_with(it));
    prefix.len + if has_box { 4 } else { 0 }
}

/// Gives the selected lines a mark, or takes it away if all have it. Returns
/// the lines and what they become.
fn mark_lines(text: &str, selection: &Range<usize>, mark: LineMark) -> (Range<usize>, String) {
    let start = text[..selection.start].rfind('\n').map_or(0, |ix| ix + 1);
    let end = text[selection.end..].find('\n');
    let end = end.map_or(text.len(), |ix| selection.end + ix);
    let lines: Vec<_> = text[start..end].split('\n').collect();
    let is_single = lines.len() == 1;
    let is_free = |line: &str| is_single || !line.trim().is_empty();
    let has_all = lines
        .iter()
        .filter(|line| is_free(line))
        .all(|line| mark.is_on(line));
    let changed: Vec<_> = lines
        .iter()
        .map(|line| {
            // A step that is done stays done while others become steps.
            if !is_free(line) || (!has_all && mark.is_on(line)) {
                return (*line).to_owned();
            }
            let words = &line[mark_length(line)..];
            if has_all {
                words.to_owned()
            } else {
                format!("{}{words}", mark.mark())
            }
        })
        .collect();
    (start..end, changed.join("\n"))
}

/// What a new line after `before` starts with, or `None` if the list ends
/// there because its last entry is empty. `before` ends at the caret, which
/// stands on the new line.
fn continue_list(before: &str) -> Option<(Range<usize>, String)> {
    let line = before.rfind('\n')?;
    let previous = before[..line].rfind('\n').map_or(0, |ix| ix + 1);
    let entry = &before[previous..line];
    let prefix = list_prefix(entry)?;
    let length = mark_length(entry);
    if entry[length..].trim().is_empty() {
        return Some((previous..before.len(), String::new()));
    }
    let indent = &entry[..prefix.indent];
    let bullet = match prefix.bullet {
        Bullet::Number(number) => format!("{}. ", number + 1),
        Bullet::Dot => entry[prefix.indent..prefix.len].to_owned(),
    };
    let check = if length > prefix.len { "[ ] " } else { "" };
    Some((line + 1..before.len(), format!("{indent}{bullet}{check}")))
}

/// A title is kept without the spaces around it, also while someone is between
/// two of its words.
pub(crate) fn is_same_title(typed: &str, kept: &str) -> bool {
    typed.split_whitespace().eq(kept.split_whitespace())
}

impl DocView {
    /// Opens the fields, with the keyboard in the title of a new document.
    pub fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        self.viewing = None;
        self.is_editing = true;
        self.fill_fields(window, cx);
        let is_new = self.title.read(cx).value().is_empty();
        if is_new {
            self.title.update(cx, |field, cx| field.focus(window, cx));
        } else {
            let part = self.selected.and_then(|ix| self.parts(cx).get(ix).cloned());
            self.body.update(cx, |field, cx| {
                // Where the reader was, or the end.
                let end = field.value().len();
                let at = part.map_or(end, |part| part.source.end.min(end));
                field.set_selected_range(at..at, cx);
                field.focus(window, cx);
            });
        }
        cx.notify();
    }

    /// Keeps what was typed and shows it.
    pub fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_too_long(cx) {
            return;
        }
        self.save(cx);
        self.is_editing = false;
        self.reading.focus(window, cx);
        cx.notify();
    }

    /// Takes over what the document says now.
    pub(crate) fn fill_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(doc) = data.doc(self.id) else {
            return;
        };
        let now = (doc.title().clone(), doc.body().clone());
        self.known = now.clone();
        let (title, body) = now;
        // A field with the same text can still undo, and has to know then what
        // others changed.
        if !is_same_title(&self.title.read(cx).value(), &title) {
            (self.brought.0, self.undone.0) = Default::default();
            self.title.update(cx, |field, cx| {
                field.set_value(SharedString::from(title), window, cx);
            });
        }
        if *self.body.read(cx).value() != *body {
            (self.brought.1, self.undone.1) = Default::default();
            self.body.update(cx, |field, cx| {
                field.set_value(SharedString::from(body), window, cx);
            });
        }
    }

    /// Whether the fields say something that is not kept yet.
    pub(crate) fn is_changed(&self, cx: &App) -> bool {
        let (title, body) = &self.known;
        self.is_editing
            && (!is_same_title(&self.title.read(cx).value(), title)
                || *self.body.read(cx).value() != **body)
    }

    /// Whether a server would not take the text.
    pub(crate) fn is_too_long(&self, cx: &App) -> bool {
        self.is_editing
            && self.workspace.read(cx).is_on_server()
            && self.body.read(cx).value().chars().count() > page::DOC
    }

    /// Keeps what was typed. A text that is too long stays in the field, where
    /// it can still be made shorter.
    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        self.save = None;
        if self.is_changed(cx) && !self.is_too_long(cx) {
            self.keep_words(Workspace::write_doc, cx);
        }
    }

    /// The same for a document that nobody can change any more, or that leaves
    /// the screen. What a server does not take comes back as a notice.
    pub(crate) fn save_last_words(&mut self, cx: &mut Context<Self>) {
        self.save = None;
        if self.is_changed(cx) {
            self.keep_words(Workspace::write_last_words, cx);
        }
    }

    fn keep_words(
        &mut self,
        write: fn(&mut Workspace, DocId, &str, &str) -> bool,
        cx: &mut Context<Self>,
    ) {
        let (title, body) = (self.title.read(cx).value(), self.body.read(cx).value());
        let typed: (Arc<str>, Arc<str>) = ((&*title).into(), (&*body).into());
        let known = std::mem::replace(&mut self.known, typed);
        let id = self.id;
        self.workspace.update(cx, |data, cx| {
            let Some(doc) = data.doc(id) else {
                return;
            };
            // Others may have written since the fields agreed with the data.
            let title = merge(&known.0, &title, doc.title()).text;
            let merged = merge(&known.1, &body, doc.body()).text;
            let is_too_long = data.is_on_server() && merged.chars().count() > page::DOC;
            let body = if is_too_long { &*body } else { &merged };
            if write(data, id, &title, body) {
                cx.notify();
            }
        });
        cx.notify();
    }

    pub(crate) fn save_later(&mut self, window: &Window, cx: &mut Context<Self>) {
        let is_far = self.workspace.read(cx).is_on_server();
        let rest = if is_far { SERVER_REST } else { REST };
        self.save = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(rest).await;
            // An error means the document closed, which kept everything.
            _ = this.update_in(cx, Self::rest);
        }));
    }

    fn rest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            self.save_later(window, cx);
            return;
        }
        self.save(cx);
        self.take_in(window, cx);
    }

    pub(crate) fn follow_field(
        &mut self,
        is_title: bool,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change if self.is_changed(cx) => {
                self.save_later(window, cx);
                cx.notify();
            }
            InputEvent::Blur => self.save(cx),
            InputEvent::PressEnter { .. } if is_title => {
                self.body.update(cx, |field, cx| field.focus(window, cx));
            }
            InputEvent::PressEnter {
                secondary: false, ..
            } => self.continue_list(window, cx),
            _ => {}
        }
    }

    fn continue_list(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.body.update(cx, |field, cx| {
            let value = field.value();
            let caret = field.cursor().min(value.len());
            if let Some((range, text)) = continue_list(&value[..caret]) {
                field.set_selected_range(range, cx);
                field.replace(text, window, cx);
            }
        });
    }

    fn format(&self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        self.body.update(cx, |field, cx| {
            let change = apply_format(&field.value(), field.selected_range(), format);
            field.begin_undo_group();
            if field.value()[change.range.clone()] != change.text {
                field.set_selected_range(change.range, cx);
                field.replace(change.text, window, cx);
            }
            field.set_selected_range(change.selection, cx);
            field.end_undo_group();
            field.focus(window, cx);
        });
    }

    fn mark(&self, mark: LineMark, window: &mut Window, cx: &mut Context<Self>) {
        self.body.update(cx, |field, cx| {
            let (range, lines) = mark_lines(&field.value(), &field.selected_range(), mark);
            let end = range.start + lines.len();
            field.begin_undo_group();
            field.set_selected_range(range, cx);
            field.replace(lines, window, cx);
            field.set_selected_range(end..end, cx);
            field.end_undo_group();
            field.focus(window, cx);
        });
    }

    /// What makes a line something else.
    fn render_tools(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let button = |id, icon: AppIcon, label: &str, mark, cx: &Context<Self>| {
            Button::new(id)
                .ghost()
                .size(rems(2.25))
                .icon(icon)
                .accessibility_label(text(label))
                .tooltip(text(label))
                .on_click(cx.listener(move |this, _, window, cx| this.mark(mark, window, cx)))
        };
        h_flex()
            .flex_none()
            .gap_1()
            .pt_2()
            .pb_4()
            .child(button(
                "doc-heading",
                AppIcon::Heading,
                "doc.heading",
                LineMark::Heading,
                cx,
            ))
            .child(button(
                "doc-checklist",
                AppIcon::ListChecks,
                "doc.checklist",
                LineMark::Check,
                cx,
            ))
            .child(button(
                "doc-quote",
                AppIcon::Quote,
                "doc.quote",
                LineMark::Quote,
                cx,
            ))
            .child(format_button(self.body.focus_handle(cx)))
    }

    pub(crate) fn render_editor(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .id("doc-editor")
            .test_support()
            // The formats have the same keys as in a message.
            .key_context("Writing DocEditor")
            .size_full()
            .items_center()
            .capture_action(cx.listener(|this, _: &Undo, window, cx| this.undo(window, cx)))
            .capture_action(cx.listener(|this, _: &Redo, window, cx| this.redo(window, cx)))
            .on_action(cx.listener(|this, _: &FinishEdit, window, cx| this.finish(window, cx)))
            .on_action(cx.listener(|this, _: &Heading, window, cx| {
                this.mark(LineMark::Heading, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Checklist, window, cx| {
                this.mark(LineMark::Check, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Bold, window, cx| {
                this.format(Format::Bold, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Italic, window, cx| {
                this.format(Format::Italic, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Strikethrough, window, cx| {
                this.format(Format::Struck, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Code, window, cx| {
                this.format(Format::Code, window, cx);
            }))
            .on_action(cx.listener(|this, _: &BulletedList, window, cx| {
                this.format(Format::Bullets, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NumberedList, window, cx| {
                this.format(Format::Numbers, window, cx);
            }))
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(COLUMN))
                    .h_full()
                    .px_6()
                    .pt_6()
                    .child(
                        div().flex_none().child(
                            Input::new(&self.title)
                                .appearance(false)
                                .bordered(false)
                                .h(rems(2.75))
                                // Level with the text below, which has its own inset.
                                .px_2()
                                .type_title()
                                .aria_label(text("doc.title_hint")),
                        ),
                    )
                    .child(
                        div().flex_1().min_h_0().pt_1().child(
                            Textarea::new(&self.body)
                                .appearance(false)
                                .bordered(false)
                                .h(relative(1.))
                                .px_0()
                                .type_message()
                                .aria_label(text("doc.body")),
                        ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(self.render_tools(cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_line_goes_on_with_the_list() {
        let next = |before: &str| {
            continue_list(before).map(|(range, text)| format!("{}{text}", &before[..range.start]))
        };
        assert_eq!(next("- satu\n").as_deref(), Some("- satu\n- "));
        assert_eq!(next("a\n1. satu\n").as_deref(), Some("a\n1. satu\n2. "));
        assert_eq!(
            next("  - [x] satu\n  ").as_deref(),
            Some("  - [x] satu\n  - [ ] ")
        );
        // An empty entry ends the list.
        assert_eq!(next("- satu\n- \n").as_deref(), Some("- satu\n"));
        assert_eq!(next("- [ ] \n").as_deref(), Some(""));
        assert_eq!(next("satu\n"), None);
        assert_eq!(next("satu"), None);
    }

    #[test]
    fn a_mark_comes_and_goes() {
        let marked = |text: &str, mark| mark_lines(text, &(0..text.len()), mark).1;
        assert_eq!(marked("satu", LineMark::Heading), "# satu");
        assert_eq!(marked("# satu", LineMark::Heading), "satu");
        assert_eq!(
            marked("- satu\n\n2. dua", LineMark::Check),
            "- [ ] satu\n\n- [ ] dua"
        );
        assert_eq!(marked("- [x] satu", LineMark::Quote), "> satu");
        assert_eq!(marked("", LineMark::Check), "- [ ] ");
        assert_eq!(marked("- [ ] satu", LineMark::Check), "satu");
        assert_eq!(marked("- [x] satu", LineMark::Check), "satu");
        assert_eq!(
            marked("- [x] satu\ndua", LineMark::Check),
            "- [x] satu\n- [ ] dua"
        );
        assert_eq!(marked("#rilis", LineMark::Heading), "# #rilis");
        let (range, lines) = mark_lines("satu\ndua\ntiga", &(6..6), LineMark::Quote);
        assert_eq!((range, &*lines), (5..8, "> dua"));
    }
}
