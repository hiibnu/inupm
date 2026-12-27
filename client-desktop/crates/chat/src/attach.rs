use gpui_kit::{
    App, AppContext, Context, Entity, FontWeight, IntoElement, ParentElement, Render, Styled,
    Window,
    component::{ActiveTheme, h_flex, v_flex},
    div,
};
use inupm_domain::{MessagePath, TaskId, Workspace, markup::one_line};
use inupm_ui::{Actor, TokenSize, TypeScale, message_words};

use crate::TaskFinder;

/// Finds the task that a message is about. Picking a row is the whole answer,
/// because it can be undone.
pub struct AttachForm {
    workspace: Entity<Workspace>,
    path: MessagePath,
    finder: Entity<TaskFinder>,
}

impl AttachForm {
    pub fn new(
        workspace: Entity<Workspace>,
        path: MessagePath,
        on_pick: impl Fn(TaskId, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let finder = cx.new(|cx| {
            let find = move |data: &Workspace, query: &_| data.tasks_for(path.chat, query);
            TaskFinder::new(workspace.clone(), find, on_pick, window, cx)
        });
        Self {
            workspace,
            path,
            finder,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.finder
            .update(cx, |finder, cx| finder.focus(window, cx));
    }

    /// The message, so that nobody attaches the wrong one.
    fn render_message(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        let message = data.message_at(self.path)?;
        let author = Actor::of(message.author, data)?;
        Some(
            h_flex()
                .items_start()
                .gap_3()
                .p_4()
                .rounded(gpui_kit::rems(1.))
                .bg(cx.theme().muted)
                .child(author.token(TokenSize::Medium))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .type_meta()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(author.name()),
                        )
                        .child(
                            div()
                                .type_row()
                                .line_clamp(2)
                                .text_ellipsis()
                                .child(one_line(&message_words(message))),
                        ),
                ),
        )
    }
}

impl Render for AttachForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .children(self.render_message(cx))
            .child(self.finder.clone())
    }
}
