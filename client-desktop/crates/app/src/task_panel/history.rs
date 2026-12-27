//! Everything that happened to a task, folded away until someone asks.

use gpui_kit::{
    App, ClickEvent, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{MemberId, Moment, Task, Workspace};
use inupm_tasks::{change_sentence, first_name, past_sentence};
use inupm_ui::{
    Actor, TokenSize, TypeScale, more_button, rest_to_come_line, text, text_with, when_label,
};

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

/// What one row says.
type Entry = (MemberId, Moment, SharedString);

pub fn render<F: Fn(Extent, &mut App) + Clone + 'static>(
    task: &Task,
    extent: Extent,
    workspace: &Entity<Workspace>,
    set: F,
    cx: &App,
) -> impl IntoElement + use<F> {
    let data = workspace.read(cx);
    let is_far = data.is_on_server();
    let past = data.past_of(task.id);
    // A server tells how long it is once somebody opens it.
    let count = if is_far {
        past.map(|past| past.count)
    } else {
        Some(task.history.len())
    };
    let shown = match extent {
        Extent::Folded => 0,
        Extent::Recent => RECENT,
        Extent::All => usize::MAX,
    };
    let is_open = extent != Extent::Folded;
    let entries: Vec<Entry> = if is_far {
        let all = past.into_iter().filter(|_| is_open);
        let all = all.flat_map(|past| &past.items);
        all.map(|it| (it.by, it.at, past_sentence(it, data)))
            .collect()
    } else {
        let recent = task.history.iter().rev().take(shown);
        recent
            .map(|it| (it.by, it.at, change_sentence(it.by, &it.what, data)))
            .collect()
    };
    let entries: Vec<_> = entries.into_iter().map(|it| entry(it, data, cx)).collect();
    let show = |extent| {
        let set = set.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| set(extent, cx)
    };
    let more = past.filter(|past| is_open && !past.is_whole).map(|past| {
        let (id, workspace) = (task.id, workspace.clone());
        more_button(
            "more-history",
            text("history.load_more"),
            past.is_loading,
            data,
        )
        .border_color(cx.theme().border)
        .on_click(move |_, _, cx| {
            workspace.update(cx, |data, cx| {
                if data.load_more_history(id) {
                    cx.notify();
                }
            });
        })
    });
    v_flex()
        .id("task-history")
        .test_support()
        .gap_3()
        .child(h_flex().child(fold(is_open, count, show, cx)))
        .children(entries)
        .children((is_open && is_far && past.is_none()).then(|| rest_to_come_line(data, cx)))
        .children(more.map(|more| h_flex().child(more)))
        .when(
            is_open && !is_far && task.history.len() > shown,
            |history| {
                let count = task.history.len().to_string();
                let label = text_with("history.show_all", "count", &count);
                history.child(
                    h_flex().child(
                        Button::new("all-history")
                            .outline()
                            .border_color(cx.theme().border)
                            .label(label)
                            .on_click(show(Extent::All)),
                    ),
                )
            },
        )
}

fn fold<C: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    is_open: bool,
    count: Option<usize>,
    show: impl Fn(Extent) -> C,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    let (next, chevron) = if is_open {
        (Extent::Folded, IconName::ChevronDown)
    } else {
        (Extent::Recent, IconName::ChevronRight)
    };
    let title = text("history.title");
    let label = match count {
        Some(count) => format!("{title}, {count}").into(),
        None => title.clone(),
    };
    Button::new("toggle-history")
        .ghost()
        .ml(rems(-0.625))
        .px(rems(0.625))
        .aria_expanded(is_open)
        .accessibility_label(label)
        .child(
            h_flex()
                .gap_2()
                .type_row()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(count.map(|count| {
                    div()
                        .type_meta()
                        .tabular()
                        .text_color(muted)
                        .child(count.to_string())
                }))
                .child(Icon::new(chevron).xsmall().text_color(muted)),
        )
        .on_click(show(next))
}

fn entry((by, at, what): Entry, data: &Workspace, cx: &App) -> impl IntoElement + use<> {
    let who = if by == data.me() {
        text("history.you")
    } else {
        first_name(by, data)
    };
    let person = Actor::of(by, data);
    h_flex()
        .items_start()
        .gap_3()
        .type_row()
        .children(person.map(|person| person.token(TokenSize::Small)))
        .child(div().flex_1().min_w_0().child(format!("{who} {what}")))
        .child(
            div()
                .flex_none()
                .type_meta()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(when_label(at, data.now())),
        )
}
