//! One goal in the right panel: how it goes, what it consists of, and what was
//! said about it.

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    WeakEntity, Window,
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
use inupm_chat::TaskSlip;
use inupm_domain::{CheckIn, Goal, GoalId, KeyResult, ProjectId, Task, Workspace};
use inupm_ui::{
    PersonToken, ProgressLine, Reach, TokenSize, Tools, TypeScale, decimal_mark, goal_status_mark,
    person_link, quarter_label, result_label, text, text_with, text_with_all, when_label,
};

use crate::{Shell, pages::fact};

pub fn render(
    id: GoalId,
    workspace: &Entity<Workspace>,
    shell: &WeakEntity<Shell>,
    scroll: &ScrollHandle,
    cx: &App,
) -> AnyElement {
    let data = workspace.read(cx);
    let Some(goal) = data.goal(id) else {
        return div().into_any_element();
    };
    let results = goal.plan.results.iter();
    let results = results.map(|result| render_result(goal, result, data, cx));
    div()
        .id("goal-panel")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(
            v_flex()
                .px_6()
                .pb_6()
                .gap_6()
                .child(render_top(goal, data, shell, cx))
                .child(
                    v_flex()
                        .gap_4()
                        .child(heading("goal.results"))
                        .children(results),
                )
                .child(render_links(goal, data, shell, cx))
                .child(render_history(goal, data, shell, cx))
                .child(render_ways(id, shell, cx)),
        )
        .into_any_element()
}

fn heading(words: &str) -> Div {
    div()
        .type_row()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text(words))
}

/// Lets the shell do something once this panel is no longer in use.
fn tell(
    shell: &WeakEntity<Shell>,
    then: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + Clone + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let shell = shell.clone();
    move |_, window, cx| {
        // An error means the window closed.
        _ = shell.update(cx, |shell, cx| then(shell, window, cx));
    }
}

fn render_top(
    goal: &Goal,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let id = goal.id;
    let percent = data.goal_progress(goal);
    let owner = data.member(goal.plan.owner).map(|owner| {
        let words = h_flex()
            .gap_2()
            .child(PersonToken::new(owner).size(TokenSize::Small))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(&owner.name)),
            );
        person_link("goal-owner", owner, Reach::Keyboard, words, cx)
    });
    v_flex()
        .gap_5()
        .child(
            div()
                .type_title()
                .child(SharedString::from(&goal.plan.title)),
        )
        .child(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .justify_between()
                        .child(goal_status_mark(goal.status(), cx))
                        .child(
                            div()
                                .type_row()
                                .tabular()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{percent}%")),
                        ),
                )
                .child(ProgressLine::new(percent)),
        )
        .child(
            v_flex()
                .gap_3()
                .children(owner.map(|owner| fact(text("goal.owner"), owner, cx).items_center()))
                .child(fact(
                    text("goal.quarter"),
                    quarter_label(goal.plan.quarter),
                    cx,
                )),
        )
        .child(
            Button::new("goal-check-in")
                .primary()
                .large()
                .label(text("goal.check_in"))
                .on_click(tell(shell, move |shell, window, cx| {
                    shell.check_in(id, window, cx);
                })),
        )
}

fn render_result(
    goal: &Goal,
    result: &KeyResult,
    data: &Workspace,
    cx: &App,
) -> impl IntoElement + use<> {
    v_flex()
        .gap_2()
        .child(div().type_row().child(SharedString::from(&result.title)))
        .child(ProgressLine::new(data.result_progress(goal, result)))
        .child(
            div()
                .type_meta()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(result_label(goal, result, data)),
        )
}

fn render_links(
    goal: &Goal,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let id = goal.id;
    let muted = cx.theme().muted_foreground;
    let projects = goal.plan.projects.iter();
    let projects: Vec<_> = projects
        .filter_map(|project| data.project(*project))
        .map(|project| project_row(project.id, (&project.name).into(), shell))
        .collect();
    let tasks: Vec<_> = goal
        .plan
        .tasks
        .iter()
        .filter_map(|task| data.task(*task))
        .filter(|task| !data.is_private_task(task.id))
        .map(|task| task_row(id, task, data, shell))
        .collect();
    let is_empty = projects.is_empty() && tasks.is_empty();
    let link = Button::new("link-goal-task")
        .ghost()
        .small()
        .icon(IconName::Plus)
        .accessibility_label(text("goal.link_task"))
        .tooltip(text("goal.link_task"))
        .on_click(tell(shell, move |shell, window, cx| {
            shell.open_goal_link(id, window, cx);
        }));
    v_flex()
        .id("goal-links")
        .gap_3()
        .child(
            h_flex()
                .justify_between()
                .child(heading("goal.links"))
                .child(link),
        )
        .children((!projects.is_empty()).then(|| h_flex().flex_wrap().gap_1().children(projects)))
        .children(tasks)
        .when(is_empty, |links| {
            links.child(
                div()
                    .type_row()
                    .text_color(muted)
                    .child(text("goal.no_links")),
            )
        })
}

fn project_row(
    project: ProjectId,
    name: SharedString,
    shell: &WeakEntity<Shell>,
) -> impl IntoElement + use<> {
    Button::new(("goal-to-project", project.0))
        .ghost()
        .ml(rems(-0.625))
        .px(rems(0.625))
        .icon(AppIcon::FolderKanban)
        .label(name)
        .on_click(tell(shell, move |shell, window, cx| {
            shell.open_tasks(inupm_domain::Scope::Project(project), window, cx);
        }))
}

fn task_row(
    goal: GoalId,
    task: &Task,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
) -> impl IntoElement + use<> {
    let id = task.id;
    let group = SharedString::from(format!("goal-task-{}", id.0));
    let open = shell.clone();
    let slip =
        TaskSlip::new(task, data.member(task.owner), data).on_open(move |task, window, cx| {
            // An error means the window closed.
            _ = open.update(cx, |shell, cx| shell.visit_task(task, window, cx));
        });
    let label = text_with("goal.unlink_task", "key", &task.key);
    let unlink = Button::new(("unlink-goal-task", id.0))
        .ghost()
        .small()
        .size(rems(1.75))
        .icon(AppIcon::Unlink)
        .accessibility_label(label.clone())
        .tooltip(label)
        .on_click(tell(shell, move |shell, window, cx| {
            shell.unlink_goal_task(goal, id, window, cx);
        }));
    h_flex()
        .group(group.clone())
        .gap_1()
        .child(div().flex_1().min_w_0().child(slip))
        .child(Tools::new(("goal-task-tools", id.0), group, unlink))
}

fn render_history(
    goal: &Goal,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let news: Vec<_> = goal
        .check_ins()
        .map(|news| render_news(goal, news, data, shell, cx))
        .collect();
    let is_empty = news.is_empty();
    v_flex()
        .gap_4()
        .child(heading("goal.history"))
        .children(news)
        .when(is_empty, |history| {
            history.child(
                div()
                    .type_row()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("goal.no_history")),
            )
        })
}

fn render_news(
    goal: &Goal,
    news: &CheckIn,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let by = data.member(news.by);
    let group = SharedString::from(format!("goal-news-{}", news.id.0));
    let moved = news.values.iter().filter_map(|(id, now)| {
        let result = goal.plan.results.iter().find(|it| it.id == *id)?;
        let before = goal.values_before(news.id, *id)?.label(decimal_mark());
        let now = now.label(decimal_mark());
        let parts = [("name", &*result.title), ("from", &before), ("to", &now)];
        Some(text_with_all("goal.moved", &parts))
    });
    let moved: Vec<_> = moved.collect();
    let (goal, id) = (goal.id, news.id);
    let remove = (news.by == data.me()).then(|| {
        let remove = Button::new(("delete-check-in", id.0))
            .ghost()
            .small()
            .size(rems(1.75))
            .icon(AppIcon::Trash)
            .accessibility_label(text("goal.delete_check_in"))
            .tooltip(text("goal.delete_check_in"))
            .on_click(tell(shell, move |shell, window, cx| {
                shell.delete_check_in(goal, id, window, cx);
            }));
        Tools::new(("check-in-tools", id.0), group.clone(), remove)
    });
    h_flex()
        .id(("check-in", id.0))
        .test_support()
        .group(group)
        .relative()
        .items_start()
        .gap_3()
        .children(by.map(|by| PersonToken::new(by).size(TokenSize::Small)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .type_row()
                        .children(by.map(|by| {
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(SharedString::from(by.first_name()))
                        }))
                        .child(
                            div()
                                .flex_none()
                                .type_meta()
                                .tabular()
                                .text_color(muted)
                                .child(when_label(news.at, data.now())),
                        ),
                )
                .child(goal_status_mark(Some(news.status), cx))
                .when(!news.note.is_empty(), |entry| {
                    entry.child(div().type_row().child(SharedString::from(&news.note)))
                })
                .children(
                    moved
                        .into_iter()
                        .map(|words| div().type_meta().tabular().text_color(muted).child(words)),
                ),
        )
        .children(remove)
}

fn render_ways(id: GoalId, shell: &WeakEntity<Shell>, cx: &App) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let button = |name: &'static str, icon, label: &str| {
        Button::new(name)
            .ghost()
            .px(rems(0.625))
            .text_color(muted)
            .icon(icon)
            .label(text(label))
    };
    h_flex()
        .ml(rems(-0.625))
        .gap_1()
        .child(
            button("edit-goal", AppIcon::Pencil, "goal.edit").on_click(tell(
                shell,
                move |shell, window, cx| {
                    shell.edit_goal(id, window, cx);
                },
            )),
        )
        .child(
            button("delete-goal", AppIcon::Trash, "goal.delete").on_click(tell(
                shell,
                move |shell, window, cx| {
                    shell.delete_goal(id, window, cx);
                },
            )),
        )
}
