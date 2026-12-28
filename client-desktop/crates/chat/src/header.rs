//! The top of a conversation: its name with a fact beside it, its sides, and
//! what can be opened next to it.

use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Capability, ChatTab, Conversation, ConversationKind};
use inupm_ui::{
    AvatarStack, PersonToken, TokenSize, TypeScale, availability_label, conversation_tile,
    member_count, side_tab, side_tabs, text, text_count, text_with,
};

use crate::{
    Ask, ChatEvent, ChatView, FindInChat, OpenCall,
    timeline::{Room, emit},
};

const FACES: usize = 4;

/// The id and the name of a side.
fn tab_words(tab: ChatTab) -> (&'static str, &'static str) {
    match tab {
        ChatTab::Messages => ("tab-messages", "tabs.messages"),
        ChatTab::Files => ("tab-files", "tabs.files"),
        ChatTab::Docs => ("tab-docs", "tabs.docs"),
        ChatTab::Tasks => ("tab-tasks", "tabs.tasks"),
    }
}

impl ChatView {
    pub(crate) fn render_header(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let theme = cx.theme();
        let data = self.workspace.read(cx);
        let chat = data.conversation(self.conversation)?;
        let (leading, facts, crowd) = match chat.kind {
            ConversationKind::Channel | ConversationKind::Group => {
                let shown = if chat.is_channel() {
                    chat.recent_authors(FACES)
                } else {
                    let others = chat.members.iter().filter(|id| **id != data.me());
                    others.take(FACES).copied().collect()
                };
                let faces: Vec<_> = shown
                    .into_iter()
                    .filter_map(|id| data.member(id))
                    .map(|member| PersonToken::new(member).size(TokenSize::Medium))
                    .collect();
                let more = chat.members.len().saturating_sub(faces.len());
                (
                    conversation_tile(chat, 2.75, cx).into_any_element(),
                    vec![member_count(chat)],
                    (!faces.is_empty()).then(|| AvatarStack::new(faces, more, theme.background)),
                )
            }
            ConversationKind::Direct(member) => {
                let member = data.member(member)?;
                let presence = availability_label(member, data);
                let status = data.status(member.id);
                let status = status.map(|status| format!("· {}", status.text).into());
                let facts = [presence].into_iter().chain(status).collect();
                (
                    PersonToken::new(member)
                        .presence(data, theme.background)
                        .into_any_element(),
                    facts,
                    None,
                )
            }
        };
        let (name, border) = (SharedString::from(&chat.name), theme.border);
        let tabs = self.render_tabs(chat, cx);
        let call = self.call_button(chat, cx);
        let (has_messages, is_split) = (self.shows_messages(), self.is_split);
        let is_narrow = self.room == Room::Narrow;
        let is_wide = self.room == Room::Wide;
        let has_faces = !is_split && is_wide;
        // The details show them too.
        let has_pins = is_wide || !(is_narrow || self.can_join(cx));
        let pins = self.pins_button(cx).filter(|_| has_pins);
        Some(
            h_flex()
                .flex_none()
                .h(rems(4.75))
                .map(|header| {
                    if is_narrow {
                        header.pl_5().pr_3().gap_1()
                    } else if is_wide {
                        header.px_6().gap_3()
                    } else {
                        header.px_6().gap_1()
                    }
                })
                .border_b_1()
                .border_color(border)
                .children((!is_narrow).then_some(leading))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(!is_wide && !is_narrow, Styled::ml_2)
                        .child(name_line(name, facts, theme.muted_foreground))
                        .child(tabs),
                )
                .children(crowd.filter(|_| has_faces))
                .children(call)
                .when(has_messages, |header| {
                    header.children(pins).child(
                        Button::new("find-in-chat")
                            .ghost()
                            .icon(IconName::Search)
                            .accessibility_label(text("chat.find"))
                            .tooltip_with_action(text("chat.find"), &FindInChat, Some("Shell"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Find))),
                    )
                })
                .child(Self::details_button(cx))
                .when(is_split, |header| {
                    header.child(
                        Button::new("close-side")
                            .ghost()
                            .icon(IconName::Close)
                            .accessibility_label(text("window.close_side"))
                            .tooltip(text("window.close_side"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Close))),
                    )
                }),
        )
    }

    fn details_button(cx: &Context<Self>) -> Button {
        Button::new("chat-details")
            .ghost()
            .icon(AppIcon::Info)
            .accessibility_label(text("channel.details"))
            .tooltip(text("channel.details"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowDetails)))
    }

    fn render_tabs(&self, chat: &Conversation, cx: &Context<Self>) -> impl IntoElement + use<> {
        let current = self.tab;
        let tabs = ChatTab::of(chat, self.workspace.read(cx)).map(|tab| {
            let (id, label) = tab_words(tab);
            side_tab(
                id,
                text(label),
                tab == current,
                cx,
                cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::ShowTab(tab))),
            )
        });
        side_tabs(tabs.collect(), None, cx)
    }

    /// Whether others talk here without the current member.
    fn can_join(&self, cx: &Context<Self>) -> bool {
        let data = self.workspace.read(cx);
        let here = Some(self.conversation);
        let is_mine = data.my_call().is_some_and(|it| it.chat == here);
        let running = data.call_in_chat(self.conversation);
        !is_mine && running.is_some_and(|call| data.can_join_call(call.id))
    }

    /// Leads to the call that runs here, or starts one. Where nobody can talk it
    /// only plans a meeting.
    fn call_button(&self, chat: &Conversation, cx: &Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let id = chat.id;
        let ask = |ask| cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Ask(ask)));
        if !data.offers(Capability::Calls) {
            return data.can_plan(id).then(|| {
                Button::new("chat-meeting")
                    .ghost()
                    .icon(AppIcon::CalendarPlus)
                    .accessibility_label(text("meeting.plan"))
                    .tooltip(text("meeting.plan"))
                    .on_click(ask(Ask::PlanMeeting(id)))
                    .into_any_element()
            });
        }
        let running = data.call_in_chat(id);
        let is_mine = data.my_call().is_some_and(|it| it.chat == Some(id));
        if is_mine {
            return Some(
                Button::new("chat-call")
                    .ghost()
                    .icon(Icon::new(AppIcon::Phone).text_color(cx.theme().link))
                    .accessibility_label(text("call.open"))
                    .tooltip_with_action(text("call.open"), &OpenCall, Some("Shell"))
                    .on_click(ask(Ask::ShowCall))
                    .into_any_element(),
            );
        }
        if let Some(call) = running.filter(|call| data.can_join_call(call.id)) {
            let count = call.people.len().to_string();
            let label = text_with("call.join_label", "count", &count);
            return Some(
                Button::new("chat-call")
                    .outline()
                    .icon(AppIcon::Phone)
                    .label(if self.room == Room::Wide {
                        text_with("call.join_count", "count", &count)
                    } else {
                        count.clone().into()
                    })
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .on_click(ask(Ask::JoinCall(call.id)))
                    .into_any_element(),
            );
        }
        if !data.can_post(id) {
            return None;
        }
        let start = match chat.kind {
            ConversationKind::Direct(other) => {
                let member = data.member(other)?;
                text_with("call.person", "name", member.first_name())
            }
            _ => text("call.start"),
        };
        let can_plan = data.offers(Capability::Meetings);
        let (can_call, view) = (data.can_call(id), cx.weak_entity());
        Some(
            Button::new("chat-call")
                .ghost()
                .icon(AppIcon::Phone)
                .accessibility_label(text("call.menu"))
                .tooltip(text("call.menu"))
                .dropdown_menu(move |menu, _, _| {
                    let entry = |label: SharedString, icon, ask| {
                        let view = view.clone();
                        PopupMenuItem::new(label)
                            .icon(icon)
                            .on_click(move |_, _, cx| emit(&view, ChatEvent::Ask(ask), cx))
                    };
                    let call = entry(start.clone(), AppIcon::Phone, Ask::Call(id));
                    let menu = menu.item(call.disabled(!can_call));
                    menu.when(can_plan, |menu| {
                        let plan = text("meeting.plan");
                        menu.item(entry(plan, AppIcon::CalendarPlus, Ask::PlanMeeting(id)))
                    })
                })
                .into_any_element(),
        )
    }

    /// Only there while something is pinned.
    fn pins_button(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        let count = data.pins(self.conversation).count() + data.missing_pins(self.conversation);
        let label = text_count("keep.one_pin", "keep.pins", count as u64);
        (count > 0).then(|| {
            Button::new("chat-pins")
                .ghost()
                .icon(AppIcon::Pin)
                .label(count.to_string())
                .accessibility_label(label.clone())
                .tooltip(label)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowPins)))
        })
    }
}

/// The name, and after it what is true about the conversation right now. A fact
/// without room goes out of sight whole, so it never crowds the name.
fn name_line(name: SharedString, facts: Vec<SharedString>, muted: Hsla) -> impl IntoElement {
    h_flex()
        .id("chat-name")
        .test_support()
        .w_full()
        .h(rems(1.625))
        .flex_wrap()
        .overflow_hidden()
        .gap_x_2()
        .child(
            div()
                .max_w_full()
                .h(rems(1.625))
                .type_heading()
                .truncate()
                .child(name),
        )
        .children(facts.into_iter().map(|fact| {
            div()
                .flex_none()
                .h(rems(1.625))
                .flex()
                .items_center()
                .pt_0p5()
                .type_meta()
                .tabular()
                .whitespace_nowrap()
                .text_color(muted)
                .child(fact)
        }))
}
