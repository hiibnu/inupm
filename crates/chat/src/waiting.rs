//! The line above a field about messages that wait for their time.

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    TestSupportExt,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div,
};
use inupm_domain::{SendPlace, Workspace};
use inupm_ui::{TypeScale, plan_label, text, text_with, text_with_all};

use crate::host::{Ask, MessageHost};

/// Tells when the next message for this place goes out. Nothing if none waits.
pub fn waiting_line<V: MessageHost>(
    data: &Workspace,
    place: SendPlace,
    cx: &Context<V>,
) -> Option<impl IntoElement + use<V>> {
    let waiting = data.scheduled_for(place);
    let next = waiting.first()?;
    let at = plan_label(next.at, data.now());
    let words = match waiting.len() {
        _ if data.is_stuck(next) => text("later.stuck"),
        1 => text_with("later.one_waits", "at", &at),
        count => text_with_all(
            "later.many_wait",
            &[("count", &count.to_string()), ("at", &at)],
        ),
    };
    let ink = cx.theme().muted_foreground;
    Some(
        h_flex()
            .id("waiting-line")
            .test_support()
            .aria_label(words.clone())
            .px_3()
            .pb_2()
            .gap_2()
            .type_meta()
            .text_color(ink)
            .child(Icon::new(AppIcon::Clock).small())
            .child(div().min_w_0().truncate().child(words))
            .child(
                Button::new("show-scheduled")
                    .ghost()
                    .small()
                    .label(text("later.show"))
                    .on_click(cx.listener(|_, _, _, cx| V::ask(Ask::ShowScheduled, cx))),
            ),
    )
}
