use std::ops::Range;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, UniformListScrollHandle,
    Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        live_region::LiveRegion,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems, uniform_list,
};
use inupm_domain::{Conversation, ConversationId, Permission, Query, Workspace};
use inupm_ui::{
    Chosen, IconTile, Returns, Sight, TypeScale, app_tokens, code_of, conversation_tile,
    exact_list, list_sight, member_count, recount_list, return_list, soft_input, switch_option,
    text, text_count, text_with, value_of,
};

use crate::{
    ClearSearch, Focus, JoinChannel, OpenChannel, PAGE_CONTEXT, SelectNext, SelectPrevious,
};

/// Every row has one height, so any number of them scrolls at the same cost.
const ROW: f32 = 4.75;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelsEvent {
    Open(ConversationId),
    /// Make a channel, starting with this name.
    Create(SharedString),
}

/// Which channels are on the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    #[default]
    Open,
    /// Those the current member has not joined.
    New,
    Archived,
}

const PARTS: [(&str, Shown); 3] = [
    ("open", Shown::Open),
    ("new", Shown::New),
    ("archived", Shown::Archived),
];

impl Shown {
    fn accepts(self, chat: &Conversation, is_in: bool) -> bool {
        match self {
            Self::Open => !chat.is_archived,
            Self::New => !chat.is_archived && !is_in,
            Self::Archived => chat.is_archived,
        }
    }
}

/// Every channel the current member may know about.
pub struct ChannelsView {
    workspace: Entity<Workspace>,
    field: Entity<InputState>,
    shown: Shown,
    /// By name.
    rows: Vec<ConversationId>,
    selected: Option<ConversationId>,
    /// The keyboard moved the selection since the search began.
    has_stepped: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ChannelsEvent> for ChannelsView {}

impl Focusable for ChannelsView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Returns for ChannelsView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let id = |ix: usize| self.rows.get(ix).map(|id| id.0);
        let sight = list_sight(&self.scroll, self.rows.len(), id);
        sight.into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        return_list(&self.scroll, sights, self.rows.iter().map(|id| id.0));
        cx.notify();
    }

    fn chosen(&self, cx: &App) -> Chosen {
        let mut chosen = Chosen::default();
        let part = code_of(&PARTS, &self.shown);
        if let Some(part) = part.filter(|_| self.shown != Shown::default()) {
            chosen.add("part", part);
        }
        chosen.add_words(&self.field.read(cx).value());
        chosen
    }

    fn choose_again(&mut self, chosen: &Chosen, window: &mut Window, cx: &mut Context<Self>) {
        let part = chosen.get("part").and_then(|part| value_of(&PARTS, part));
        self.shown = part.unwrap_or_default();
        let words = chosen.words().to_owned();
        self.field
            .update(cx, |field, cx| field.set_value(words, window, cx));
        self.arrange(cx);
    }
}

impl ChannelsView {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("channel.find")));
        let subscriptions = [
            cx.observe(&workspace, |this, _, cx| this.arrange(cx)),
            cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.start_over(cx);
                }
            }),
        ];
        let mut this = Self {
            workspace,
            field,
            shown: Shown::default(),
            rows: Vec::new(),
            selected: None,
            has_stepped: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.arrange(cx);
        this
    }

    /// Channels on screen, by name.
    pub fn rows(&self) -> &[ConversationId] {
        &self.rows
    }

    pub fn selected(&self) -> Option<ConversationId> {
        self.selected
    }

    /// Moves the keyboard to the field, ready to type something else.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.set_placeholder(text("channel.find"), window, cx);
        });
        cx.notify();
    }

    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.has_stepped = false;
        self.arrange(cx);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Follows the data. A selected channel that is gone hands the selection to
    /// the one that took its place.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let place = self.position().unwrap_or(0);
        let query = Query::new(&self.field.read(cx).value());
        let data = self.workspace.read(cx);
        let mut rows: Vec<_> = data
            .visible_conversations()
            .filter(|chat| chat.is_channel() && self.shown.accepts(chat, data.is_in(chat)))
            .filter(|chat| fits(chat, &query))
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        let count = self.rows.len();
        self.rows = rows.into_iter().map(|chat| chat.id).collect();
        recount_list(&self.scroll, count, self.rows.len());
        if self.position().is_none() {
            let last = self.rows.len().saturating_sub(1);
            self.selected = self.rows.get(place.min(last)).copied();
        }
        cx.notify();
    }

    fn position(&self) -> Option<usize> {
        let selected = self.selected?;
        self.rows.iter().position(|id| *id == selected)
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        let next = match (self.position(), forward) {
            (Some(ix), true) => (ix + 1).min(last),
            (Some(ix), false) => ix.saturating_sub(1),
            (None, _) => 0,
        };
        if let Some(id) = self.rows.get(next) {
            self.selected = Some(*id);
            self.has_stepped = true;
            self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    pub fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.shown = shown;
        self.start_over(cx);
    }

    fn join(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| {
            if workspace.join_channel(id).is_some() {
                cx.notify();
            }
        });
    }

    /// Clears the words. Without any, the key means something else.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.read(cx).value().is_empty() {
            cx.propagate();
        } else {
            self.field
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.start_over(cx);
        }
    }

    // Drawing

    fn render_header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let summary = text_count("channel.one_shown", "channel.shown", self.rows.len() as u64);
        h_flex()
            .flex_none()
            .h(rems(4.75))
            .px_6()
            .gap_3()
            .child(IconTile::new(
                Icon::new(AppIcon::Hash),
                app_tokens(cx).pastel(1),
                2.75,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().truncate().child(text("nav.channels")))
                    .child(
                        div()
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(LiveRegion::new("channels-summary", summary)),
                    ),
            )
            .children(self.can_create(cx).then(|| {
                Button::new("create-channel")
                    .primary()
                    .large()
                    .icon(IconName::Plus)
                    .label(text("channel.create"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ChannelsEvent::Create(SharedString::default()));
                    }))
            }))
    }

    fn can_create(&self, cx: &App) -> bool {
        self.workspace.read(cx).may(Permission::CreateChannels)
    }

    fn render_tools(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let options = [
            ("channels-open", "channel.all", AppIcon::Hash, Shown::Open),
            ("channels-new", "channel.new", AppIcon::Compass, Shown::New),
            (
                "channels-archived",
                "channel.archived",
                AppIcon::Archive,
                Shown::Archived,
            ),
        ];
        let options = options.map(|(id, label, icon, shown)| {
            switch_option(
                id,
                text(label),
                icon,
                self.shown == shown,
                true,
                cx,
                cx.listener(move |this, _, window, cx| {
                    this.show(shown, cx);
                    this.field.update(cx, |field, cx| field.focus(window, cx));
                }),
            )
        });
        h_flex()
            .flex_none()
            .flex_wrap()
            .px_6()
            .pb_4()
            .gap_3()
            .justify_between()
            .child(
                div().flex_1().min_w(rems(11.)).max_w(rems(30.)).child(
                    soft_input(&self.field, cx)
                        .large()
                        .cleanable(true)
                        .aria_label(text("channel.find"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .child(
                h_flex()
                    .id("channels-shown")
                    .role(Role::TabList)
                    .flex_none()
                    .p(rems(0.1875))
                    .gap(rems(0.1875))
                    .rounded(rems(0.8125))
                    .bg(cx.theme().tab_bar_segmented)
                    .children(options),
            )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "channel-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let ids = this.rows.get(range).unwrap_or_default().to_vec();
                ids.into_iter()
                    .map(|id| this.render_row(id, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .px_3()
        .pb_6();
        div()
            .size_full()
            .relative()
            .child(exact_list(list, &self.scroll))
            .vertical_scrollbar(&self.scroll)
    }

    fn render_row(&self, id: ConversationId, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let Some(chat) = data.conversation(id) else {
            return div().h(rems(ROW)).into_any_element();
        };
        let is_selected = self.selected == Some(id);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let is_in = data.is_in(chat);
        let action = (!is_in && !chat.is_archived).then(|| {
            Button::new(("join-channel", id.0))
                .outline()
                .border_color(theme.border)
                .label(text("channel.join"))
                .accessibility_label(text_with("channel.join_named", "name", &chat.title()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The row behind the button opens the channel.
                    cx.stop_propagation();
                    this.join(id, cx);
                    // The button is gone now.
                    this.field.update(cx, |field, cx| field.focus(window, cx));
                }))
        });
        let joined = (is_in && !chat.is_archived).then(|| {
            h_flex()
                .gap_1p5()
                .type_meta()
                .text_color(muted)
                .child(Icon::new(IconName::Check).small())
                .child(text("channel.joined"))
        });

        h_flex()
            .id(("channel", id.0))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(row_label(chat, is_in))
            .aria_selected(is_selected)
            .w_full()
            .h(rems(ROW))
            .px_3()
            .gap_3()
            .rounded(rems(0.75))
            .cursor_pointer()
            .map(|row| {
                if is_selected {
                    row.bg(theme.list_active)
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(id);
                cx.emit(ChannelsEvent::Open(id));
            }))
            .child(conversation_tile(chat, 2.5, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .type_row()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SharedString::from(&chat.name)),
                    )
                    .when(!chat.description.is_empty(), |words| {
                        words.child(
                            div()
                                .type_row()
                                .truncate()
                                .text_color(muted)
                                .child(SharedString::from(&chat.description)),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(member_count(chat)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .min_w(rems(6.))
                    .justify_end()
                    .children(action)
                    .children(joined),
            )
            .into_any_element()
    }

    /// The keyboard stays in the field, so a reader has to be told which row it
    /// chose.
    fn render_choice(&self, cx: &App) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let selected = self.selected.filter(|_| self.has_stepped);
        let chat = selected.and_then(|id| data.conversation(id));
        let label = chat.map_or_default(|chat| row_label(chat, data.is_in(chat)));
        LiveRegion::new("channel-choice", label)
            .absolute()
            .size_0()
            .overflow_hidden()
    }

    /// Another choice that has channels for the same words.
    fn elsewhere(&self, query: &Query, cx: &App) -> Option<Shown> {
        let data = self.workspace.read(cx);
        [Shown::Open, Shown::Archived].into_iter().find(|shown| {
            let mut channels = data.visible_conversations().filter(|chat| {
                chat.is_channel() && shown.accepts(chat, data.is_in(chat)) && fits(chat, query)
            });
            *shown != self.shown && channels.next().is_some()
        })
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let typed = self.field.read(cx).value();
        let query = Query::new(&typed);
        let elsewhere = self.elsewhere(&query, cx).filter(|_| !query.is_empty());
        let is_free = self
            .workspace
            .read(cx)
            .check_channel_name(&typed, None)
            .is_ok();
        let can_create =
            is_free && self.can_create(cx) && elsewhere.is_none() && self.shown != Shown::Archived;
        let (title, hint) = match (query.is_empty(), self.shown) {
            (false, _) if elsewhere.is_some() => ("channel.nothing_here", "channel.elsewhere_hint"),
            (false, _) if can_create => ("channel.nothing", "channel.nothing_hint"),
            (false, _) => ("channel.nothing", "channel.try_another"),
            (true, Shown::New) => ("channel.all_joined", "channel.all_joined_hint"),
            (true, _) => ("channel.none", "channel.none_hint"),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .px_6()
            .child(IconTile::new(
                Icon::new(AppIcon::Hash),
                app_tokens(cx).pastel(1),
                4.5,
            ))
            .child(
                v_flex()
                    .items_center()
                    .gap_1()
                    .child(div().type_heading().child(text(title)))
                    .child(
                        div()
                            .type_message()
                            .text_center()
                            .text_color(cx.theme().muted_foreground)
                            .child(text(hint)),
                    ),
            )
            .when_some(elsewhere, |empty, shown| {
                empty.child(
                    Button::new("show-elsewhere")
                        .outline()
                        .border_color(cx.theme().border)
                        .label(text("channel.show_elsewhere"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.show(shown, cx);
                            this.field.update(cx, |field, cx| field.focus(window, cx));
                        })),
                )
            })
            .when(can_create, |empty| {
                empty.child(
                    Button::new("create-named-channel")
                        .outline()
                        .border_color(cx.theme().border)
                        .label(text("channel.create_this"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ChannelsEvent::Create(typed.clone()));
                        })),
                )
            })
    }
}

fn fits(chat: &Conversation, query: &Query) -> bool {
    let words = || format!("{} {}", chat.name, chat.description);
    query.is_empty() || query.score(&words()).is_some()
}

fn row_label(chat: &Conversation, is_in: bool) -> SharedString {
    let mut parts = vec![SharedString::from(chat.title())];
    parts.extend(chat.is_private.then(|| text("channel.private")));
    if !chat.description.is_empty() {
        parts.push((&chat.description).into());
    }
    parts.push(member_count(chat));
    parts.extend(is_in.then(|| text("channel.joined")));
    parts.join(", ").into()
}

impl Render for ChannelsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.rows.is_empty() {
            self.render_empty(cx).into_any_element()
        } else {
            self.render_list(cx).into_any_element()
        };
        v_flex()
            .size_full()
            .relative()
            .key_context(PAGE_CONTEXT)
            // A click beside the controls leaves the keyboard in the field.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &OpenChannel, _, cx| {
                if let Some(id) = this.selected {
                    cx.emit(ChannelsEvent::Open(id));
                }
            }))
            .on_action(cx.listener(|this, _: &JoinChannel, _, cx| {
                if let Some(id) = this.selected {
                    this.join(id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ClearSearch, window, cx| this.clear(window, cx)))
            .on_action(cx.listener(|this, _: &Focus, window, cx| this.focus(window, cx)))
            .child(self.render_header(cx))
            .child(self.render_tools(cx))
            .child(self.render_choice(cx))
            .child(
                div()
                    .id("channel-list")
                    .role(Role::ListBox)
                    .aria_label(text("nav.channels"))
                    .flex_1()
                    .min_h_0()
                    .child(body),
            )
    }
}
