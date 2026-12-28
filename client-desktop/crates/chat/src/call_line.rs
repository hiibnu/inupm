//! What can be done with a call or a meeting from its line in the conversation.

use gpui_kit::{
    AnyElement, App, ClickEvent, IntoElement, ParentElement, SharedString, Styled, WeakEntity,
    Window,
    component::{Sizable, button::Button, button::ButtonVariants, h_flex},
};
use inupm_domain::{
    Call, CallEnd, CallState, ChatLine, ConversationKind, Message, MessageId, Workspace,
};
use inupm_ui::{text, text_count};

use crate::host::{Ask, MessageHost};

/// The most tasks of a call that its line leads to.
const TASKS: usize = 3;

pub fn event_actions<V: MessageHost>(
    message: &Message,
    event: &ChatLine,
    data: &Workspace,
    view: &WeakEntity<V>,
) -> Option<AnyElement> {
    let asks = match event {
        ChatLine::Call(id) => call_asks(data.call(*id)?, data),
        ChatLine::Meeting(id) => {
            let meeting = data.meeting(*id)?;
            let join = data.can_join_meeting(*id).then(|| Choice {
                name: "meeting-join",
                label: text("call.join"),
                is_main: true,
                ask: Ask::JoinMeeting(meeting.id),
            });
            let show = Choice {
                name: "meeting-show",
                label: text("meeting.show"),
                is_main: false,
                ask: Ask::OpenMeeting(meeting.id),
            };
            join.into_iter().chain([show]).collect()
        }
        _ => return None,
    };
    let id = message.id;
    let mut buttons: Vec<_> = asks
        .into_iter()
        .map(|choice| {
            let (view, ask) = (view.clone(), choice.ask);
            let click = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                // An error means the view closed.
                _ = view.update(cx, |_, cx| V::ask(ask, cx));
            };
            button((choice.name, id), choice.label, choice.is_main).on_click(click)
        })
        .collect();
    if let Some(open) = V::reply_action().filter(|_| message.reply_count() > 0) {
        let label = text_count(
            "chat.one_reply",
            "chat.replies",
            message.reply_count() as u64,
        );
        let view = view.clone();
        buttons.push(
            button(("replies", id), label, false).on_click(move |_, _, cx| {
                // An error means the view closed.
                _ = view.update(cx, |view, cx| open(view, id, cx));
            }),
        );
    }
    (!buttons.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .gap_1()
            .pb_1()
            .children(buttons)
            .into_any_element()
    })
}

struct Choice {
    name: &'static str,
    label: SharedString,
    is_main: bool,
    ask: Ask,
}

fn button((name, id): (&'static str, MessageId), label: SharedString, is_main: bool) -> Button {
    let button = Button::new((name, id.0)).small().label(label);
    if is_main {
        button.outline()
    } else {
        button.ghost()
    }
}

fn call_asks(call: &Call, data: &Workspace) -> Vec<Choice> {
    let choice = |name, label: &str, is_main, ask| Choice {
        name,
        label: text(label),
        is_main,
        ask,
    };
    let Some(chat) = call.chat else {
        return Vec::new();
    };
    let is_mine = data.my_call().is_some_and(|it| it.id == call.id);
    let mut all = Vec::new();
    match call.state {
        _ if is_mine => all.push(choice("call-open", "call.open", true, Ask::ShowCall)),
        CallState::Running if data.can_join_call(call.id) => {
            all.push(choice(
                "call-join",
                "call.join",
                true,
                Ask::JoinCall(call.id),
            ));
        }
        CallState::Over(end) if data.can_call(chat) && data.call_in_chat(chat).is_none() => {
            all.push(choice("call-again", "call.again", true, Ask::Call(chat)));
            let kind = data.conversation(chat).map(|chat| chat.kind);
            let is_direct = matches!(kind, Some(ConversationKind::Direct(_)));
            if is_direct && end == CallEnd::Unanswered && call.by == data.me() {
                all.push(choice("call-back", "call.back", false, Ask::CallBack(chat)));
            }
        }
        _ => {}
    }
    if let Some(notes) = data.call_notes(call.id) {
        all.push(choice(
            "call-notes",
            "call.notes",
            false,
            Ask::OpenDoc(notes),
        ));
    }
    let tasks = data.call_tasks(call.id).take(TASKS);
    let tasks = tasks.filter_map(|id| data.task(id));
    let names = ["call-task-1", "call-task-2", "call-task-3"];
    all.extend(tasks.zip(names).map(|(task, name)| Choice {
        name,
        label: SharedString::from(&task.key),
        is_main: false,
        ask: Ask::OpenTask(task.id),
    }));
    all
}
