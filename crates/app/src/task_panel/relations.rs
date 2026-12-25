//! The tasks that a task has to do with, in its panel.

use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Relation, Task, TaskStatus, Workspace};
use inupm_tasks::TaskAction;
use inupm_ui::{StatusGlyph, Tools, TypeScale, task_status_label, text, text_with};

use super::{TaskPanel, heading};

/// Each kind under its name. Without any, one quiet button asks for the first.
pub fn render(
    task: &Task,
    data: &Workspace,
    cx: &Context<TaskPanel>,
) -> Option<impl IntoElement + use<>> {
    let relations = data.relations(task.id);
    let can_change = data.can_change_task(task.id);
    if relations.is_empty() && !can_change {
        return None;
    }
    let relate = cx.listener(|this: &mut TaskPanel, _, window, cx| {
        this.act(TaskAction::Relate, window, cx);
    });
    let section = v_flex().id("task-relations").test_support().gap_3();
    let muted = cx.theme().muted_foreground;
    if relations.is_empty() {
        let ask = section.child(
            h_flex().child(
                Button::new("relate-task")
                    .ghost()
                    .ml(rems(-0.625))
                    .px(rems(0.625))
                    .text_color(muted)
                    .icon(AppIcon::Link2)
                    .label(text("relation.menu"))
                    .on_click(relate),
            ),
        );
        return Some(ask);
    }
    let groups = Relation::ALL.into_iter().filter_map(|kind| {
        let rows: Vec<_> = relations
            .iter()
            .filter(|(relation, _)| *relation == kind)
            .map(|(_, other)| {
                let can_change = can_change && data.can_change_task(other.id);
                row(other, can_change, data, cx)
            })
            .collect();
        (!rows.is_empty()).then(|| {
            v_flex()
                .gap_0p5()
                .child(
                    div()
                        .type_meta()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted)
                        .child(relation_label(kind)),
                )
                // The rows line their text up with the heading.
                .child(v_flex().mx(rems(-0.625)).children(rows))
        })
    });
    let section = section
        .child(
            h_flex()
                .justify_between()
                .child(heading(text("relation.title")))
                .children(can_change.then(|| {
                    Button::new("relate-task")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .accessibility_label(text("relation.menu"))
                        .tooltip(text("relation.menu"))
                        .on_click(relate)
                })),
        )
        .children(groups);
    Some(section)
}

pub fn relation_label(relation: Relation) -> SharedString {
    text(match relation {
        Relation::BlockedBy => "relation.blocked_by",
        Relation::Blocks => "relation.blocks",
        Relation::Related => "relation.related",
    })
}

fn row(
    other: &Task,
    can_change: bool,
    data: &Workspace,
    cx: &Context<TaskPanel>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
    let id = other.id;
    let group = SharedString::from(format!("relation-{}", id.0));
    let label = format!(
        "{} {}, {}",
        other.key,
        other.title,
        task_status_label(other, data)
    );
    let remove = Button::new(("remove-relation", id.0))
        .ghost()
        .small()
        .size(rems(1.75))
        .icon(AppIcon::Unlink)
        .accessibility_label(text_with("relation.remove", "key", &other.key))
        .tooltip(text_with("relation.remove", "key", &other.key))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.unrelate(id, window, cx);
        }));
    h_flex()
        .group(group.clone())
        .relative()
        .w_full()
        .child(
            h_flex()
                .id(("relation", id.0))
                .test_support()
                .role(Role::Button)
                .aria_label(label)
                .focusable()
                .tab_index(0)
                .flex_1()
                .min_w_0()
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    TaskPanel::visit(&this.shell, id, window, cx);
                }))
                .child(StatusGlyph::of(other, data))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2)
                        .text_ellipsis()
                        .when(other.status == TaskStatus::Done, |title| {
                            title.text_color(muted)
                        })
                        .child(SharedString::from(&other.title)),
                )
                .child(
                    div()
                        .flex_none()
                        .type_meta()
                        .tabular()
                        .text_color(muted)
                        .child(SharedString::from(&other.key)),
                ),
        )
        .children(can_change.then(|| Tools::new(("relation-tools", id.0), group, remove)))
}
