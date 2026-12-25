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
use inupm_domain::{Outcome, Rule, RuleId, RuleSubject, Run, Workspace};
use inupm_ui::{Actor, TypeScale, text, text_with, when_label};

use super::{
    rehearsal::{rehearsal, steps},
    words::{home_name, rule_sentence, subject_words},
};
use crate::{Shell, pages::fact};

/// How many runs the panel lists.
const MOST_RUNS: usize = 20;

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
                .child(rehearsal(&rule.plan, data, cx))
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
    let state = text(if rule.is_on { "rule.on" } else { "rule.off" });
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
                .child(fact(text("rule.made_by"), made, cx)),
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
    let is_empty = runs.is_empty();
    v_flex()
        .gap_4()
        .child(
            div()
                .type_row()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text("rule.history")),
        )
        .children(runs)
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
    let leads = match subject {
        RuleSubject::Task(id) => data.task(id).is_some(),
        RuleSubject::Message(path) => data.readable(path).is_some(),
        RuleSubject::Person(..) | RuleSubject::Clock(_) => false,
    };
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
