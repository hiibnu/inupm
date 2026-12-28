//! One row of the timeline with everything that stands on top of it.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Entity, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled,
    WeakEntity,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
};
use inupm_domain::{
    Conversation, ConversationId, Message, MessageId, MessagePath, Query, Workspace,
    markup::one_line,
};
use inupm_ui::{
    Actor, AvatarStack, Elevation, PersonToken, TokenSize, TypeScale, date_label, message_words,
    text, text_count, text_with,
};

use super::{ChatEvent, ChatView, emit};
use crate::{
    call_line::event_actions,
    delivery::delivery_line,
    event_line::event_line,
    host::{Host, message_block, task_card},
    message_row::{Found, MessageRow},
};

pub(super) fn render_row(
    workspace: &Entity<Workspace>,
    conversation: ConversationId,
    ix: usize,
    view: &WeakEntity<ChatView>,
    (words, target): (&Option<Rc<Query>>, Option<MessageId>),
    cx: &App,
) -> AnyElement {
    let data = workspace.read(cx);
    let Some(chat) = data.conversation(conversation) else {
        return div().into_any_element();
    };
    let Some(message) = chat.messages.get(ix) else {
        return div().into_any_element();
    };

    if let Some(event) = &message.event {
        let actions = event_actions(message, event, data, view);
        let line = event_line(message, event, actions, data, cx);
        return row_frame(chat, ix, line, data, cx);
    }
    let id = message.id;
    let mut row = MessageRow::new(message, data)
        .own(message.author == data.me())
        .found(Found {
            words: words.clone(),
            is_target: target == Some(id),
        });
    if chat.starts_group(ix)
        && let Some(author) = Actor::of(message.author, data)
    {
        row = row.sender(author);
    }
    if let Some(card) = task_card(message, data, target == Some(id), view, cx) {
        row = row.below(card);
    }
    let path = MessagePath::in_chat(conversation, id);
    if let Some(line) = delivery_line(message, path, data, view, cx) {
        row = row.below(line);
    }
    if message.reply_count() > 0 {
        row = row.below(render_replies(message, data, view.clone(), cx));
    }

    if let Some(thread) = message.said_in.and_then(|path| path.parent) {
        row = row.below(render_origin(id, thread, conversation, data, view.clone()));
    }

    let Some(host) = view.upgrade() else {
        return div().into_any_element();
    };
    let host = Host {
        workspace: workspace.clone(),
        editor: host
            .read(cx)
            .editors
            .get(&id)
            .map(|edit| edit.field.clone()),
        view: host,
    };
    let block = message_block(row, ("message", id.0), path, message, host, cx);
    row_frame(chat, ix, block, data, cx)
}

/// Puts the dividers that belong above a row on top of it.
fn row_frame(
    chat: &Conversation,
    ix: usize,
    block: impl IntoElement,
    data: &Workspace,
    cx: &App,
) -> AnyElement {
    let message = &chat.messages[ix];
    let is_first_unread = chat.first_unread == Some(message.id);
    let day = chat
        .starts_day(ix)
        .then(|| date_label(message.at, data.now()));
    let theme = cx.theme();
    v_flex()
        .w_full()
        .children(day.map(|day| divider(day, theme.muted_foreground, theme.border, cx)))
        .children(
            is_first_unread
                .then(|| divider(text("chat.unread"), theme.link, theme.link.opacity(0.4), cx)),
        )
        .child(block)
        .into_any_element()
}

/// Leads from a reply that the conversation shows too to its thread.
fn render_origin(
    id: MessageId,
    thread: MessageId,
    conversation: ConversationId,
    data: &Workspace,
    view: WeakEntity<ChatView>,
) -> impl IntoElement + use<> {
    let first = data.message(conversation, thread);
    let label = match first {
        Some(first) if first.is_deleted => text("thread.origin_deleted"),
        first => {
            let first = first.map_or_default(|first| one_line(&message_words(first)));
            text_with("thread.origin", "text", &first)
        }
    };
    h_flex().max_w_full().child(
        Button::new(("open-origin", id.0))
            .ghost()
            .small()
            .max_w_full()
            .icon(AppIcon::CornerDownRight)
            .accessibility_label(label.clone())
            .child(div().min_w_0().truncate().child(label))
            .on_click(move |_, _, cx| emit(&view, ChatEvent::OpenThread(thread), cx)),
    )
}

fn render_replies(
    message: &Message,
    workspace: &Workspace,
    view: WeakEntity<ChatView>,
    cx: &App,
) -> impl IntoElement + use<> {
    const FACES: usize = 3;
    let id = message.id;
    let label = text_count(
        "chat.one_reply",
        "chat.replies",
        message.reply_count() as u64,
    );
    let faces = message
        .repliers(FACES)
        .into_iter()
        .filter_map(|id| workspace.member(id))
        .map(|member| PersonToken::new(member).size(TokenSize::Small))
        .collect();
    h_flex().child(
        Button::new(("replies", id.0))
            .ghost()
            .h_9()
            .px_2()
            .accessibility_label(label.clone())
            .child(
                h_flex()
                    .gap_2()
                    .child(AvatarStack::new(faces, 0, cx.theme().background))
                    .child(
                        div()
                            .type_meta()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().link)
                            .child(label),
                    ),
            )
            .on_click(move |_, _, cx| emit(&view, ChatEvent::OpenThread(id), cx)),
    )
}

/// A label on a line across the timeline.
fn divider(label: SharedString, ink: Hsla, line: Hsla, cx: &App) -> impl IntoElement {
    let rule = || div().flex_1().h_px().bg(line);
    h_flex()
        .px_6()
        .pt_6()
        .pb_2()
        .child(rule())
        .child(
            div()
                .px_4()
                .py_1p5()
                .rounded_full()
                .border_1()
                .border_color(line)
                .bg(cx.theme().popover)
                .raised(cx)
                .type_meta()
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(label),
        )
        .child(rule())
}
