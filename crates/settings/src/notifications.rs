use gpui_kit::{
    Context, Entity, IntoElement, ParentElement, SharedString, Styled,
    component::{h_flex, input::InputState, v_flex},
    div,
};
use inupm_domain::{ConversationKind, Workspace};
use inupm_ui::{
    PersonToken, Preferences, TokenSize, TypeScale, attention_button, conversation_tile, text,
};

use crate::{
    SettingsView,
    controls::{block, choices, row, rows},
    quiet::{keyword_block, quiet_block},
};

pub fn render(
    workspace: &Entity<Workspace>,
    keyword: &Entity<InputState>,
    cx: &Context<SettingsView>,
) -> impl IntoElement + use<> {
    let preferences = Preferences::get(cx);
    let data = workspace.read(cx);
    let conversations = data
        .joined_conversations()
        .filter(|chat| chat.is_started())
        .map(|chat| {
            let leading = match chat.kind {
                ConversationKind::Channel | ConversationKind::Group => {
                    conversation_tile(chat, 2., cx).into_any_element()
                }
                ConversationKind::Direct(member) => div()
                    .children(
                        data.member(member)
                            .map(|member| PersonToken::new(member).size(TokenSize::Medium)),
                    )
                    .into_any_element(),
            };
            let (id, workspace) = (chat.id, workspace.clone());
            let button = attention_button(
                ("attention", id.0),
                chat,
                data.now(),
                move |hearing, _, cx| {
                    workspace.update(cx, |workspace, cx| {
                        hearing.apply(id, workspace);
                        cx.notify();
                    });
                },
                cx,
            );
            h_flex()
                .py_3()
                .gap_3()
                .child(leading)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .type_row()
                        .child(SharedString::from(chat.title())),
                )
                .child(button)
        });
    v_flex()
        .gap_10()
        .child(rows(
            [
                row(
                    text("settings.news"),
                    Some(text("settings.news_hint")),
                    choices(preferences.news, |preferences| &mut preferences.news, cx),
                    cx,
                ),
                row(
                    text("settings.chime"),
                    Some(text("settings.chime_hint")),
                    choices(preferences.chime, |preferences| &mut preferences.chime, cx),
                    cx,
                ),
            ],
            cx,
        ))
        .child(quiet_block(workspace, cx))
        .child(keyword_block(workspace, keyword, cx))
        .child(
            block("settings.mute", Some("settings.mute_hint"), cx).child(rows(conversations, cx)),
        )
}
