//! What all deals are worth together.

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    component::{ActiveTheme, h_flex, v_flex},
    div, rems,
};
use inupm_protocol::{Deal, DealStage, sales::win_rate};
use inupm_ui::{TypeScale, text, text_count};

use super::value_label;

/// The deals of one stage together.
#[derive(Clone, Copy, Default)]
pub struct Sum {
    pub count: u64,
    pub value: i64,
}

impl Sum {
    pub fn of(deals: &[Deal], is_in: impl Fn(DealStage) -> bool) -> Self {
        let deals = deals.iter().filter(|it| is_in(it.facts.stage));
        deals.fold(Self::default(), |sum, it| Self {
            count: sum.count + 1,
            value: sum.value.saturating_add(it.facts.value),
        })
    }

    pub fn label(self) -> SharedString {
        text_count("sales.one_deal", "sales.deals", self.count)
    }
}

/// The four numbers on top.
pub fn render_numbers(deals: &[Deal], cx: &App) -> impl IntoElement + use<> {
    let open = Sum::of(deals, DealStage::is_open);
    let won = Sum::of(deals, |it| it == DealStage::Won);
    let lost = Sum::of(deals, |it| it == DealStage::Lost);
    let rate = win_rate(won.count, lost.count);
    let rate = rate.map_or_else(|| "–".into(), |it| SharedString::from(format!("{it}%")));
    let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
    let all = [
        ("sales-open", "sales.open", value_label(open.value)),
        ("sales-won", "sales.won_value", value_label(won.value)),
        ("sales-rate", "sales.rate", rate),
        ("sales-count", "sales.active", open.count.to_string().into()),
    ];
    let tiles = all.map(|(id, name, value)| {
        v_flex()
            .id(id)
            .test_support()
            .role(Role::Note)
            .aria_label(format!("{}: {value}", text(name)))
            .flex_1()
            .min_w(rems(11.))
            .p_4()
            .gap_1()
            .rounded(rems(1.))
            .border_1()
            .border_color(border)
            .child(div().type_meta().text_color(muted).child(text(name)))
            .child(div().type_heading().tabular().child(value))
    });
    h_flex().flex_wrap().px_3().gap_3().children(tiles)
}
