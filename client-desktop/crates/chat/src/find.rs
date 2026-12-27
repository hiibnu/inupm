//! The bar that finds words in the open conversation.

use std::rc::Rc;

use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        live_region::LiveRegion,
    },
    div, rems,
};
use inupm_domain::{
    ConversationId, Finder, LooksAt, MessageFilter, MessageId, MessagePath, Query, Reach, Results,
    Workspace,
};
use inupm_ui::{TypeScale, soft_input, text, text_with};

use crate::{CloseFind, FindNewer, FindOlder};

/// Around the bar.
pub const FIND_CONTEXT: &str = "FindInChat";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindEvent {
    /// Bring this message into view.
    Moved(MessageId),
    /// Search the threads of this conversation as well.
    SearchAll,
    Closed,
}

/// Finds words in the timeline of one conversation, from the newest message
/// back. Lives as long as it is open.
pub struct FindBar {
    workspace: Entity<Workspace>,
    finder: Finder,
    conversation: ConversationId,
    field: Entity<InputState>,
    query: Rc<Query>,
    /// Messages that fit, newest first.
    found: Vec<MessageId>,
    /// How much of what fits is in it.
    results: Results<()>,
    looked_at: LooksAt,
    /// Position in `found`.
    current: usize,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<FindEvent> for FindBar {}

impl FindBar {
    pub fn new(
        workspace: Entity<Workspace>,
        conversation: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("chat.find")));
        let subscriptions = [
            // New data never moves the reader.
            cx.observe(&workspace, |this, _, cx| {
                let now = this.workspace.read(cx).looks_at();
                if now != this.looked_at {
                    this.looked_at = now;
                    if now == LooksAt::Server {
                        this.ask(cx);
                    }
                }
                let was_looking = this.results.reach == Reach::Looking;
                let had_none = this.current().is_none();
                this.refresh(cx);
                // Someone waits for the first match of what they typed.
                if was_looking && had_none {
                    this.show_current(cx);
                }
            }),
            cx.on_release(|this, cx| {
                this.workspace.update(cx, |data, _| {
                    data.stop_looking(this.finder);
                });
            }),
            cx.subscribe(&field, |this, field, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let kept = this.current();
                    this.query = Rc::new(Query::new(&field.read(cx).value()));
                    this.ask(cx);
                    this.refresh(cx);
                    if this.current() != kept {
                        this.current = 0;
                    }
                    this.show_current(cx);
                }
            }),
        ];
        Self {
            finder: Finder(cx.entity_id().as_u64()),
            workspace,
            conversation,
            field,
            query: Rc::default(),
            found: Vec::new(),
            results: Results::default(),
            looked_at: LooksAt::Everything,
            current: 0,
            _subscriptions: subscriptions,
        }
    }

    pub fn conversation(&self) -> ConversationId {
        self.conversation
    }

    pub fn query(&self) -> &Rc<Query> {
        &self.query
    }

    pub fn words(&self, cx: &App) -> SharedString {
        self.field.read(cx).value()
    }

    /// Messages that fit, newest first.
    pub fn found(&self) -> &[MessageId] {
        &self.found
    }

    /// The message the bar stands on.
    pub fn current(&self) -> Option<MessageId> {
        self.found.get(self.current).copied()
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
            field.set_placeholder(text("chat.find"), window, cx);
        });
    }

    /// Asks a server, if the workspace is on one that can answer.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let words = self.words(cx);
        let finder = self.finder;
        let filter = MessageFilter {
            place: Some(self.conversation),
            ..MessageFilter::default()
        };
        self.looked_at = self.workspace.update(cx, |data, cx| {
            let is_new = if words.trim().is_empty() {
                data.stop_looking(finder)
            } else {
                data.look_for_messages(finder, &words, filter, true)
            };
            if is_new {
                cx.notify();
            }
            data.looks_at()
        });
    }

    /// Searches again and stays on the same message, or in the same place when
    /// that message is gone.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let current = self.current();
        let data = self.workspace.read(cx);
        let id = self.conversation;
        let here = data.conversation(id);
        let here = here.map_or_default(|chat| chat.find(&self.query));
        let here = here.into_iter().map(|it| MessagePath::in_chat(id, it));
        let found = data.with_found_messages(self.finder, here.collect());
        (self.found, self.results) = found.map(|path| path.id).split();
        self.current = current
            .and_then(|current| self.found.iter().position(|id| *id == current))
            .unwrap_or_else(|| self.current.min(self.found.len().saturating_sub(1)));
        cx.notify();
    }

    fn show_current(&self, cx: &mut Context<Self>) {
        if let Some(current) = self.current() {
            cx.emit(FindEvent::Moved(current));
        }
    }

    /// Goes on to the next match, and around from the last to the first.
    fn step(&mut self, older: bool, cx: &mut Context<Self>) {
        let count = self.found.len();
        if count == 0 {
            return;
        }
        // The next page is on its way before the last match of this one.
        if older && self.results.has_more && self.current + 5 >= count {
            let finder = self.finder;
            self.workspace.update(cx, |data, cx| {
                if data.find_more(finder, false) {
                    cx.notify();
                }
            });
        }
        if older && self.results.has_more && self.current + 1 == count {
            return;
        }
        let distance = if older { 1 } else { count - 1 };
        self.current = (self.current + distance) % count;
        self.show_current(cx);
        cx.notify();
    }

    fn render_count(&self, cx: &App) -> impl IntoElement + use<> {
        let count = if self.query.is_blank() {
            SharedString::default()
        } else if self.found.is_empty() {
            text(match self.results.reach {
                Reach::Whole => "chat.find_nothing",
                Reach::Looking => "chat.find_looking",
                Reach::OnlyLoaded => "chat.find_nothing_loaded",
            })
        } else {
            let key = match self.results.reach {
                Reach::OnlyLoaded => "chat.find_place_loaded",
                _ => "chat.find_place",
            };
            text_with(key, "count", &self.results.count.to_string())
                .replace("%{place}", &(self.current + 1).to_string())
                .into()
        };
        div()
            .id("find-count")
            .test_support()
            .aria_label(count.clone())
            .flex_none()
            .type_meta()
            .tabular()
            .text_color(cx.theme().muted_foreground)
            .child(LiveRegion::new("find-count-status", count))
    }
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = self.found.is_empty();
        let step = |id, icon: Icon, label, older: bool, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .icon(icon)
                .disabled(is_empty)
                .accessibility_label(text(label))
                .tooltip(text(label))
                .on_click(cx.listener(move |this, _, _, cx| this.step(older, cx)))
        };
        h_flex()
            .id("find-bar")
            .test_support()
            .key_context(FIND_CONTEXT)
            .on_action(cx.listener(|this, _: &FindOlder, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &FindNewer, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|_, _: &CloseFind, _, cx| cx.emit(FindEvent::Closed)))
            // A click beside the controls leaves the keyboard in the field.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .flex_none()
            .flex_wrap()
            .w_full()
            .px_6()
            .py_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div().flex_1().min_w(rems(16.)).max_w(rems(26.)).child(
                    soft_input(&self.field, cx)
                        .aria_label(text("chat.find"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .suffix(self.render_count(cx)),
                ),
            )
            .child(step(
                "find-older",
                Icon::new(AppIcon::ChevronUp),
                "chat.find_older",
                true,
                cx,
            ))
            .child(step(
                "find-newer",
                Icon::new(IconName::ChevronDown),
                "chat.find_newer",
                false,
                cx,
            ))
            .child(
                h_flex()
                    .flex_none()
                    .ml_auto()
                    .gap_2()
                    .child(
                        Button::new("find-all")
                            .ghost()
                            .label(text("chat.find_all"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent::SearchAll))),
                    )
                    .child(
                        Button::new("find-close")
                            .ghost()
                            .icon(IconName::Close)
                            .accessibility_label(text("chat.find_close"))
                            .tooltip(text("chat.find_close"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent::Closed))),
                    ),
            )
    }
}
