//! Reading a document: one line after the other, each of which can be picked
//! to act on it.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, HighlightStyle, InteractiveElement, InteractiveText,
    IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, StrikethroughStyle,
    Styled, StyledText, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    combine_highlights,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_chat::{look_style, mention_style};
use inupm_domain::{
    DocVersionId, MemberId, Mentioned, TaskId, TaskStatus, Workspace,
    markup::{Bullet, Look},
    page::{Part, PartKind, toggle_check},
};
use inupm_ui::{
    AvatarStack, PersonToken, TokenSize, Tools, TypeScale, doc_title, full_date_label, text,
    text_count, text_with,
};

use crate::{
    CommentPart, EditDoc, MakeTask, NextPart, OpenLink, PARTS_CONTEXT, PreviousPart, ShareDoc,
    ShowComments, ShowHistory, ToggleCheck,
    comments::About,
    page::{COLUMN, DocEvent, DocView, Side, numbers},
};

/// Where something in the text leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    Task(TaskId),
    Person(MemberId),
}

/// A line as it is shown: keys of tasks come with their titles.
struct Line {
    text: String,
    looks: Vec<(Range<usize>, Look)>,
    links: Vec<(Range<usize>, Link)>,
    /// Teams and everyone, who have no page of their own.
    called: Vec<Range<usize>>,
}

impl Line {
    fn new(part: &Part, data: &Workspace) -> Self {
        /// Longer titles would drown the sentence around them.
        const TITLE: usize = 44;
        if part.kind == PartKind::Code {
            return Self {
                text: part.text.clone(),
                looks: Vec::new(),
                links: Vec::new(),
                called: Vec::new(),
            };
        }
        let is_code = |range: &Range<usize>| {
            let mut looks = part.looks.iter();
            looks.any(|(it, look)| {
                *look == Look::Code && it.start < range.end && range.start < it.end
            })
        };
        let mut text = String::with_capacity(part.text.len());
        let (mut links, mut called) = (Vec::new(), Vec::new());
        // Where the old text was cut, and how much longer it became there.
        let mut grown: Vec<(usize, usize)> = Vec::new();
        let mut from = 0;
        for (range, id) in data.task_keys(&part.text) {
            let Some(task) = data.task(id).filter(|_| !is_code(&range)) else {
                continue;
            };
            text.push_str(&part.text[from..range.start]);
            let start = text.len();
            let mut title: String = task.title.chars().take(TITLE).collect();
            if title.len() < task.title.len() {
                title = format!("{}…", title.trim_end());
            }
            // The spaces keep the letters off the edge of the chip.
            for piece in ["\u{a0}", &task.key, " ", &title, "\u{a0}"] {
                text.push_str(piece);
            }
            links.push((start..text.len(), Link::Task(id)));
            grown.push((range.end, text.len() - start - range.len()));
            from = range.end;
        }
        text.push_str(&part.text[from..]);
        let place = |at: usize| {
            let before = grown.iter().take_while(|(end, _)| *end <= at);
            at + before.map(|(_, more)| more).sum::<usize>()
        };
        let looks = part.looks.iter();
        let looks = looks.map(|(range, look)| (place(range.start)..place(range.end), *look));
        let looks: Vec<_> = looks.collect();
        for (range, mention) in data.mentions(&part.text) {
            if is_code(&range) {
                continue;
            }
            let range = place(range.start)..place(range.end);
            match mention {
                Mentioned::Member(person) => links.push((range, Link::Person(person))),
                _ => called.push(range),
            }
        }
        links.sort_by_key(|(range, _)| range.start);
        Self {
            text,
            looks,
            links,
            called,
        }
    }
}

/// What an entry in the menu of a line does.
type PartAction = Box<dyn Fn(&mut DocView, &mut Window, &mut Context<DocView>)>;

impl DocView {
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.parts(cx).len();
        let next = match (self.selected, forward) {
            (Some(ix), true) => (ix + 1).min(count.saturating_sub(1)),
            (Some(ix), false) => ix.saturating_sub(1),
            (None, _) => 0,
        };
        if next < count {
            self.select(next, cx);
        }
    }

    pub(crate) fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = Some(ix);
        // The title is the first child.
        self.scroll.scroll_to_item(ix + 1);
        cx.notify();
    }

    fn toggle_check(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.viewing.is_some() || !self.can_write(cx) {
            return;
        }
        let Some((doc, part)) = self.doc(cx).zip(self.parts(cx).get(ix).cloned()) else {
            return;
        };
        let Some(body) = toggle_check(doc.body(), &part) else {
            return;
        };
        let (id, title) = (self.id, doc.title().clone());
        self.selected = Some(ix);
        self.workspace.update(cx, |data, cx| {
            data.write_doc(id, &title, &body);
            cx.notify();
        });
    }

    pub(crate) fn comment_on(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.viewing.is_none() && self.can_comment(cx) {
            self.selected = Some(ix);
            self.set_about(About::Part(ix), window, cx);
            self.show_side(Some(Side::Comments), window, cx);
        }
    }

    fn make_task(&mut self, ix: usize, cx: &mut Context<Self>) {
        let parts = self.parts(cx);
        let is_text = parts
            .get(ix)
            .is_some_and(|part| part.kind != PartKind::Code);
        if is_text && self.viewing.is_none() && self.can_write(cx) {
            self.selected = Some(ix);
            cx.emit(DocEvent::MakeTask(self.id, ix));
        }
    }

    fn open_link(link: Link, cx: &mut Context<Self>) {
        cx.emit(match link {
            Link::Task(id) => DocEvent::OpenTask(id),
            Link::Person(id) => DocEvent::OpenPerson(id),
        });
    }

    /// Shows what was said about a line.
    fn show_said(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(ix);
        let doc = self.doc(cx);
        let said = doc.and_then(|doc| {
            let mut open = doc.open_comments();
            open.find(|it| it.passage.as_ref().is_some_and(|it| it.part == Some(ix)))
        });
        let said = said.map(|comment| comment.id);
        self.show_side(Some(Side::Comments), window, cx);
        self.pointed = said;
        self.scroll_to_pointed(cx);
    }

    // Drawing

    pub(crate) fn render_reading(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let parts = self.parts(cx);
        let count = parts.len();
        let rows: Vec<_> = parts
            .iter()
            .zip(numbers(&parts))
            .enumerate()
            .map(|(ix, (part, number))| {
                let follows = ix.checked_sub(1).map(|ix| parts[ix].kind);
                let row = self.render_part(ix, part, follows, cx);
                row.child(self.marks.note(number, &self.scroll))
                    .into_any_element()
            })
            .collect();
        let empty = (count == 0).then(|| self.render_blank(cx));
        let banner = self.render_viewing(cx);
        let page = div()
            .id("doc-lines")
            .test_support()
            .key_context(PARTS_CONTEXT)
            .track_focus(&self.reading)
            .role(Role::ListBox)
            .aria_label(text("doc.body"))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        v_flex().size_full().children(banner).child(
            Self::listen(page, cx)
                .child(self.render_top(cx))
                .children(rows)
                .children(empty)
                .child(div().h_12()),
        )
    }

    fn listen<E: InteractiveElement>(page: E, cx: &mut Context<Self>) -> E {
        page.on_action(cx.listener(|this, _: &NextPart, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPart, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleCheck, _, cx| {
                if let Some(ix) = this.selected {
                    this.toggle_check(ix, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &CommentPart, window, cx| match this.selected {
                    Some(ix) => this.comment_on(ix, window, cx),
                    None => this.show_side(Some(Side::Comments), window, cx),
                }),
            )
            .on_action(cx.listener(|this, _: &MakeTask, _, cx| {
                if let Some(ix) = this.selected {
                    this.make_task(ix, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenLink, _, cx| {
                let data = this.workspace.read(cx);
                let parts = this.parts(cx);
                let part = this.selected.and_then(|ix| parts.get(ix));
                let link = part.and_then(|part| Some(Line::new(part, data).links.first()?.1));
                if let Some(link) = link {
                    Self::open_link(link, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &EditDoc, window, cx| this.edit(window, cx)))
            .on_action(cx.listener(|this, _: &ShareDoc, _, cx| {
                if this.can_share(cx) {
                    cx.emit(DocEvent::Share(this.id));
                }
            }))
            .on_action(cx.listener(|this, _: &ShowHistory, window, cx| {
                this.show_side(Some(Side::History), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowComments, window, cx| {
                this.show_side(Some(Side::Comments), window, cx);
            }))
    }

    /// The title in full, and who wrote it.
    fn render_top(&self, cx: &App) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let doc = self.doc(cx);
        let version = doc.and_then(|doc| doc.version(self.viewing?));
        let title = version.map_or_else(
            || doc.map_or_default(|doc| doc_title(doc.title())),
            |version| doc_title(&version.title),
        );
        let theme = cx.theme();
        let byline = doc.map(|doc| {
            let writers = Self::writers(doc);
            let faces = writers.iter().filter_map(|id| data.member(*id));
            let faces = faces.map(|member| PersonToken::new(member).size(TokenSize::Small));
            let author = data.member(doc.author).map_or("", |it| it.first_name());
            // The first version may still be on the server alone.
            let first = doc.versions().last();
            let first = first.filter(|it| !data.is_on_server() || it.id == DocVersionId(1));
            let since = first.map(|first| full_date_label(first.from));
            h_flex()
                .gap_2()
                .pt_2()
                .type_meta()
                .text_color(theme.muted_foreground)
                .child(AvatarStack::new(
                    faces.take(4).collect(),
                    0,
                    theme.background,
                ))
                .child(
                    [Some(text_with("doc.written_by", "name", author)), since]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" · "),
                )
        });
        column().pt_8().pb_4().child(
            div()
                .px(rems(1.5))
                .child(div().type_title().child(title))
                .children(byline),
        )
    }

    fn render_blank(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let can_write = self.viewing.is_none() && self.can_write(cx);
        column().child(
            v_flex()
                .px(rems(1.5))
                .items_start()
                .gap_4()
                .type_message()
                .text_color(cx.theme().muted_foreground)
                .child(text("doc.empty"))
                .when(can_write, |empty| {
                    empty.child(
                        Button::new("start-doc")
                            .outline()
                            .border_color(cx.theme().border)
                            .label(text("doc.start"))
                            .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx))),
                    )
                }),
        )
    }

    fn render_part(
        &self,
        ix: usize,
        part: &Part,
        follows: Option<PartKind>,
        cx: &mut Context<Self>,
    ) -> Div {
        let data = self.workspace.read(cx);
        let line = Line::new(part, data);
        let is_selected = self.selected == Some(ix);
        let can_act = self.viewing.is_none() && self.can_comment(cx);
        let said = self.doc(cx).map_or(0, |doc| {
            let open = doc.open_comments();
            open.filter(|it| it.passage.as_ref().is_some_and(|it| it.part == Some(ix)))
                .count()
        });
        let said = if self.viewing.is_some() { 0 } else { said };
        let group = SharedString::from(format!("doc-part-{ix}"));
        let theme = cx.theme();
        let (selection, hover) = (theme.list_active, theme.list_hover);
        let spoken = SharedString::from(&line.text);
        let menu = self.part_menu(ix, part, &line, cx);
        let body = self.render_line(ix, part, line, cx);
        let tools = can_act.then(|| {
            Tools::new(
                ("doc-part-tools", ix),
                group.clone(),
                self.part_tools(ix, part, cx),
            )
        });
        let row = h_flex()
            .id(("doc-part", ix))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(spoken)
            .aria_selected(is_selected)
            .group(group)
            .items_start()
            .w_full()
            .pl(rems(1.5))
            .pr_2()
            .py(rems(0.1875))
            .gap_2()
            .rounded(rems(0.625))
            .map(|row| {
                if is_selected {
                    row.bg(selection)
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = Some(ix);
                this.reading.focus(window, cx);
                cx.notify();
            }))
            .child(div().flex_1().min_w_0().child(body))
            .child(
                h_flex()
                    .flex_none()
                    .justify_end()
                    .min_w(rems(5.75))
                    .h(rems(1.5))
                    .children(tools)
                    .when(said > 0, |end| {
                        let label = text_count("doc.one_comment", "doc.open_comments", said as u64);
                        end.child(
                            Button::new(("doc-part-comments", ix))
                                .ghost()
                                .small()
                                .icon(AppIcon::MessageSquare)
                                .label(said.to_string())
                                .text_color(cx.theme().link)
                                .accessibility_label(label.clone())
                                .tooltip(label)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.show_said(ix, window, cx);
                                })),
                        )
                    }),
            )
            .context_menu(menu);
        column().relative().pt(rems(gap(part, follows))).child(row)
    }

    fn part_tools(&self, ix: usize, part: &Part, cx: &Context<Self>) -> Div {
        let button = |id: &'static str, icon: AppIcon, label: &str| {
            Button::new((id, ix))
                .ghost()
                .small()
                .size(rems(1.75))
                .icon(icon)
                .accessibility_label(text(label))
                .tooltip(text(label))
        };
        h_flex()
            .child(
                button(
                    "comment-part",
                    AppIcon::MessageSquarePlus,
                    "doc.comment_part",
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.comment_on(ix, window, cx);
                })),
            )
            .when(self.can_write(cx) && part.kind != PartKind::Code, |tools| {
                tools.child(
                    button("task-of-part", AppIcon::ListTodo, "doc.make_task").on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.make_task(ix, cx);
                        }),
                    ),
                )
            })
    }

    fn part_menu(
        &self,
        ix: usize,
        part: &Part,
        line: &Line,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let data = self.workspace.read(cx);
        let links: Vec<_> = line
            .links
            .iter()
            .map(|(_, link)| (*link, link_name(*link, data)))
            .collect();
        let can_act = self.viewing.is_none() && self.can_comment(cx);
        let can_task = can_act && self.can_write(cx) && part.kind != PartKind::Code;
        let words = part.text.clone();
        let view = cx.weak_entity();
        let item = move |view: &WeakEntity<Self>, label: SharedString, run: PartAction| {
            let view = view.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                // An error means the document closed.
                _ = view.update(cx, |this, cx| run(this, window, cx));
            })
        };
        move |menu, _, _| {
            let words = words.clone();
            let menu = menu
                .when(can_act, |menu| {
                    menu.item(item(
                        &view,
                        text("doc.comment_part"),
                        Box::new(move |this, window, cx| {
                            // The menu gives the keyboard back as it closes.
                            cx.defer_in(window, move |this, window, cx| {
                                this.comment_on(ix, window, cx);
                            });
                            this.selected = Some(ix);
                        }),
                    ))
                })
                .when(can_task, |menu| {
                    menu.item(item(
                        &view,
                        text("doc.make_task"),
                        Box::new(move |this, _, cx| this.make_task(ix, cx)),
                    ))
                })
                .item(
                    PopupMenuItem::new(text("chat.copy_text")).on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(words.clone()));
                    }),
                );
            if links.is_empty() {
                return menu;
            }
            links.iter().fold(menu.separator(), |menu, (link, name)| {
                let target = *link;
                menu.item(item(
                    &view,
                    text_with("doc.open_link", "name", name),
                    Box::new(move |_, _, cx| Self::open_link(target, cx)),
                ))
            })
        }
    }

    fn render_line(&self, ix: usize, part: &Part, line: Line, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let marked = |mark: AnyElement, level: u8, words: AnyElement| {
            h_flex()
                .items_start()
                .gap_2()
                .pl(rems(f32::from(level) * 1.5))
                .type_message()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .min_w(rems(1.25))
                        .h(rems(1.5))
                        .tabular()
                        .text_color(muted)
                        .child(mark),
                )
                .child(div().flex_1().min_w_0().child(words))
                .into_any_element()
        };
        let label = SharedString::from(&line.text);
        let words = |line| self.render_words(ix, line, cx);
        match part.kind {
            PartKind::Heading(size) => div()
                .map(|heading| match size {
                    1 => heading.type_heading(),
                    2 => heading.type_message().font_weight(FontWeight::SEMIBOLD),
                    _ => heading
                        .type_row()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted),
                })
                .child(words(line))
                .into_any_element(),
            PartKind::Paragraph => div().type_message().child(words(line)).into_any_element(),
            PartKind::Item { bullet, level } => {
                let mark = match bullet {
                    Bullet::Dot => "•".into_any_element(),
                    Bullet::Number(number) => format!("{number}.").into_any_element(),
                };
                marked(mark, level, words(line))
            }
            PartKind::Check { is_done, level } => {
                let is_free = self.viewing.is_none() && self.can_write(cx);
                let tick = Checkbox::new(("doc-check", ix))
                    .checked(is_done)
                    .disabled(!is_free)
                    .accessibility_label(text_with("doc.check", "text", &label))
                    .on_click(cx.listener(move |this, _: &bool, _, cx| {
                        cx.stop_propagation();
                        this.toggle_check(ix, cx);
                    }));
                let words = div()
                    .when(is_done, |words| words.text_color(muted))
                    .child(words(line));
                marked(tick.into_any_element(), level, words.into_any_element())
            }
            PartKind::Quote => div()
                .pl_4()
                .border_l_2()
                .border_color(theme.border)
                .type_message()
                .text_color(muted)
                .child(words(line))
                .into_any_element(),
            PartKind::Code => div()
                .px_3()
                .py_2()
                .rounded(rems(0.625))
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted)
                .font_family(theme.mono_font_family.clone())
                .text_size(rems(0.8125))
                .line_height(rems(1.25))
                .child(label)
                .into_any_element(),
        }
    }

    /// The text of a line with its formats, and with chips that lead to tasks
    /// and people.
    fn render_words(&self, ix: usize, line: Line, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = self.workspace.read(cx);
        let Line {
            text,
            looks,
            links,
            called,
        } = line;
        let codes = looks.iter().filter(|(_, look)| *look == Look::Code);
        let codes: Vec<_> = codes
            .map(|(range, _)| (range.clone(), theme.mono_font_family.clone()))
            .collect();
        let chips = links.iter().map(|(range, link)| {
            let style = match link {
                Link::Person(_) => mention_style(cx),
                Link::Task(id) => {
                    let task = data.task(*id);
                    let is_done = task.is_some_and(|task| task.status == TaskStatus::Done);
                    HighlightStyle {
                        color: Some(if is_done {
                            theme.muted_foreground
                        } else {
                            theme.link
                        }),
                        background_color: Some(theme.muted),
                        font_weight: Some(FontWeight::MEDIUM),
                        strikethrough: is_done.then(|| StrikethroughStyle {
                            thickness: px(1.),
                            color: None,
                        }),
                        ..HighlightStyle::default()
                    }
                }
            };
            (range.clone(), style)
        });
        let called = called.into_iter().map(|range| (range, mention_style(cx)));
        let mut chips: Vec<_> = chips.chain(called).collect();
        chips.sort_by_key(|(range, _)| range.start);
        let looks = looks
            .into_iter()
            .map(|(range, look)| (range, look_style(look, theme.muted)));
        let highlights: Vec<_> = combine_highlights(chips, looks).collect();
        let styled = StyledText::new(text)
            .with_highlights(highlights)
            .with_font_family_overrides(codes);
        if links.is_empty() {
            return styled.into_any_element();
        }
        let (ranges, links): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        let view = cx.weak_entity();
        InteractiveText::new(("doc-words", ix), styled)
            .on_click(ranges, move |at, _, cx| {
                let Some(target) = links.get(at).copied() else {
                    return;
                };
                // An error means the document closed.
                _ = view.update(cx, |_, cx| Self::open_link(target, cx));
            })
            .into_any_element()
    }
}

fn link_name(link: Link, data: &Workspace) -> SharedString {
    match link {
        Link::Task(id) => data.task(id).map_or_default(|task| (&task.key).into()),
        Link::Person(id) => {
            let person = data.member(id);
            person.map_or_default(|person| person.first_name().to_owned().into())
        }
    }
}

/// Every line has the same edges.
fn column() -> Div {
    div().w_full().max_w(rems(COLUMN)).mx_auto().px_3()
}

/// The space above a line, in rem.
fn gap(part: &Part, follows: Option<PartKind>) -> f32 {
    let is_list = |kind: PartKind| matches!(kind, PartKind::Item { .. } | PartKind::Check { .. });
    match (part.kind, follows) {
        (_, None) => 0.,
        (PartKind::Heading(1), _) => 1.5,
        (PartKind::Heading(_), _) => 1.,
        (_, Some(PartKind::Heading(_))) => 0.25,
        (kind, Some(before)) if is_list(kind) && is_list(before) && !part.is_apart => 0.,
        (PartKind::Quote, Some(PartKind::Quote)) if !part.is_apart => 0.,
        _ => 0.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inupm_domain::{mock, page::parts};

    #[test]
    fn a_key_becomes_a_chip_with_its_title() {
        let data = mock::workspace();
        let task = data.tasks().next().expect("a task");
        let body = format!("Cek *cepat* ({}) bareng @Rani dan *segera*", task.key);
        let part = &parts(&body)[0];
        let line = Line::new(part, &data);
        assert!(line.text.contains(&*task.title) || line.text.contains('…'));
        let at = |range: &Range<usize>| &line.text[range.clone()];
        let links: Vec<_> = line.links.iter().map(|(_, link)| *link).collect();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0], Link::Task(task.id));
        assert_eq!(at(&line.links[1].0), "@Rani");
        // The formats stay on their words.
        assert_eq!(at(&line.looks[0].0), "cepat");
        assert_eq!(at(&line.looks[1].0), "segera");
    }

    #[test]
    fn code_is_left_alone() {
        let data = mock::workspace();
        let task = data.tasks().next().expect("a task");
        let part = &parts(&format!("ketik `{}` ya", task.key))[0];
        assert_eq!(Line::new(part, &data).links.len(), 0);
    }
}
