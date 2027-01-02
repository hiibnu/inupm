//! Changing the description and one's own comments where they stand.

use std::sync::Arc;

use gpui_kit::{
    AppContext, Context, Entity, Focusable, Pixels, SharedString, Subscription, Window,
};
use inupm_chat::{Composer, ComposerEvent};
use inupm_domain::{CommentId, Workspace};
use inupm_ui::text;

use super::TaskPanel;

/// A longer text of a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Passage {
    Description,
    Comment(CommentId),
}

impl Passage {
    fn hint(self) -> SharedString {
        text(match self {
            Self::Description => "task.add_description",
            Self::Comment(_) => "task.comment_text",
        })
    }
}

/// A passage while it is being changed.
pub struct PassageEditor {
    pub composer: Entity<Composer>,
    /// What was typed when the panel last scrolled to it.
    seen: SharedString,
    _subscriptions: [Subscription; 2],
}

impl TaskPanel {
    /// The text as it is, if the current member may change it.
    fn passage(&self, passage: Passage, data: &Workspace) -> Option<Arc<str>> {
        let task = data.task(self.task)?;
        match passage {
            Passage::Description => Some(task.description.clone()),
            Passage::Comment(id) => task
                .comment(id)
                .filter(|comment| comment.author == data.me())
                .map(|comment| comment.body.clone()),
        }
    }

    /// Opens a field in place of the text, or returns to the one that is open.
    pub(super) fn write(&mut self, passage: Passage, window: &mut Window, cx: &mut Context<Self>) {
        let is_fixed = passage == Passage::Description || self.is_closed(cx);
        if is_fixed && self.refuse_archived(window, cx) {
            return;
        }
        if !self.passages.contains_key(&passage) {
            let data = self.workspace.read(cx);
            let Some(body) = self.passage(passage, data) else {
                return;
            };
            let body = SharedString::from(body);
            let is_private = data.is_private_task(self.task);
            let project = data.task(self.task).map(|task| task.project);
            let workspace = self.workspace.clone();
            let composer = cx.new(|cx| {
                let composer = Composer::new(workspace, window, cx);
                let mut composer = match passage {
                    Passage::Description => composer.describing(body, window, cx),
                    Passage::Comment(_) => composer.editing(body, true, window, cx),
                };
                composer.set_placeholder(passage.hint(), window, cx);
                composer.set_private(is_private);
                composer.set_project(project);
                composer
            });
            let events = cx.subscribe_in(&composer, window, move |this, _, event, window, cx| {
                match event {
                    ComposerEvent::Submitted(body, _) => {
                        this.edit(cx, |data, task| match passage {
                            Passage::Description => data.describe_task(task, body),
                            Passage::Comment(id) => data.edit_comment(task, id, body),
                        });
                    }
                    ComposerEvent::Cancelled => {}
                    // A change takes no files.
                    ComposerEvent::EditLast
                    | ComposerEvent::Later(_)
                    | ComposerEvent::Run(_)
                    | ComposerEvent::Writing(_)
                    | ComposerEvent::ShowPicture(..) => return,
                }
                this.passages.remove(&passage);
                match passage {
                    Passage::Description => this.focus.focus(window, cx),
                    Passage::Comment(_) => this.focus_comment(window, cx),
                }
                cx.notify();
            });
            // The field grows while someone types.
            let growth = cx.observe_in(&composer, window, move |this, composer, window, cx| {
                let draft = composer.read(cx).draft(cx);
                if let Some(editor) = this.passages.get_mut(&passage)
                    && editor.seen != draft
                {
                    editor.seen = draft;
                    Self::reveal_caret(passage, window, cx);
                }
            });
            let editor = PassageEditor {
                seen: composer.read(cx).draft(cx),
                composer,
                _subscriptions: [events, growth],
            };
            self.passages.insert(passage, editor);
            cx.notify();
        }
        if let Some(editor) = self.passages.get(&passage) {
            editor
                .composer
                .update(cx, |composer, cx| composer.focus(window, cx));
            Self::reveal_caret(passage, window, cx);
        }
    }

    /// Keeps a description that someone was writing when the window closed. Its
    /// earlier text stays in the history.
    pub(crate) fn save_description(&mut self, cx: &mut Context<Self>) {
        let editor = self.passages.get(&Passage::Description);
        let editor = editor.map(|editor| editor.composer.read(cx));
        let Some(editor) = editor.filter(|editor| editor.is_changed(cx)) else {
            return;
        };
        let body = editor.draft(cx);
        self.edit(cx, |data, task| data.describe_task(task, &body));
    }

    pub(crate) fn focus_comment(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.comment
            .update(cx, |composer, cx| composer.focus(window, cx));
    }

    /// Takes over what changed elsewhere, but never over something typed here.
    /// The field of a comment that is gone closes.
    pub(super) fn follow_passages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut passages = std::mem::take(&mut self.passages);
        let count = passages.len();
        let mut had_keyboard = false;
        passages.retain(|passage, editor| {
            let Some(body) = self.passage(*passage, self.workspace.read(cx)) else {
                let field = editor.composer.read(cx).field_focus(cx);
                had_keyboard |= field.is_focused(window);
                return false;
            };
            editor.composer.update(cx, |composer, cx| {
                if !composer.is_changed(cx) && composer.draft(cx) != *body {
                    composer.rebase(body.into(), window, cx);
                }
            });
            true
        });
        if passages.len() < count && had_keyboard {
            self.focus_handle(cx).focus(window, cx);
        }
        self.passages = passages;
    }

    pub(super) fn refresh_passages(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (passage, editor) in &self.passages {
            editor.composer.update(cx, |composer, cx| {
                composer.set_placeholder(passage.hint(), window, cx);
            });
        }
    }

    /// Scrolls until the line being written is visible, with room for the
    /// buttons below it. Its place is known only after the next frame is
    /// drawn.
    fn reveal_caret(passage: Passage, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |this, window, cx| {
                this.scroll_to_caret(passage, window.rem_size(), cx);
            });
        });
    }

    fn scroll_to_caret(&self, passage: Passage, rem: Pixels, cx: &mut Context<Self>) {
        let editor = self.passages.get(&passage);
        let Some(caret) = editor.and_then(|editor| editor.composer.read(cx).caret_bounds(cx))
        else {
            return;
        };
        self.scroll_to(caret.top() - rem, caret.bottom() + rem * 4.5, cx);
    }
}
