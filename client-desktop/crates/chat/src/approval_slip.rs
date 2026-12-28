//! A request for approval as a card, in chat and next to a task.

use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, h_flex},
    div,
};
use inupm_domain::{Approval, ApprovalId, MessageId, Workspace};
use inupm_ui::{
    AvatarStack, IconTile, PersonToken, TokenSize, TypeScale, app_tokens, approval_detail,
    approval_icon, approval_state_label, approval_tint, text,
};

use crate::task_slip::frame;

/// More faces than this are a number.
const FACES: usize = 3;

pub fn approval_slip<F>(
    approval: &Approval,
    data: &Workspace,
    is_target: bool,
    on_open: F,
    cx: &App,
) -> impl IntoElement + use<F>
where
    F: Fn(ApprovalId, &mut Window, &mut App) + 'static,
{
    let theme = cx.theme();
    let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
    let id = approval.id;
    let state = approval_state_label(approval, data);
    let detail = approval_detail(approval.kind, data.now());
    let label = [
        Some(SharedString::from(&approval.title)),
        detail.clone(),
        Some(state.clone()),
    ];
    let label = label.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let people = approval.approvers.iter();
    let faces: Vec<_> = people
        .filter_map(|it| data.member(it.member))
        .map(|member| PersonToken::new(member).size(TokenSize::Small))
        .take(FACES)
        .collect();
    let more = approval.approvers.len() - faces.len();
    frame(is_target, cx)
        .id(("approval-slip", id.0))
        .test_support()
        .role(gpui_kit::Role::Button)
        .aria_label(label)
        .focusable()
        .tab_index(0)
        .cursor_pointer()
        .hover(|style| style.bg(hover))
        .focus_visible(|style| style.border_color(ring))
        .on_click(move |_, window, cx| on_open(id, window, cx))
        .child(IconTile::new(
            Icon::new(approval_icon(approval.kind)),
            app_tokens(cx).pastel(5),
            2.75,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .type_row()
                        .font_weight(FontWeight::MEDIUM)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(SharedString::from(&approval.title)),
                )
                .child(
                    h_flex()
                        .pt_1()
                        .flex_wrap()
                        .gap_x_2()
                        .type_meta()
                        .tabular()
                        .text_color(muted)
                        .children(detail)
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(approval_tint(approval.state(), cx).ink)
                                .child(state),
                        ),
                ),
        )
        .child(AvatarStack::new(faces, more, theme.popover))
}

/// What everyone sees of a request that only whoever asked and the approvers can
/// read.
pub(crate) fn unseen_slip(
    message: MessageId,
    is_target: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    frame(is_target, cx)
        .id(("approval-unseen", message.0))
        .test_support()
        .child(IconTile::new(
            Icon::new(AppIcon::Stamp),
            app_tokens(cx).pastel(5),
            2.75,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .type_row()
                        .font_weight(FontWeight::MEDIUM)
                        .child(text("approval.unseen")),
                )
                .child(
                    div()
                        .pt_1()
                        .type_meta()
                        .text_color(muted)
                        .child(text("approval.unseen_hint")),
                ),
        )
}
