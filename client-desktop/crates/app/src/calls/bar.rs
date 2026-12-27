//! The call in the title bar while its page is out of sight.

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div, rems,
};
use inupm_domain::Workspace;
use inupm_media::Line;
use inupm_ui::{AvatarStack, Elevation, PersonToken, TokenSize, TypeScale, text};

use super::{LeaveCall, ToggleMute, call_time, line_words};
use crate::Shell;

const FACES: usize = 3;

pub fn call_bar(data: &Workspace, line: Option<Line>, cx: &Context<Shell>) -> Option<AnyElement> {
    let call = data.my_call()?;
    let me = call.caller(data.me())?;
    let theme = cx.theme();
    let title: SharedString = data.call_title(call.id)?.into();
    let time = line_words(line).unwrap_or_else(|| call_time(call, data));
    let others = call.people.iter().filter(|it| it.member != data.me());
    let others: Vec<_> = others.filter_map(|it| data.member(it.member)).collect();
    let faces: Vec<_> = others
        .iter()
        .take(FACES)
        .map(|member| PersonToken::new(member).size(TokenSize::Small))
        .collect();
    let more = others.len() - faces.len();
    let go = h_flex()
        .id("call-bar")
        .test_support()
        .role(Role::Button)
        .aria_label(format!("{}: {title}, {time}", text("call.open")))
        .focusable()
        .tab_index(0)
        .min_w_0()
        .h(rems(1.875))
        .pl_2()
        .pr_3()
        .gap_2()
        .rounded(rems(0.625))
        .border_1()
        .border_color(theme.transparent)
        .focus_visible(|style| style.border_color(theme.ring))
        .hover(|style| style.bg(theme.list_hover))
        .cursor_pointer()
        .on_click(cx.listener(|shell, _, window, cx| shell.open_call(window, cx)))
        .children((!faces.is_empty()).then(|| AvatarStack::new(faces, more, theme.background)))
        .child(Icon::new(AppIcon::Phone).small().text_color(theme.link))
        .child(
            div()
                .min_w_0()
                .truncate()
                .type_meta()
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .flex_none()
                .type_meta()
                .tabular()
                .text_color(theme.muted_foreground)
                .child(time),
        );
    let mute = if me.is_muted {
        ("call.unmute", AppIcon::MicOff)
    } else {
        ("call.mute", AppIcon::Mic)
    };
    let button = |id: &'static str, icon, label: &str| {
        Button::new(id)
            .ghost()
            .small()
            .size(rems(1.875))
            .icon(icon)
            .accessibility_label(text(label))
    };
    Some(
        h_flex()
            .id("call-area")
            // The title bar is there to drag the window. Not here.
            .occlude()
            .min_w_0()
            .max_w(rems(26.))
            .p(rems(0.1875))
            .gap_0p5()
            .rounded(rems(0.8125))
            .bg(theme.background)
            .raised(cx)
            .child(go)
            .child(
                button("call-bar-mute", mute.1, mute.0)
                    .selected(me.is_muted)
                    .tooltip_with_action(text(mute.0), &ToggleMute, Some("Shell"))
                    .on_click(cx.listener(|shell, _, _, cx| shell.toggle_mute(cx))),
            )
            .child(
                button("call-bar-leave", AppIcon::PhoneOff, "call.leave")
                    .tooltip_with_action(text("call.leave"), &LeaveCall, Some("Shell"))
                    .on_click(cx.listener(|shell, _, window: &mut Window, cx| {
                        shell.leave_call(window, cx);
                    })),
            )
            .into_any_element(),
    )
}
