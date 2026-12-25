//! What a goal is called and how it goes, in words, colours, and one bar.

use gpui_kit::{
    App, FontWeight, Hsla, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex},
    div, relative, rems,
};
use inupm_domain::{Goal, GoalStatus, KeyResult, Measure, Quarter, Workspace};

use crate::{Tint, TypeScale, decimal_mark, text, text_with_all};

pub fn quarter_label(quarter: Quarter) -> SharedString {
    let (number, year) = (quarter.number.to_string(), quarter.year.to_string());
    text_with_all("goal.quarter_name", &[("number", &number), ("year", &year)])
}

/// Without a check-in nobody has said how a goal goes.
pub fn goal_status_label(status: Option<GoalStatus>) -> SharedString {
    text(match status {
        Some(GoalStatus::OnTrack) => "goal.on_track",
        Some(GoalStatus::AtRisk) => "goal.at_risk",
        Some(GoalStatus::Behind) => "goal.behind",
        None => "goal.no_status",
    })
}

pub fn goal_status_icon(status: Option<GoalStatus>) -> AppIcon {
    match status {
        Some(GoalStatus::OnTrack) => AppIcon::TrendingUp,
        Some(GoalStatus::AtRisk) => AppIcon::TriangleAlert,
        Some(GoalStatus::Behind) => AppIcon::TrendingDown,
        None => AppIcon::CircleDot,
    }
}

pub fn goal_status_tint(status: Option<GoalStatus>, cx: &App) -> Tint {
    let theme = cx.theme();
    let ink = match status {
        Some(GoalStatus::OnTrack) => theme.success,
        Some(GoalStatus::AtRisk) => theme.warning,
        Some(GoalStatus::Behind) => theme.danger,
        None => theme.muted_foreground,
    };
    Tint {
        fill: ink.opacity(0.12),
        ink,
    }
}

/// How people say a goal goes, as a picture and a word.
pub fn goal_status_mark(status: Option<GoalStatus>, cx: &App) -> impl IntoElement + use<> {
    let tint = goal_status_tint(status, cx);
    h_flex()
        .flex_none()
        .gap_1p5()
        .type_meta()
        .font_weight(FontWeight::MEDIUM)
        .text_color(tint.ink)
        .child(Icon::new(goal_status_icon(status)).small())
        .child(goal_status_label(status))
}

/// Where a result stands, such as "6 dari 12 gudang".
pub fn result_label(goal: &Goal, result: &KeyResult, data: &Workspace) -> SharedString {
    match &result.measure {
        Measure::Number { from, to, unit } => {
            // "41 of 25" says nothing about a number that should fall.
            let key = if to < from {
                "goal.falls"
            } else {
                "goal.stands"
            };
            let now = goal.value(result).unwrap_or(*from).label(decimal_mark());
            let to = to.label(decimal_mark());
            let words = text_with_all(key, &[("now", &now), ("to", &to)]);
            if unit.is_empty() {
                words
            } else {
                format!("{words} {unit}").into()
            }
        }
        Measure::Tasks => {
            let (done, all) = data.goal_task_count(goal);
            let (done, all) = (done.to_string(), all.to_string());
            text_with_all("goal.tasks_done", &[("done", &done), ("all", &all)])
        }
    }
}

/// What is still open. The surfaces below it are as pale as a muted fill.
fn track(ink: Hsla) -> Hsla {
    ink.opacity(0.22)
}

/// How far something is. The number stands next to it, never only the bar.
#[derive(IntoElement)]
pub struct ProgressLine {
    percent: u32,
}

impl ProgressLine {
    pub fn new(percent: u32) -> Self {
        Self { percent }
    }
}

impl RenderOnce for ProgressLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let fill = if self.percent >= 100 {
            theme.success
        } else {
            theme.primary
        };
        // A percent always fits.
        let share = f32::from(u8::try_from(self.percent.min(100)).unwrap_or(100)) / 100.;
        div()
            .w_full()
            .h(rems(0.375))
            .rounded_full()
            .overflow_hidden()
            .bg(track(theme.muted_foreground))
            .child(
                div()
                    .h_full()
                    .w(relative(share))
                    .rounded_full()
                    .bg(fill.opacity(0.8)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::{color, contrast};

    /// Muted ink on the surfaces of a page and of a raised card.
    #[test]
    fn the_rest_of_a_line_can_be_seen() {
        for (ink, surfaces) in [
            (0x005F_637A, [0x00FF_FFFF, 0x00F3_F4F9]),
            (0x00A6_AABF, [0x001D_1F2A, 0x0027_2A37]),
        ] {
            for surface in surfaces.map(color) {
                let line = surface.blend(track(color(ink)));
                assert!(contrast(line, surface) >= 1.25);
            }
        }
    }
}
