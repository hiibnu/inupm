//! What a rule did or would do, one line per deed.

use gpui_kit::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, TestSupportExt,
    component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex},
    div, rems,
};
use inupm_domain::{Effect, Failure, RuleId, RulePlan, Workspace};
use inupm_ui::{TypeScale, text, text_with};

use super::words::{condition_words, effect_words, failure_words, subject_words};

/// One line with a mark: done, or left out.
fn step(is_done: bool, words: SharedString, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (icon, ink) = if is_done {
        (IconName::Check, theme.success)
    } else {
        (IconName::Minus, theme.muted_foreground)
    };
    h_flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .pt(rems(0.1875))
                .child(Icon::new(icon).xsmall().text_color(ink)),
        )
        .child(div().flex_1().min_w_0().child(words))
        .into_any_element()
}

pub fn steps(
    deeds: &[Result<Effect, Failure>],
    data: &Workspace,
    cx: &App,
) -> impl IntoElement + use<> {
    v_flex()
        .gap_1p5()
        .type_row()
        .children(deeds.iter().map(|deed| match deed {
            Ok(effect) => step(true, effect_words(effect, data), cx),
            Err(failure) => step(false, failure_words(*failure), cx),
        }))
}

/// What the rule would do right now. Nothing of it happens. `runner` is somebody
/// else as whom it runs, because this only knows what the current member may do.
pub fn rehearsal(
    plan: &RulePlan,
    rule: Option<RuleId>,
    runner: Option<&str>,
    data: &Workspace,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let quiet = |words: SharedString| div().type_meta().text_color(muted).child(words);
    let card = v_flex()
        .id("rule-rehearsal")
        .test_support()
        .p_4()
        .gap_3()
        .rounded(rems(1.))
        .bg(theme.muted);
    let Some(shown) = data.rehearse(plan, rule) else {
        return card.child(quiet(text("rule.nothing_to_try")));
    };
    let about = subject_words(shown.subject, data);
    let about = if shown.is_real {
        text_with("rule.try_with", "subject", &about)
    } else {
        text_with("rule.try_as_if", "subject", &about)
    };
    let missed = plan.conditions.iter().zip(&shown.conditions);
    let missed: Vec<_> = missed
        .filter(|(_, holds)| !**holds)
        .map(|(condition, _)| {
            let words = condition_words(*condition, data);
            step(
                false,
                text_with("rule.does_not_hold", "condition", &words),
                cx,
            )
        })
        .collect();
    let card = card.child(
        v_flex()
            .gap_1()
            .child(
                div()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text("rule.try_title")),
            )
            .child(quiet(about)),
    );
    let card = if missed.is_empty() {
        card.child(steps(&shown.deeds, data, cx))
    } else {
        card.child(v_flex().gap_1p5().type_row().children(missed))
            .child(quiet(text("rule.would_wait")))
    };
    let runner = runner.map(|name| quiet(text_with("rule.try_as_you", "person", name)));
    card.children(runner)
        .child(quiet(text("rule.nothing_changes")))
}
