//! One rule in the right panel: what it says, what it would do now, and what it
//! did.

use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity,
    Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable,
        button::{Button, ButtonVariants},
        h_flex,
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Outcome, Rule, RuleId, RuleRest, Run, RunsHere, Workspace};
use inupm_protocol::limits;
use inupm_ui::{Actor, TypeScale, rest_to_come_line, text, text_with, when_label};

use super::{
    rehearsal::{rehearsal, steps},
    words::{home_name, leads_somewhere, rest_words, rule_sentence, runner_name, subject_words},
};
use crate::{Shell, pages::fact};

/// How many runs the panel lists. A server sends no more either.
const MOST_RUNS: usize = limits::RULE_RUNS;

pub fn render(
    id: RuleId,
    workspace: &Entity<Workspace>,
    shell: &WeakEntity<Shell>,
    scroll: &ScrollHandle,
    cx: &App,
) -> AnyElement {
    let data = workspace.read(cx);
    let Some(rule) = data.rule(id) else {
        return div().into_any_element();
    };
    let runner = runner_name(rule, data).filter(|_| rule.runs_as != data.me());
    div()
        .id("rule-panel")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(
            v_flex()
                .px_6()
                .pb_6()
                .gap_6()
                .child(render_top(rule, data, shell, cx))
                .children(render_rest(rule, data, shell, cx))
                .child(rehearsal(&rule.plan, Some(id), runner.as_deref(), data, cx))
                .child(render_runs(rule, data, shell, cx))
                .children(render_ways(rule, data, shell, cx)),
        )
        .into_any_element()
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
    rule: &Rule,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let id = rule.id;
    let name = SharedString::from(&rule.plan.name);
    let by = Actor::of(rule.by, data).map_or_default(|by| by.name());
    let made = format!("{by}, {}", when_label(rule.at, data.now()));
    let shell = shell.clone();
    let switch = Switch::new("rule-panel-switch")
        .checked(rule.is_on)
        .disabled(!data.can_make_rules(rule.plan.home))
        .accessibility_label(text_with("rule.switch", "name", &name))
        .on_change(move |is_on: &bool, window, cx| {
            let is_on = *is_on;
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| shell.switch_rule(id, is_on, window, cx));
        });
    let state = text(if !rule.is_on {
        "rule.off"
    } else if data.rule_rest(rule).is_some() {
        "rule.rests"
    } else {
        "rule.on"
    });
    let runner = runner_name(rule, data).map(|name| fact(text("rule.runs_as"), name, cx));
    v_flex()
        .gap_5()
        .child(div().type_title().child(name))
        .child(div().type_message().child(rule_sentence(&rule.plan, data)))
        .child(
            v_flex()
                .gap_3()
                .child(fact(
                    text("rule.state"),
                    h_flex().gap_3().child(switch).child(state),
                    cx,
                ))
                .child(fact(
                    text("rule.in_place"),
                    home_name(rule.plan.home, data),
                    cx,
                ))
                .child(fact(text("rule.made_by"), made, cx))
                .children(runner),
        )
}

/// Why it does nothing although it is on, and the way out.
fn render_rest(
    rule: &Rule,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let words = rest_words(rule, data).filter(|_| rule.is_on)?;
    let id = rule.id;
    let can_wake =
        data.can_make_rules(rule.plan.home) && data.rule_rest(rule) != Some(RuleRest::Archived);
    let wake = can_wake.then(|| {
        let button = Button::new("run-as-me")
            .outline()
            .border_color(cx.theme().border)
            .label(text("rule.run_as_me"))
            .on_click(tell(shell, move |shell, window, cx| {
                shell.run_rule_as_me(id, window, cx);
            }));
        v_flex()
            .gap_3()
            .child(
                div()
                    .type_meta()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("rule.run_as_me_hint")),
            )
            .child(h_flex().child(button))
    });
    Some(
        v_flex()
            .id("rule-rest")
            .test_support()
            .p_4()
            .gap_2()
            .rounded(rems(1.))
            .bg(cx.theme().muted)
            .child(div().type_row().child(words))
            .children(wake),
    )
}

fn render_runs(
    rule: &Rule,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let runs = data.runs_of(rule.id).take(MOST_RUNS);
    let runs: Vec<_> = runs.map(|run| render_run(run, data, shell, cx)).collect();
    let here = data.runs_here(rule.id);
    let to_come = (here != RunsHere::All).then(|| rest_to_come_line(data, cx));
    let is_empty = runs.is_empty() && to_come.is_none();
    v_flex()
        .gap_4()
        .child(
            div()
                .type_row()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text("rule.history")),
        )
        .children(runs)
        .children(to_come)
        .when(is_empty, |history| {
            history.child(
                div()
                    .type_row()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("rule.never_ran")),
            )
        })
}

fn render_run(
    run: &Run,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (muted, ring, link) = (theme.muted_foreground, theme.ring, theme.link);
    let subject = run.subject;
    let words = subject_words(subject, data);
    let leads = leads_somewhere(subject, data);
    let about = div()
        .id(("run-subject", run.id.0))
        .test_support()
        .type_row()
        .font_weight(FontWeight::MEDIUM)
        .child(words.clone())
        .when(leads, |about| {
            about
                .role(gpui_kit::Role::Link)
                .aria_label(words)
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .rounded(rems(0.375))
                .hover(move |style| style.text_color(link))
                .focus_visible(move |style| style.text_color(ring))
                .on_click(tell(shell, move |shell, window, cx| {
                    shell.visit_rule_subject(subject, window, cx);
                }))
        });
    let did = match &run.outcome {
        Outcome::Did(deeds) => steps(deeds, data, cx).into_any_element(),
        Outcome::Stopped => div()
            .type_row()
            .text_color(theme.warning)
            .child(text("rule.stopped"))
            .into_any_element(),
    };
    v_flex()
        .id(("run", run.id.0))
        .test_support()
        .gap_1p5()
        .child(
            div()
                .type_meta()
                .tabular()
                .text_color(muted)
                .child(when_label(run.at, data.now())),
        )
        .child(about)
        .child(did)
}

fn render_ways(
    rule: &Rule,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    if !data.may(inupm_domain::Permission::MakeRules) {
        return None;
    }
    let id = rule.id;
    let muted = cx.theme().muted_foreground;
    let button = |name: &'static str, icon, label: &str| {
        Button::new(name)
            .ghost()
            .px(rems(0.625))
            .text_color(muted)
            .icon(icon)
            .label(text(label))
    };
    let edit = data.can_make_rules(rule.plan.home).then(|| {
        button("edit-rule", AppIcon::Pencil, "rule.edit").on_click(tell(
            shell,
            move |shell, window, cx| {
                shell.edit_rule(id, window, cx);
            },
        ))
    });
    let delete = button("delete-rule", AppIcon::Trash, "rule.delete").on_click(tell(
        shell,
        move |shell, window, cx| {
            shell.delete_rule(id, window, cx);
        },
    ));
    Some(
        h_flex()
            .ml(rems(-0.625))
            .gap_1()
            .children(edit)
            .child(delete),
    )
}
