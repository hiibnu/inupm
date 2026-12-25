//! The parts of a task in its panel.

use gpui_kit::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{ActiveTheme, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Task, TaskId, TaskStatus, Workspace};
use inupm_ui::{PersonToken, StatusGlyph, TokenSize, TypeScale, task_status_label, text};

use super::counted_heading;

/// The heading and one row per part. The caller adds the field for a new one.
pub fn render(
    task: &Task,
    data: &Workspace,
    open: impl Fn(TaskId, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> gpui_kit::Div {
    let count = data.subtask_progress(task.id);
    let rows: Vec<_> = data
        .subtasks(task.id)
        .map(|part| {
            let (open, id) = (open.clone(), part.id);
            row(part, data, move |_, window, cx| open(id, window, cx), cx)
        })
        .collect();
    v_flex()
        .gap_3()
        .child(counted_heading(text("task.subtasks"), count, cx))
        .when(!rows.is_empty(), |section| {
            // The rows line their text up with the heading.
            section.child(v_flex().mx(rems(-0.625)).children(rows))
        })
}

fn row<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    part: &Task,
    data: &Workspace,
    open: F,
    cx: &App,
) -> impl IntoElement + use<F> {
    let theme = cx.theme();
    let (hover, ring) = (theme.list_hover, theme.ring);
    let owner = data.member(part.owner);
    let is_done = part.status == TaskStatus::Done;
    let label = format!(
        "{} {}, {}, {}",
        part.key,
        part.title,
        task_status_label(part, data),
        owner.map_or("", |owner| &owner.name),
    );
    h_flex()
        .id(("subtask", part.id.0))
        .test_support()
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_index(0)
        .min_h(rems(2.5))
        .px(rems(0.625))
        .py_1()
        .gap_3()
        .rounded(rems(0.75))
        .border_1()
        .border_color(theme.transparent)
        .cursor_pointer()
        .type_row()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_color(ring))
        .on_click(open)
        .child(StatusGlyph::of(part, data))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(2)
                .text_ellipsis()
                .when(is_done, |title| title.text_color(theme.muted_foreground))
                .child(SharedString::from(&part.title)),
        )
        .children(owner.map(|owner| PersonToken::new(owner).size(TokenSize::Small)))
}
