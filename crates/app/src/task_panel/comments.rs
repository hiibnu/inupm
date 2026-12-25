//! What people said about a task, in its panel.

use gpui_kit::{
    AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::{MessageText, Reactable, ReactionPicker, reaction_row};
use inupm_domain::{Comment, CommentId, Member, Task, Workspace, markup::plain_text};
use inupm_tasks::note_bounds;
use inupm_ui::{
    PersonToken, Reach, TokenSize, TypeScale, notice, person_link, text, text_with, text_with_all,
    undo_button, when_label,
};

use super::{
    AnswerComment, COMMENT_CONTEXT, DeleteEntry, EditEntry, Entry, TaskPanel, entry_tools, heading,
    passages::Passage,
};

/// Identifies the notification about a deleted comment.
struct CommentDeleted;

impl TaskPanel {
    /// Changes the latest comment of the current member.
    pub(super) fn edit_last_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let last = data.task(self.task).and_then(|task| {
            let mut comments = task.comments.iter().rev();
            comments.find(|comment| comment.author == data.me())
        });
        if let Some(id) = last.map(|comment| comment.id) {
            self.write(Passage::Comment(id), window, cx);
        }
    }

    /// Chooses the comment that the next one answers, or none.
    pub(super) fn set_answering(&mut self, id: Option<CommentId>, cx: &mut Context<Self>) {
        self.answering = id;
        cx.notify();
    }

    fn start_answer(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_archived(window, cx) {
            return;
        }
        self.set_answering(Some(id), cx);
        self.focus_comment(window, cx);
    }

    /// Nobody answers a comment that was deleted meanwhile.
    pub(super) fn follow_answer(&mut self, cx: &mut Context<Self>) {
        let task = self.workspace.read(cx).task(self.task);
        let is_gone = self
            .answering
            .is_some_and(|id| task.is_none_or(|task| task.comment(id).is_none()));
        if is_gone {
            self.set_answering(None, cx);
        }
    }

    /// Scrolls to a comment. The keyboard stays where it is.
    pub fn point_to_comment(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
        self.resting = Some(Entry::Comment(id));
        Self::reveal_entry(window, cx);
    }

    /// Goes to a comment and shows it.
    fn go_to_comment(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
        self.rest_on(Entry::Comment(id), window, cx);
        Self::reveal_entry(window, cx);
    }

    /// Above the field, what the comment being written answers.
    pub(super) fn render_answering(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let answered = task.comment(self.answering?)?;
        let author = data.member(answered.author)?;
        let muted = cx.theme().muted_foreground;
        Some(
            h_flex()
                .id("answering")
                .test_support()
                .pl_3()
                .pt_1()
                .pb_2()
                .gap_2()
                .type_meta()
                .text_color(muted)
                .child(Icon::new(AppIcon::Reply).xsmall())
                .child(div().flex_none().child(text_with(
                    "task.replying",
                    "name",
                    author.first_name(),
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(one_line(&answered.text())),
                )
                .child(
                    Button::new("stop-answering")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .accessibility_label(text("task.stop_replying"))
                        .tooltip(text("task.stop_replying"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_answering(None, cx);
                            this.focus_comment(window, cx);
                        })),
                ),
        )
    }

    /// The comment that this one answers, in one line that leads to it.
    fn render_answered(
        comment: &Comment,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let id = comment.answers?;
        let answered = task.comment(id);
        let author = answered.and_then(|answered| data.member(answered.author));
        let (muted, ring) = (cx.theme().muted_foreground, cx.theme().ring);
        let line = h_flex()
            .id(("answered-by", comment.id.0))
            .test_support()
            .min_w_0()
            .max_w_full()
            .gap_1p5()
            .rounded(rems(0.375))
            .border_1()
            .border_color(cx.theme().transparent)
            .type_meta()
            .text_color(muted)
            .child(Icon::new(AppIcon::Reply).xsmall());
        let Some((answered, author)) = answered.zip(author) else {
            return Some(line.child(div().truncate().child(text("task.answered_gone"))));
        };
        let words = one_line(&answered.text());
        let label = text_with_all(
            "task.answers",
            &[("name", author.first_name()), ("text", &words)],
        );
        let name = div()
            .flex_none()
            .font_weight(FontWeight::MEDIUM)
            .child(author.first_name().to_owned());
        Some(
            line.child(name)
                .child(div().min_w_0().truncate().child(words))
                .role(Role::Link)
                .aria_label(label)
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .hover(|line| line.text_color(cx.theme().foreground))
                .focus_visible(move |line| line.border_color(ring))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_comment(id, window, cx);
                })),
        )
    }

    /// Deletes one's own comment and offers to undo it.
    fn delete_comment(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
        let (task, workspace) = (self.task, self.workspace.clone());
        let deleted = workspace.update(cx, |workspace, cx| {
            let deleted = workspace.delete_comment(task, id)?;
            cx.notify();
            Some(deleted)
        });
        let Some(deleted) = deleted else {
            return;
        };
        self.focus_comment(window, cx);
        let undo = notice(|| text("task.comment_deleted"))
            .id1::<CommentDeleted>(("comment-deleted", id.0))
            .action(undo_button("undo-delete-comment", move |_, cx| {
                workspace.update(cx, |workspace, cx| {
                    if workspace.restore_comment(&deleted) {
                        cx.notify();
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    pub(super) fn render_comments(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let comments: Vec<_> = task
            .comments
            .iter()
            .filter_map(|comment| {
                let author = data.member(comment.author)?;
                Some(self.render_comment(comment, author, task, data, cx))
            })
            .collect();
        v_flex()
            .gap_4()
            .child(heading(text("task.comments")))
            .when(comments.is_empty(), |section| {
                section.child(
                    div()
                        .type_row()
                        .text_color(cx.theme().muted_foreground)
                        .child(text("task.no_comments")),
                )
            })
            .children(comments)
    }

    fn render_comment(
        &self,
        comment: &Comment,
        author: &Member,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = comment.id;
        let time = div()
            .type_meta()
            .tabular()
            .text_color(cx.theme().muted_foreground)
            .child(when_label(comment.at, data.now()));
        let title = h_flex()
            .relative()
            .gap_2()
            .child(person_link(
                ("comment-by", id.0),
                author,
                Reach::Keyboard,
                heading(author.first_name().to_owned().into()),
                cx,
            ))
            .child(time);
        let target = Reactable::Comment(task.id, id);
        let answered = Self::render_answered(comment, task, data, cx);
        let reactions = reaction_row(&self.workspace, target, &comment.reactions, cx)
            .map(|reactions| div().pt_1().child(reactions));
        let row = |title, body| {
            h_flex()
                .id(("comment", id.0))
                .test_support()
                .items_start()
                .gap_3()
                .child(person_link(
                    ("comment-face", id.0),
                    author,
                    Reach::Pointer,
                    PersonToken::new(author).size(TokenSize::Medium),
                    cx,
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(title)
                        .children(answered)
                        .child(body)
                        .children(reactions),
                )
        };
        let is_fixed = self.is_fixed(cx);
        let editor = self.passages.get(&Passage::Comment(id));
        if let Some(editor) = editor.filter(|_| !is_fixed) {
            // Letters typed in the field must not act on the comment.
            let field = editor.composer.clone().into_any_element();
            return row(title, field).into_any_element();
        }
        let is_mine = comment.author == data.me();
        let panel = cx.entity().downgrade();
        let menu = Self::comment_menu(panel, comment, is_mine, is_fixed);
        let group = SharedString::from(format!("comment-{}", id.0));
        let label = text_with("task.comment_actions", "name", author.first_name());
        // Laid over the line, which keeps its height.
        let tools = div()
            .absolute()
            .right_0()
            .top(rems(-0.25))
            .child(entry_tools(
                ("comment-more", id.0),
                group.clone(),
                label,
                (!is_fixed).then(|| self.comment_tools(comment, target, cx)),
                menu.clone(),
            ));
        let spoken = format!("{}: {}", author.first_name(), plain_text(&comment.text()));
        let body = MessageText::new(&comment.body, data)
            .note(comment.is_edited.then(|| text("chat.edited")))
            .on_card();
        let has_words = !comment.body.trim().is_empty();
        let body = v_flex()
            .children(has_words.then_some(body))
            .children(self.comment_files(comment, cx));
        row(title.child(tools), body.into_any_element())
            .group(group)
            .key_context(COMMENT_CONTEXT)
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                this.rest_on(Entry::Comment(id), window, cx);
                window.prevent_default();
            }))
            .when(self.resting == Some(Entry::Comment(id)), |row| {
                row.track_focus(&self.entry_focus)
                    .role(Role::Group)
                    .aria_label(spoken)
                    .relative()
                    .child(note_bounds(&self.entry_spot))
            })
            // Also for someone else's comment, where these do nothing, so the
            // keys never reach the whole task.
            .on_action(cx.listener(move |this, _: &EditEntry, window, cx| {
                this.write(Passage::Comment(id), window, cx);
            }))
            .on_action(cx.listener(move |this, _: &AnswerComment, window, cx| {
                this.start_answer(id, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &DeleteEntry, window, cx| {
                this.delete_comment(id, window, cx);
            }))
            .context_menu(menu)
            .into_any_element()
    }

    /// Before the menu, the two things people do most with a comment.
    fn comment_tools(
        &self,
        comment: &Comment,
        target: Reactable,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = comment.id;
        h_flex()
            .gap_1()
            .child(ReactionPicker::new(&self.workspace, target, &comment.reactions, cx).quiet())
            .child(
                Button::new(("answer-comment", id.0))
                    .ghost()
                    .small()
                    .size(rems(1.75))
                    .icon(AppIcon::Reply)
                    .accessibility_label(text("task.reply_comment"))
                    .tooltip(text("task.reply_comment"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_answer(id, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn comment_menu(
        panel: WeakEntity<Self>,
        comment: &Comment,
        is_mine: bool,
        is_fixed: bool,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static
    {
        let (id, words) = (comment.id, SharedString::from(&*comment.text()));
        move |menu, _, _| {
            let (words, answering) = (words.clone(), panel.clone());
            let reply = PopupMenuItem::new(text("task.reply_comment"));
            let reply = reply.on_click(move |_, window, cx| {
                // An error means the panel closed.
                _ = answering.update(cx, |panel, cx| panel.start_answer(id, window, cx));
            });
            let menu = menu.when(!is_fixed, |menu| menu.item(reply));
            let menu = menu.item(PopupMenuItem::new(text("chat.copy_text")).on_click(
                move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(words.to_string()));
                },
            ));
            if !is_mine || is_fixed {
                return menu;
            }
            let (editing, deleting) = (panel.clone(), panel.clone());
            menu.separator()
                .item(PopupMenuItem::new(text("task.edit_comment")).on_click(
                    move |_, window, cx| {
                        // An error means the panel closed.
                        _ = editing.update(cx, |panel, cx| {
                            panel.write(Passage::Comment(id), window, cx);
                        });
                    },
                ))
                .item(PopupMenuItem::new(text("task.delete_comment")).on_click(
                    move |_, window, cx| {
                        // An error means the panel closed.
                        _ = deleting.update(cx, |panel, cx| panel.delete_comment(id, window, cx));
                    },
                ))
        }
    }
}

/// The words of a comment without its lines and marks.
fn one_line(body: &str) -> SharedString {
    let words = plain_text(body);
    words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .into()
}
