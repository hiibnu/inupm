//! What people say about a document, beside its text.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::{Composer, ComposerEvent, MessageText};
use inupm_domain::{
    DocComment, DocCommentId, DocHome, DocId, MemberId, Moment, Passage, TalkPlace, Workspace,
    markup::plain_text, page,
};
use inupm_ui::{
    PersonToken, Reach, TokenSize, TypeScale, notice, person_link, text, text_with, typing_line,
    undo_button, when_label,
};

use crate::page::{DocView, Side};

/// What the next comment is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum About {
    #[default]
    Page,
    Part(usize),
    /// A line that somebody took away meanwhile.
    Gone(SharedString),
    Answer(DocCommentId),
}

/// Identifies the notification that offers undo.
struct CommentDeleted;

impl DocView {
    pub(crate) fn comment_field(
        id: DocId,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Composer> {
        // Nobody else sees a page of one's own.
        let data = workspace.read(cx);
        let is_private = data.is_doc_mine(id);
        let project = data.doc(id).and_then(|doc| match doc.home {
            DocHome::Project(project) => Some(project),
            DocHome::Channel(_) => None,
        });
        let workspace = workspace.clone();
        cx.new(|cx| {
            let mut composer = Composer::new(workspace, window, cx).compact();
            composer.set_private(is_private);
            composer.set_project(project);
            composer
        })
    }

    pub(crate) fn hint_comment(&self, window: &mut Window, cx: &mut Context<Self>) {
        let hint = match self.about {
            About::Page => "doc.comment_page",
            About::Part(_) | About::Gone(_) => "doc.comment_hint",
            About::Answer(_) => "doc.answer_hint",
        };
        self.comment.update(cx, |field, cx| {
            field.set_placeholder(text(hint), window, cx);
        });
    }

    pub(crate) fn set_about(&mut self, about: About, window: &mut Window, cx: &mut Context<Self>) {
        self.about = about;
        self.hint_comment(window, cx);
        cx.notify();
    }

    /// What someone writes about may be gone meanwhile.
    pub(crate) fn follow_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_there = match self.about {
            About::Page | About::Gone(_) => true,
            About::Part(ix) => ix < self.parts(cx).len(),
            About::Answer(id) => self.doc(cx).is_some_and(|doc| doc.comment(id).is_some()),
        };
        if !is_there {
            self.set_about(About::Page, window, cx);
        }
    }

    pub(crate) fn follow_comment(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ComposerEvent::Submitted(body, _) = event else {
            return;
        };
        if self.workspace.read(cx).is_on_server() && body.chars().count() > page::COMMENT {
            let most = page::COMMENT.to_string();
            let words = notice(move || text_with("doc.comment_too_long", "count", &most));
            window.push_notification(words.autohide(true), cx);
            return;
        }
        let (id, about) = (self.id, self.about.clone());
        self.workspace.update(cx, |data, cx| {
            match &about {
                About::Page => {
                    data.comment_doc(id, None, body);
                }
                About::Part(ix) => {
                    data.comment_doc(id, Some(*ix), body);
                }
                About::Gone(line) => {
                    data.comment_doc_on_gone(id, line, body);
                }
                About::Answer(comment) => {
                    data.answer_doc_comment(id, *comment, body);
                }
            }
            cx.notify();
        });
        // What is not kept as a draft stays in the field until it is sent.
        self.comment.update(cx, |field, cx| {
            field.set_draft(SharedString::default(), window, cx);
        });
        self.set_about(About::Page, window, cx);
        if !matches!(about, About::Answer(_)) {
            self.side_scroll.scroll_to_bottom();
        }
    }

    fn resolve(&mut self, id: DocCommentId, is_resolved: bool, cx: &mut Context<Self>) {
        let doc = self.id;
        self.workspace.update(cx, |data, cx| {
            if data.resolve_doc_comment(doc, id, is_resolved) {
                cx.notify();
            }
        });
    }

    fn delete_comment(&mut self, id: DocCommentId, window: &mut Window, cx: &mut Context<Self>) {
        let doc = self.id;
        let is_deleted = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.delete_doc_comment(doc, id)
        });
        if !is_deleted {
            return;
        }
        let workspace = self.workspace.clone();
        let undo = notice(|| text("doc.comment_deleted"))
            .id1::<CommentDeleted>(("doc-comment-deleted", id.0))
            .action(undo_button("undo-doc-comment", move |_, cx| {
                workspace.update(cx, |data, cx| {
                    if data.return_doc_comment(doc, id) {
                        cx.notify();
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// The comments on screen, those that are open first.
    fn shown_comments<'a>(&self, cx: &'a App) -> Vec<&'a DocComment> {
        let Some(doc) = self.doc(cx) else {
            return Vec::new();
        };
        let shows_resolved = self.shows_resolved;
        let resolved = doc.comments().filter(|it| it.resolved.is_some());
        let resolved = resolved.filter(move |_| shows_resolved);
        doc.open_comments().chain(resolved).collect()
    }

    /// Shows what people said, at one of the comments.
    pub fn point_to_comment(
        &mut self,
        id: DocCommentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = self.doc(cx);
        let comment = doc.and_then(|doc| doc.comment(id));
        self.shows_resolved |= comment.is_some_and(|it| it.resolved.is_some());
        self.show_side(Some(Side::Comments), window, cx);
        self.pointed = Some(id);
        self.scroll_to_pointed(cx);
        cx.notify();
    }

    pub(crate) fn scroll_to_pointed(&self, cx: &App) {
        let shown = self.shown_comments(cx);
        let ix = shown.iter().position(|it| Some(it.id) == self.pointed);
        if let Some(ix) = ix {
            self.side_scroll.scroll_to_item(ix);
        }
    }

    // Drawing

    pub(crate) fn render_comments(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.shown_comments(cx);
        let rows: Vec<_> = shown
            .into_iter()
            .map(|comment| self.render_comment(comment, cx))
            .collect();
        let resolved = self.doc(cx).map_or(0, |doc| {
            doc.comments().filter(|it| it.resolved.is_some()).count()
        });
        let muted = cx.theme().muted_foreground;
        let empty = rows.is_empty().then(|| {
            v_flex()
                .px_5()
                .pt_2()
                .gap_1()
                .child(
                    div()
                        .type_row()
                        .font_weight(FontWeight::MEDIUM)
                        .child(text("doc.no_comments")),
                )
                .child(
                    div()
                        .type_meta()
                        .text_color(muted)
                        .child(text("doc.no_comments_hint")),
                )
        });
        let toggle = (resolved > 0).then(|| {
            let label = text_with("doc.resolved", "count", &resolved.to_string());
            let icon = if self.shows_resolved {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            div().flex_none().px_3().pt_2().child(
                Button::new("show-resolved")
                    .ghost()
                    .small()
                    .icon(icon)
                    .label(label)
                    .text_color(muted)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shows_resolved = !this.shows_resolved;
                        cx.notify();
                    })),
            )
        });
        let can_comment = self.can_comment(cx);
        v_flex()
            .size_full()
            .key_context("DocSide")
            .child(Self::render_side_title(text("doc.comments"), cx))
            .child(
                div()
                    .id("doc-comments-list")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.side_scroll)
                    .children(rows)
                    .children(empty)
                    .children(toggle)
                    .child(div().h_4()),
            )
            .when(can_comment, |side| {
                side.child(
                    v_flex()
                        .flex_none()
                        .px_4()
                        .pb_4()
                        .pt_1()
                        .gap_2()
                        .children(typing_line(
                            self.workspace.read(cx),
                            TalkPlace::Doc(self.id),
                            cx,
                        ))
                        .children(self.render_about(cx))
                        .child(self.comment.clone()),
                )
            })
    }

    pub(crate) fn render_side_title(
        title: SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .h(rems(3.25))
            .pl_5()
            .pr_3()
            .child(
                div()
                    .flex_1()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                Button::new("close-doc-side")
                    .ghost()
                    .icon(IconName::Close)
                    .accessibility_label(text("doc.close_side"))
                    .tooltip(text("doc.close_side"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_side(None, window, cx);
                    })),
            )
    }

    /// What the comment being written is about, unless it is the whole page.
    fn render_about(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let words: SharedString = match &self.about {
            About::Page => return None,
            About::Gone(line) => text_with("doc.about", "text", line),
            About::Part(ix) => {
                let part = self.parts(cx).into_iter().nth(*ix)?;
                text_with("doc.about", "text", &part.text)
            }
            About::Answer(id) => {
                let author = self.doc(cx)?.comment(*id)?.author;
                let author = self.workspace.read(cx).member(author)?;
                text_with("doc.answer_to", "name", author.first_name())
            }
        };
        let theme = cx.theme();
        Some(
            h_flex()
                .id("doc-comment-about")
                .test_support()
                .aria_label(words.clone())
                .pl_3()
                .pr_1()
                .py_1()
                .gap_2()
                .rounded(rems(0.75))
                .bg(theme.muted)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .type_meta()
                        .text_color(theme.muted_foreground)
                        .truncate()
                        .child(words),
                )
                .child(
                    Button::new("comment-whole-page")
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .accessibility_label(text("doc.about_page"))
                        .tooltip(text("doc.about_page"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_about(About::Page, window, cx);
                            this.comment.update(cx, |field, cx| field.focus(window, cx));
                        })),
                ),
        )
    }

    fn render_comment(&self, comment: &DocComment, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = comment.id;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let is_pointed = self.pointed == Some(id);
        let fill = theme.list_active;
        let passage = comment
            .passage
            .as_ref()
            .map(|passage| Self::render_passage(id, passage, cx));
        let resolved = comment.resolved.map(|by| {
            let by = data.member(by).map_or("", |by| by.first_name());
            h_flex()
                .gap_1p5()
                .type_meta()
                .text_color(muted)
                .child(Icon::new(IconName::Check).small())
                .child(text_with("doc.resolved_by", "name", by))
        });
        let answers = comment.answers.iter().map(|answer| {
            div()
                .pt_3()
                .child(self.render_said(answer.author, answer.at, &answer.body, cx))
        });
        let actions = self
            .can_comment(cx)
            .then(|| self.comment_actions(comment, cx));
        v_flex()
            .id(("doc-comment", id.0))
            .test_support()
            .role(Role::Group)
            .aria_label(plain_text(&comment.body))
            .mx_2()
            .mb_1()
            .px_3()
            .pt_3()
            .pb_2()
            .gap_2()
            .rounded(rems(0.875))
            .when(is_pointed, |row| row.bg(fill))
            .children(passage)
            .child(self.render_said(comment.author, comment.at, &comment.body, cx))
            .children(answers)
            .children(resolved)
            .children(actions)
            .into_any_element()
    }

    fn comment_actions(
        &self,
        comment: &DocComment,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = comment.id;
        let data = self.workspace.read(cx);
        let is_mine = comment.author == data.me();
        let can_resolve = data.can_resolve(self.id, comment);
        let is_resolved = comment.resolved.is_some();
        let muted = cx.theme().muted_foreground;
        let label = if is_resolved {
            "doc.reopen"
        } else {
            "doc.resolve"
        };
        h_flex()
            .ml(rems(1.875))
            .gap_1()
            .child(
                Button::new(("answer-doc-comment", id.0))
                    .ghost()
                    .small()
                    .label(text("doc.answer"))
                    .text_color(muted)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_about(About::Answer(id), window, cx);
                        this.comment.update(cx, |field, cx| field.focus(window, cx));
                    })),
            )
            .children(can_resolve.then(|| {
                Button::new(("resolve-doc-comment", id.0))
                    .ghost()
                    .small()
                    .label(text(label))
                    .text_color(muted)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.resolve(id, !is_resolved, cx);
                        // The row may be gone now.
                        this.comment.update(cx, |field, cx| field.focus(window, cx));
                    }))
            }))
            .child(div().flex_1())
            .when(is_mine, |actions| {
                actions.child(
                    Button::new(("delete-doc-comment", id.0))
                        .ghost()
                        .small()
                        .icon(AppIcon::Trash)
                        .text_color(muted)
                        .accessibility_label(text("task.delete_comment"))
                        .tooltip(text("task.delete_comment"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_comment(id, window, cx);
                            this.comment.update(cx, |field, cx| field.focus(window, cx));
                        })),
                )
            })
    }

    /// The line that a comment is about. It leads there while it exists.
    fn render_passage(id: DocCommentId, passage: &Passage, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (ring, ink) = (theme.ring, theme.foreground);
        let words = SharedString::from(&passage.text);
        let quote = div()
            .pl_3()
            .border_l_2()
            .border_color(theme.border)
            .type_meta()
            .line_clamp(2)
            .text_ellipsis()
            .text_color(theme.muted_foreground);
        let Some(part) = passage.part else {
            return quote
                .child(format!("{}: {words}", text("doc.passage_gone")))
                .into_any_element();
        };
        quote
            .id(("doc-passage", id.0))
            .test_support()
            .role(Role::Button)
            .aria_label(text_with("doc.about", "text", &words))
            .focusable()
            .tab_index(0)
            .cursor_pointer()
            .hover(|style| style.text_color(ink))
            .focus_visible(|style| style.border_color(ring))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.is_editing {
                    this.finish(window, cx);
                }
                this.side = Some(Side::Comments);
                this.pointed = Some(id);
                this.select(part, cx);
            }))
            .child(words)
            .into_any_element()
    }

    fn render_said(
        &self,
        author: MemberId,
        at: Moment,
        body: &str,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let author = data.member(author);
        // An answer has no id of its own.
        let key = |part: &str| SharedString::from(format!("{part}-{at:?}-{}", body.len()));
        let link = |part: &str, reach, child: AnyElement| {
            author.map(|author| person_link(key(part), author, reach, child, cx))
        };
        let face = author.map_or_else(
            || div().into_any_element(),
            |it| {
                PersonToken::new(it)
                    .size(TokenSize::Small)
                    .into_any_element()
            },
        );
        let name = author.map_or("", |author| author.first_name()).to_owned();
        h_flex()
            .items_start()
            .gap_2()
            .children(link("said-face", Reach::Pointer, face))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .children(link(
                                "said-by",
                                Reach::Keyboard,
                                div()
                                    .type_meta()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name)
                                    .into_any_element(),
                            ))
                            .child(
                                div()
                                    .type_meta()
                                    .tabular()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(when_label(at, data.now())),
                            ),
                    )
                    .child(MessageText::new(body, data).on_card()),
            )
    }
}
