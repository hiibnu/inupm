//! The title bar, the rail, and the cards between them.

use std::{rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, InteractiveElement, IntoElement, ParentElement,
    Pixels, Role, SharedString, StatefulInteractiveElement, Styled, Window,
    assets::IconName as AppIcon,
    base::{Presence as MotionPresence, ResizeHandleRenderer, ResizeHandleState, Transition},
    component::{
        ActiveTheme, Disableable, IconName, Selectable, TitleBar,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Capability, InboxList, InboxReason, Member, Presence, Workspace};
use inupm_settings::Section;
use inupm_tasks::Scope;
use inupm_ui::{
    Elevation, News, PersonToken, Preferences, app_tokens, availability_label, presence_label,
    switch_option, text, text_with,
};

use super::{
    COLLAPSE_BELOW, GUTTER, Mode, PANEL_WIDTH, Place, RAIL, Shell, TITLE_BAR, beside::SECOND_CHAT,
    people::quiet_menu, session::is_there,
};
use crate::{
    APP_NAME, OpenSettings,
    calls::call_bar,
    nav::{Dot, NavRow, RailItem},
};

impl Shell {
    pub(super) fn is_sidebar_open(&self, window: &Window) -> bool {
        if self.is_apart() {
            return false;
        }
        // Larger text needs more room for the same words.
        let scale = (window.rem_size() / px(16.)).max(1.);
        self.sidebar
            .unwrap_or(window.viewport_size().width >= self.roomy() * scale)
    }

    /// How wide the window has to be for the sidebar next to everything else.
    pub(super) fn roomy(&self) -> Pixels {
        if self.beside().is_some() {
            COLLAPSE_BELOW + SECOND_CHAT
        } else {
            COLLAPSE_BELOW
        }
    }

    pub(super) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_apart() {
            cx.propagate();
            return;
        }
        self.sidebar = Some(!self.is_sidebar_open(window));
        cx.notify();
    }

    pub(super) fn motion(&self, duration: Duration, cx: &App) -> Transition {
        let motion = cx.theme().motion_tokens();
        let duration = if self.is_animated {
            duration
        } else {
            Duration::ZERO
        };
        Transition::new(duration).easing(motion.easing_enter.clone())
    }

    pub(super) fn render_title_bar(
        &self,
        is_sidebar_open: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let quiet = |id: &'static str, icon: IconName, label: &str| {
            Button::new(id)
                .ghost()
                .icon(icon)
                .accessibility_label(text(label))
                .tooltip(text(label))
        };
        let mode = |label, icon, mode: Mode, cx: &mut Context<Self>| {
            switch_option(
                label,
                text(label),
                icon,
                self.mode == mode,
                true,
                cx,
                cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.set_mode(mode, !event.is_keyboard(), window, cx);
                }),
            )
            .into_any_element()
        };
        let is_apart = self.is_apart();
        let has_office = self.workspace.read(cx).offers(Capability::Office);
        TitleBar::new()
            .on_close_window(Self::on_close_button(cx))
            .h(TITLE_BAR)
            .border_b_0()
            .bg(cx.theme().transparent)
            .child(
                h_flex()
                    .pl_4()
                    .gap_1()
                    // A window for one thing has no list, and a way back only
                    // once someone went on from there.
                    .when(!is_apart, |bar| {
                        bar.child(
                            quiet("sidebar", IconName::PanelLeft, "nav.toggle_sidebar").on_click(
                                cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx)),
                            ),
                        )
                    })
                    .when(
                        !is_apart || self.can_step(true) || self.can_step(false),
                        |bar| {
                            bar.child(
                                quiet("back", IconName::ChevronLeft, "nav.back")
                                    .disabled(!self.can_step(true))
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.go_back(window, cx)),
                                    ),
                            )
                            .child(
                                quiet("forward", IconName::ChevronRight, "nav.forward")
                                    .disabled(!self.can_step(false))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.go_forward(window, cx);
                                    })),
                            )
                        },
                    )
                    // The sidebar has a field for this while it is open.
                    .when(!is_sidebar_open, |bar| {
                        bar.child(
                            quiet("search-icon", IconName::Search, "switcher.open").on_click(
                                cx.listener(|this, _, window, cx| this.open_switcher(window, cx)),
                            ),
                        )
                    }),
            )
            .children((!self.is_at_call()).then(|| {
                let line = self.call_line(cx);
                let bar = call_bar(self.workspace.read(cx), line, cx);
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .px_3()
                    .children(bar)
            }))
            .children((!is_apart && has_office).then(|| {
                h_flex()
                    .flex_none()
                    .mr_3()
                    .p(rems(0.1875))
                    .gap(rems(0.1875))
                    .rounded(rems(0.8125))
                    .bg(cx.theme().tab_bar_segmented)
                    .id("mode")
                    .role(Role::TabList)
                    .child(mode("nav.work", AppIcon::MessagesSquare, Mode::Work, cx))
                    .child(mode("nav.office", AppIcon::Building2, Mode::Office, cx))
            }))
    }

    pub(super) fn render_rail(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_at = |place: Place| self.mode == Mode::Work && self.place == place;
        let chatting = self.mode == Mode::Work && matches!(self.base(cx), Place::Conversation(_));
        let data = self.workspace.read(cx);
        let news = Preferences::get(cx).news;
        let elsewhere = || {
            data.joined_conversations()
                .filter(|chat| !self.is_reading(chat.id, cx))
        };
        let chat_news = if elsewhere().any(|chat| data.is_mentioned_in(chat.id)) {
            Some(Dot::Mention)
        } else if elsewhere().any(|chat| chat.has_news() || data.unread_mentions(chat.id) > 0) {
            Some(Dot::Other)
        } else {
            None
        };
        let chat_news = chat_news.filter(|dot| is_wanted(*dot, news));
        let inbox_news = inbox_news(data, news);
        let has_inbox = is_there(Place::Inbox, data);
        let has_saved = is_there(Place::Saved, data);
        let last_chat = self.chat.read(cx).conversation();
        let settings = Button::new("settings")
            .ghost()
            .size(rems(2.875))
            .icon(IconName::Settings2)
            .selected(is_at(Place::Settings))
            .accessibility_label(text("nav.settings"))
            .tooltip_with_action(text("nav.settings"), &OpenSettings, Some("Shell"))
            .on_click(cx.listener(|this, _, window, cx| this.open_settings(None, window, cx)));
        let item = |id, label, icon, place: Place, cx: &mut Context<Self>| {
            RailItem::new(
                id,
                text(label),
                icon,
                cx.listener(move |this, _, window, cx| this.go(place, window, cx)),
            )
        };
        v_flex()
            .flex_none()
            .w(RAIL)
            .h_full()
            .items_center()
            .pt_1()
            .pb_4()
            .gap_2()
            .child(
                item(
                    "chat",
                    "nav.chat",
                    AppIcon::MessageCircle,
                    Place::Conversation(last_chat),
                    cx,
                )
                .selected(chatting)
                .news(chat_news),
            )
            .children(has_inbox.then(|| {
                item("inbox", "nav.inbox", AppIcon::Inbox, Place::Inbox, cx)
                    .selected(is_at(Place::Inbox))
                    .news(inbox_news)
            }))
            .child(
                item(
                    "my-tasks",
                    "nav.tasks",
                    AppIcon::ListTodo,
                    Place::Tasks(Scope::Mine),
                    cx,
                )
                .selected(is_at(Place::Tasks(Scope::Mine))),
            )
            .children(has_saved.then(|| {
                item("saved", "nav.saved", AppIcon::Bookmark, Place::Saved, cx)
                    .selected(is_at(Place::Saved))
            }))
            .child(div().flex_1())
            .child(settings)
            .children(self.render_me(cx))
    }

    pub(super) fn nav_row(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        label: impl Into<gpui_kit::SharedString>,
        leading: impl IntoElement,
        place: Place,
        cx: &Context<Self>,
    ) -> NavRow {
        NavRow::new(
            id,
            label,
            leading,
            cx.listener(move |this, event: &ClickEvent, window, cx| match place {
                Place::Conversation(id) if event.modifiers().secondary(cx) => {
                    this.open_beside(id, window, cx);
                }
                _ => this.go(place, window, cx),
            }),
        )
        .selected(self.mode == Mode::Work && self.base(cx) == place)
    }

    /// Someone's presence, and what they say they are doing.
    pub(super) fn availability(&self, member: &Member, cx: &App) -> SharedString {
        let data = self.workspace.read(cx);
        let presence = availability_label(member, data);
        match data.status(member.id) {
            Some(status) => format!("{presence}, {}", status.text).into(),
            None => presence,
        }
    }

    pub(super) fn render_me(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        let me = data.member(data.me())?;
        let workspace = self.workspace.clone();
        let current = me.presence;
        let shell = cx.entity();
        Some(
            Button::new("my-status")
                .ghost()
                .size(rems(3.25))
                .p_0()
                .accessibility_label(format!(
                    "{}: {}",
                    text("settings.my_status"),
                    self.availability(me, cx)
                ))
                .child(PersonToken::new(me).presence(data, app_tokens(cx).frame[0]))
                .dropdown_menu(move |menu, window, cx| {
                    // Closing the window does not end the application, and only macOS
                    // shows its menu.
                    let quit = PopupMenuItem::new(text_with("nav.quit_app", "name", APP_NAME));
                    let quit = quit.on_click(|_, _, cx| cx.quit());
                    if !workspace.read(cx).offers(Capability::Presence) {
                        let menu = quiet_menu(menu, &shell, window, cx);
                        return menu.separator().item(quit);
                    }
                    let menu = menu.label(text("settings.my_status"));
                    let menu = Presence::OWN.into_iter().fold(menu, |menu, presence| {
                        let workspace = workspace.clone();
                        menu.item(
                            PopupMenuItem::new(presence_label(presence))
                                .checked(presence == current)
                                .on_click(move |_, _, cx| {
                                    workspace.update(cx, |workspace, cx| {
                                        workspace.set_my_presence(presence);
                                        cx.notify();
                                    });
                                }),
                        )
                    });
                    let open = |key, section| {
                        let shell = shell.clone();
                        PopupMenuItem::new(text(key)).on_click(move |_, window, cx| {
                            shell.update(cx, |shell, cx| {
                                shell.open_settings(Some(section), window, cx);
                            });
                        })
                    };
                    let menu = quiet_menu(menu.separator(), &shell, window, cx);
                    menu.separator()
                        .item(open("settings.set_status", Section::Status))
                        .item(open("settings.edit_profile", Section::Profile))
                        .separator()
                        .item(quit)
                }),
        )
    }

    pub(super) fn render_main(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(chats) = self.render_chats(cx) {
            return div().size_full().child(chats).into_any_element();
        }
        let key = if self.mode == Mode::Office && self.office.is_some() {
            "office"
        } else {
            "work"
        };
        let content = match (self.mode, &self.office) {
            (Mode::Office, Some(office)) => office.clone().into_any_element(),
            _ => self.render_place(cx),
        };
        let duration = cx.theme().motion_tokens().duration_normal;
        let sample = MotionPresence::new(("mode-fade", key), true)
            .transition(self.motion(duration, cx))
            .sample(window, cx);
        card(cx)
            .child(div().size_full().opacity(sample.progress).child(content))
            .into_any_element()
    }

    fn render_place(&self, cx: &mut Context<Self>) -> AnyElement {
        fn page(content: Option<impl IntoElement>) -> AnyElement {
            div().size_full().children(content).into_any_element()
        }
        match self.place {
            Place::Conversation(id) if !self.workspace.read(cx).is_visible(id) => {
                self.render_gone("window.chat_gone", cx)
            }
            Place::Conversation(_) => self.chat.clone().into_any_element(),
            Place::Tasks(scope) if self.tasks.contains_key(&scope) => {
                self.tasks[&scope].clone().into_any_element()
            }
            Place::Files(project) | Place::Docs(project) => {
                page(self.tasks.get(&Scope::Project(project)).cloned())
            }
            Place::Doc(id) => page(self.pages.docs.get(&id).cloned()),
            Place::Task(id) => self.render_task_page(id, cx),
            Place::Search => page(self.search.clone()),
            Place::Channels => page(self.channels.clone()),
            Place::Saved => page(self.saved.clone()),
            Place::Drafts => page(self.drafts.clone()),
            Place::Approvals => page(self.approvals.clone()),
            Place::Goals => page(self.goals.clone()),
            Place::Automation
            | Place::Apps
            | Place::Members
            | Place::Projects
            | Place::Attendance
            | Place::Sales => page(self.render_manage()),
            Place::Call => page(self.call_view().cloned()),
            Place::Threads => page(self.threads.clone()),
            Place::Settings => page(self.settings.clone()),
            _ => page(self.inbox.clone()),
        }
    }

    /// The rail and, next to it, the resizable sidebar and cards.
    pub(super) fn render_layout(
        &self,
        docked: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let edge = if self.is_apart() { GUTTER } else { px(6.) };
        let gutter = || div().size_full().pb(GUTTER).pr(GUTTER);
        let panels = h_resizable("layout")
            .with_state(&self.layout)
            .with_handle_appearance(handle_appearance())
            .child(
                resizable_panel()
                    .size(px(280.))
                    .size_range(px(240.)..px(360.))
                    .fixed()
                    .visible(self.is_sidebar_open(window))
                    .child(self.render_sidebar(window, cx)),
            )
            .child(
                resizable_panel()
                    .size_range(px(480.)..Pixels::MAX)
                    .child(gutter().pl(edge).child(self.render_main(window, cx))),
            )
            .child(
                resizable_panel()
                    .size(PANEL_WIDTH)
                    .size_range(px(360.)..px(540.))
                    .fixed()
                    .visible(docked.is_some())
                    .children(docked.map(|panel| gutter().child(panel))),
            );
        h_flex()
            .size_full()
            .items_start()
            .children((!self.is_apart()).then(|| self.render_rail(cx)))
            .child(div().flex_1().min_w_0().h_full().child(panels))
    }
}

pub(super) fn inbox_news(data: &Workspace, wanted: News) -> Option<Dot> {
    if data.is_on_server() {
        let has = |list| data.inbox_part(list).unread > 0;
        let dot = if has(InboxList::Mentions) {
            Some(Dot::Mention)
        } else {
            has(InboxList::All).then_some(Dot::Other)
        };
        return dot.filter(|dot| is_wanted(*dot, wanted));
    }
    let unread = data
        .inbox()
        .filter(|item| item.is_unread() && !data.is_muted(item));
    unread
        .map(|item| match item.reason {
            InboxReason::Mention => Dot::Mention,
            InboxReason::Reply
            | InboxReason::Assigned
            | InboxReason::Approval
            | InboxReason::Answered
            | InboxReason::Reaction
            | InboxReason::Due
            | InboxReason::Overdue
            | InboxReason::Comment
            | InboxReason::CheckIn
            | InboxReason::DocComment
            | InboxReason::Rule
            | InboxReason::MissedCall => Dot::Other,
        })
        .filter(|dot| is_wanted(*dot, wanted))
        .min_by_key(|dot| *dot != Dot::Mention)
}

/// Whether the user wants to be told about news of this kind.
pub(super) fn is_wanted(dot: Dot, wanted: News) -> bool {
    match wanted {
        News::All => true,
        News::Mentions => dot == Dot::Mention,
        News::Nothing => false,
    }
}

/// A large rounded surface resting on the window frame.
pub(super) fn card(cx: &App) -> Div {
    div()
        .size_full()
        .min_w_0()
        .rounded(rems(1.25))
        .bg(cx.theme().background)
        .sheet(cx)
        .overflow_hidden()
}

/// Dividers between cards stay invisible until someone reaches for them.
pub(super) fn handle_appearance() -> ResizeHandleRenderer {
    Rc::new(|handle, _, cx| {
        let opacity = match handle.state() {
            ResizeHandleState::Idle => 0.,
            ResizeHandleState::Hovered => 0.35,
            ResizeHandleState::Pressed | ResizeHandleState::Dragging => 0.7,
        };
        Some(
            h_flex()
                .flex_none()
                .w(px(1.))
                .h_full()
                .child(
                    div()
                        .flex_none()
                        .w(px(4.))
                        .h(rems(2.5))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground.opacity(opacity)),
                )
                .into_any_element(),
        )
    })
}
