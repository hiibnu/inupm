//! Everything that happened to a task, folded away until someone asks.

use gpui_kit::{
    App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled,
    TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Change, Task, Workspace};
use inupm_tasks::{change_sentence, first_name};
use inupm_ui::{Actor, TokenSize, TypeScale, text, text_with, when_label};

/// Older entries wait behind a button, because their number has no limit.
const RECENT: usize = 10;

/// How much of the history is on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Extent {
    #[default]
    Folded,
    Recent,
    All,
}

pub fn render<F: Fn(Extent, &mut App) + Clone + 'static>(
    task: &Task,
    extent: Extent,
    data: &Workspace,
    set: F,
    cx: &App,
) -> impl IntoElement + use<F> {
    let count = task.history.len();
    let shown = match extent {
        Extent::Folded => 0,
        Extent::Recent => RECENT,
        Extent::All => count,
    };
    let muted = cx.theme().muted_foreground;
    let is_open = extent != Extent::Folded;
    let show = |extent| {
        let set = set.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| set(extent, cx)
    };
    let next = if is_open {
        Extent::Folded
    } else {
        Extent::Recent
    };
    let chevron = if is_open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let entries = task.history.iter().rev().take(shown);
    let entries: Vec<_> = entries.map(|change| entry(change, data, cx)).collect();
    v_flex()
        .id("task-history")
        .test_support()
        .gap_3()
        .child(
            h_flex().child(
                Button::new("toggle-history")
                    .ghost()
                    .ml(rems(-0.625))
                    .px(rems(0.625))
                    .aria_expanded(is_open)
                    .accessibility_label(format!("{}, {count}", text("history.title")))
                    .child(
                        h_flex()
                            .gap_2()
                            .type_row()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(text("history.title")),
                            )
                            .child(
                                div()
                                    .type_meta()
                                    .tabular()
                                    .text_color(muted)
                                    .child(count.to_string()),
                            )
                            .child(Icon::new(chevron).xsmall().text_color(muted)),
                    )
                    .on_click(show(next)),
            ),
        )
        .children(entries)
        .when(is_open && count > shown, |history| {
            let label = text_with("history.show_all", "count", &count.to_string());
            history.child(
                h_flex().child(
                    Button::new("all-history")
                        .outline()
                        .border_color(cx.theme().border)
                        .label(label)
                        .on_click(show(Extent::All)),
                ),
            )
        })
}

fn entry(change: &Change, data: &Workspace, cx: &App) -> impl IntoElement + use<> {
    let who = if change.by == data.me() {
        text("history.you")
    } else {
        first_name(change.by, data)
    };
    let person = Actor::of(change.by, data);
    h_flex()
        .items_start()
        .gap_3()
        .type_row()
        .children(person.map(|person| person.token(TokenSize::Small)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(format!("{who} {}", change_sentence(change, data))),
        )
        .child(
            div()
                .flex_none()
                .type_meta()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(when_label(change.at, data.now())),
        )
}
