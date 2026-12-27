use std::rc::Rc;

use gpui_kit::{
    App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{ActiveTheme, h_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Member, MessageId, SharedTask, Stage, Task, TaskId, TaskStatus, Workspace};
use inupm_ui::{
    Elevation, PersonToken, StatusGlyph, TokenSize, TypeScale, stage_label, stage_tint, text,
    text_with,
};

type OpenHandler = Rc<dyn Fn(TaskId, &mut Window, &mut App)>;

/// A task as a small raised card. The same card appears in chat and profiles.
#[derive(IntoElement)]
pub struct TaskSlip {
    id: TaskId,
    key: SharedString,
    title: SharedString,
    owner: Option<PersonToken>,
    status: Option<Stage>,
    is_done: bool,
    is_target: bool,
    on_open: Option<OpenHandler>,
}

impl TaskSlip {
    pub fn new(task: &Task, owner: Option<&Member>, data: &Workspace) -> Self {
        Self {
            id: task.id,
            key: (&task.key).into(),
            title: (&task.title).into(),
            owner: owner.map(|owner| PersonToken::new(owner).size(TokenSize::Medium)),
            status: data.stage(task.stage()).cloned(),
            is_done: task.status == TaskStatus::Done,
            is_target: false,
            on_open: None,
        }
    }

    /// Whether a search led to this card.
    pub(crate) fn target(mut self, is_target: bool) -> Self {
        self.is_target = is_target;
        self
    }

    /// Makes the card lead to the task.
    pub fn on_open(mut self, open: impl Fn(TaskId, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(open));
        self
    }
}

impl RenderOnce for TaskSlip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
        let status = self.status.as_ref();
        let (glyph, tint) = (
            status.map(StatusGlyph::stage),
            status.map(|status| stage_tint(status, cx)),
        );
        let status = status.map_or_default(stage_label);
        let label = format!("{} {}, {status}", self.key, self.title);
        let is_done = self.is_done;
        let (id, on_open) = (self.id, self.on_open);

        let card = frame(self.is_target, cx)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(rems(2.75))
                    .rounded(rems(0.8125))
                    .when_some(tint, |tile, tint| tile.bg(tint.fill))
                    .children(glyph),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .type_row()
                            .font_weight(FontWeight::MEDIUM)
                            .line_clamp(2)
                            .text_ellipsis()
                            .when(is_done, |title| title.text_color(muted))
                            .child(self.title),
                    )
                    .child(
                        h_flex()
                            .pt_1()
                            .gap_2()
                            .type_meta()
                            .tabular()
                            .text_color(muted)
                            .child(self.key)
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when_some(tint, |status, tint| status.text_color(tint.ink))
                                    .child(status),
                            ),
                    ),
            )
            .children(self.owner);
        match on_open {
            None => card.into_any_element(),
            Some(on_open) => card
                .id(("task-slip", id.0))
                .test_support()
                .role(Role::Button)
                .aria_label(label)
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .hover(|style| style.bg(hover))
                .focus_visible(|style| style.border_color(ring))
                .on_click(move |_, window, cx| on_open(id, window, cx))
                .into_any_element(),
        }
    }
}

pub(crate) fn frame(is_target: bool, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .w_full()
        .max_w(rems(32.))
        .p_3()
        .gap_3()
        .rounded(rems(1.))
        .border_1()
        .border_color(if is_target { theme.ring } else { theme.border })
        .bg(theme.popover)
        .raised(cx)
}

/// What is left of a shared task that was deleted, or that is out of sight.
pub fn gone_slip(
    message: MessageId,
    shared: &SharedTask,
    is_target: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let is_unseen = shared.is_unseen();
    let title = if is_unseen {
        text("share.unseen")
    } else {
        SharedString::from(&shared.title)
    };
    let below = (!is_unseen).then(|| text_with("share.gone", "key", &shared.key));
    frame(is_target, cx)
        .id(("task-gone", message.0))
        .test_support()
        .child(
            div()
                .min_w_0()
                .text_color(muted)
                .child(div().type_row().line_clamp(2).text_ellipsis().child(title))
                .children(below.map(|below| div().pt_1().type_meta().tabular().child(below))),
        )
}
