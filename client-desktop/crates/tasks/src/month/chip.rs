//! A task in the calendar: a small card on its day, or a bar across several.

use gpui_kit::{
    App, AppContext, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex, tooltip::Tooltip},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Due, Task, TaskId, TaskStatus, Workspace};
use inupm_ui::{Elevation, StatusGlyph, TypeScale, moment_label};

use super::scale::{Detail, LOOSE};
use crate::{Scope, TasksView, board::DraggedTask, list::spoken, view::note_bounds};

/// Which part of a task a chip draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// All of it, or the end that the keyboard and the menus go by.
    Main,
    /// What a week shows of a task that ends in another one.
    Rest { week: u64 },
}

/// How a chip draws a task.
#[derive(Clone, Copy)]
pub struct Look {
    pub part: Part,
    pub detail: Detail,
    /// Whether the task begins and ends here, or goes on in another week.
    pub starts: bool,
    pub ends: bool,
}

impl Look {
    pub fn whole(detail: Detail) -> Self {
        Self {
            part: Part::Main,
            detail,
            starts: true,
            ends: true,
        }
    }
}

/// The task under the pointer while dragging.
struct DragChip(DraggedTask);

impl Render for DragChip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.0.workspace.read(cx);
        div()
            .w(rems(LOOSE))
            .children(data.task(self.0.id).map(|task| {
                chip(task, data, Detail::Title, cx)
                    .border_color(cx.theme().ring)
                    .floating(cx)
            }))
    }
}

impl TasksView {
    /// `settle` tells how far a task that was just dropped has come to rest.
    pub(super) fn render_chip(
        &self,
        id: TaskId,
        look: Look,
        settle: f32,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let Look { part, detail, .. } = look;
        let data = self.workspace.read(cx);
        let task = data.task(id)?;
        let theme = cx.theme();
        let is_selected = self.selected == Some(id);
        let can_move = data.can_change_task(id);
        let progress = if self.has_landed(id) { settle } else { 1. };
        let is_dragged = cx.has_active_drag() && self.dragging == Some(id);
        let hover = theme.muted_foreground.opacity(0.45);
        let name = SharedString::from(format!("{} {}", task.key, task.title));
        let dragged = DraggedTask {
            id,
            workspace: self.workspace.clone(),
        };
        Some(
            chip(task, data, detail, cx)
                .when(!look.starts, Styled::rounded_l_none)
                .when(!look.ends, Styled::rounded_r_none)
                .when(detail.has_title(), |chip| {
                    let muted = theme.muted_foreground;
                    let mark = move |icon| Icon::new(icon).xsmall().text_color(muted);
                    let waits = data.blockers(id).next().is_some();
                    let is_helping = self.scope == Scope::Mine && task.owner != data.me();
                    chip.children(waits.then(|| mark(AppIcon::Hourglass)))
                        .children(task.repeat().map(|_| mark(AppIcon::Repeat)))
                        .children(is_helping.then(|| mark(AppIcon::HandHelping)))
                })
                .id(match part {
                    Part::Main => ("calendar-task", id.0),
                    // No month has more than six weeks.
                    Part::Rest { week } => ("calendar-task-part", id.0 * 8 + week),
                })
                .test_support()
                .when(part == Part::Main, |chip| chip.role(Role::ListBoxOption))
                .aria_label(spoken(task, data))
                .aria_selected(is_selected)
                .raised(cx)
                .cursor_pointer()
                .map(|chip| {
                    if is_selected {
                        let chip = chip.border_color(theme.ring);
                        match part {
                            Part::Main => chip
                                .aria_active_descendant()
                                .child(note_bounds(&self.selected_bounds)),
                            Part::Rest { .. } => chip,
                        }
                    } else {
                        let start = self.start_ring(id, rems(0.5)).into_iter();
                        chip.hover(|style| style.border_color(hover))
                            .children(start.filter(|_| part == Part::Main))
                    }
                })
                .top(rems(0.25 * (1. - progress)))
                .opacity(if is_dragged {
                    0.4
                } else {
                    0.5 + 0.5 * progress
                })
                .when(!detail.has_title(), |chip| {
                    chip.tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
                })
                .on_click(cx.listener(move |this, _, window, cx| this.click(id, window, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.open_context_menu(id, event.position, window, cx);
                    }),
                )
                .when(can_move, |chip| {
                    chip.on_drag(dragged, |dragged, _, _, cx| {
                        let dragged = dragged.clone();
                        cx.new(|_| DragChip(dragged))
                    })
                }),
        )
    }
}

/// A task as a small card, at rest and while dragged.
fn chip(task: &Task, data: &Workspace, detail: Detail, cx: &App) -> gpui_kit::Div {
    let theme = cx.theme();
    let is_late = task.is_late(data.now());
    let time = task
        .due
        .filter(|due| detail.has_title() && due.time().is_some());
    let time_mark = |due: Due| {
        div()
            .flex_none()
            .tabular()
            .text_color(theme.muted_foreground)
            .child(moment_label(due.moment()))
    };
    let lines = detail.lines();
    let is_tall = lines > 1;
    let words: &str = match detail {
        Detail::Long | Detail::Tall | Detail::Title => &task.title,
        Detail::Key => &task.key,
        Detail::Number => task.key.rsplit('-').next().unwrap_or_default(),
        Detail::Status => "",
    };
    let is_small = matches!(detail, Detail::Number | Detail::Status);
    h_flex()
        .relative()
        .w_full()
        .min_w_0()
        .h(rems(detail.height()))
        .when(is_tall, |chip| chip.items_start().pt(rems(0.25)))
        .px(rems(if is_small { 0.25 } else { 0.4375 }))
        .gap(rems(if is_small { 0.25 } else { 0.375 }))
        .when(detail == Detail::Status, Styled::justify_center)
        .rounded(rems(0.5))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .type_meta()
        .font_weight(FontWeight::MEDIUM)
        .map(|chip| {
            if is_late {
                chip.text_color(theme.danger)
            } else if task.status == TaskStatus::Done {
                chip.text_color(theme.muted_foreground)
            } else {
                chip
            }
        })
        .child(StatusGlyph::of(task, data))
        .children(time.filter(|_| !is_tall).map(time_mark))
        .when(!words.is_empty(), |chip| {
            chip.child(div().flex_1().min_w_0().map(|it| {
                match time.filter(|_| is_tall) {
                    // The time takes the last line.
                    Some(due) => it
                        .child(
                            div()
                                .line_clamp(lines - 1)
                                .text_ellipsis()
                                .child(SharedString::from(&task.title)),
                        )
                        .child(time_mark(due)),
                    None if is_tall => it
                        .line_clamp(lines)
                        .text_ellipsis()
                        .child(SharedString::from(&task.title)),
                    None => it
                        .truncate()
                        .tabular()
                        .child(SharedString::from(words.to_owned())),
                }
            }))
        })
}
