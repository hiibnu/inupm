mod account;
mod approvals;
mod apps;
mod arrange;
mod automation;
mod beside;
mod calls;
mod commands;
mod conversations;
mod drafts;
mod frame;
mod goals;
mod inbox;
mod keep;
mod kept_panel;
mod later;
mod looks;
mod managing;
mod managing_projects;
mod meetings;
mod navigation;
mod news;
mod office;
mod people;
mod project_report;
mod projects;
mod refused;
mod returning;
mod search;
mod send;
mod server;
mod session;
mod settings;
mod side_panel;
mod sidebar;
mod sidebar_menus;
mod slash;
mod tabs;
mod task_actions;
mod tasks;
mod threads;
mod windows;
mod workspaces;

use std::collections::HashMap;

use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, ScrollHandle, Styled, Subscription, WeakEntity, Window,
    base::Presence as MotionPresence,
    component::{ActiveTheme, resizable::ResizableState, v_flex},
    div, linear_color_stop, linear_gradient,
    prelude::FluentBuilder,
    px,
};
use inupm_channels::ChannelsView;
use inupm_chat::{ChatView, ThreadView};
use inupm_domain::{ApprovalId, ConversationId, TaskId, Workspace};
use inupm_inbox::{DraftsView, InboxView, SavedView};
use inupm_office::OfficeView;
use inupm_search::SearchView;
use inupm_settings::SettingsView;
use inupm_tasks::{Scope, TasksView, menus::Floating};
use inupm_ui::{Appearance, Locale, Preferences, app_tokens, follow_system};

use crate::{
    ClosePanel, OpenSettings, SearchMessages, ToggleOffice, ToggleSwitcher,
    approvals::{ApprovalPanel, ApprovalsView},
    goals::GoalsView,
    panel::Panel,
    switcher::Switcher,
    task_panel::TaskPanel,
    threads::ThreadsView,
};

pub use navigation::Mode;
pub use news::{follow_system_notices, let_colleagues_answer, let_count_show, let_notices_ring};
pub use session::{SMALLEST, Session};
pub use windows::{
    Subject, finish_others, finish_windows, init as follow_windows, let_main_window_hide,
    session_now, show_main, tell_main, with_main,
};

use self::{
    arrange::DropMark, beside::Split, navigation::Place, news::Live, returning::Returning,
    tabs::Pages,
};
pub(crate) use account::Warning;
pub(crate) use arrange::{DraggedRow, DraggedSection, ROW_CONTEXT};
pub(crate) use conversations::Form;
pub(crate) use managing::DetailsAction;
use workspaces::Manage;

/// Below this width the sidebar hides until it is asked for.
const COLLAPSE_BELOW: Pixels = px(1080.);
const PANEL_WIDTH: Pixels = px(416.);
const TITLE_BAR: Pixels = px(52.);
const RAIL: Pixels = px(84.);
/// Frame visible around the cards.
const GUTTER: Pixels = px(12.);

/// Identifies the notification about a new task.
struct TaskCreated;
/// Identifies the notification about a deleted task.
struct TaskDeleted;

pub struct Shell {
    workspace: Entity<Workspace>,
    /// What this window was opened for, unless it is the main one.
    subject: Option<Subject>,
    chat: Entity<ChatView>,
    split: Split,
    /// Built on first visit, then kept so the map stays where it was.
    office: Option<Entity<OfficeView>>,
    /// Built on first visit, then kept with its filter and undo history.
    inbox: Option<Entity<InboxView>>,
    /// Built on first visit, then kept on the section last read.
    settings: Option<Entity<SettingsView>>,
    /// Built on first visit, then kept with its words, filters, and results.
    search: Option<Entity<SearchView>>,
    /// Built on first visit, then kept with its words and filter.
    channels: Option<Entity<ChannelsView>>,
    /// Built on first visit, then kept with its undo history.
    saved: Option<Entity<SavedView>>,
    /// Built on first visit, then kept with its undo history.
    drafts: Option<Entity<DraftsView>>,
    /// Built on first visit, then kept with its selection.
    approvals: Option<Entity<ApprovalsView>>,
    /// Built on first visit, then kept on its quarter.
    goals: Option<Entity<GoalsView>>,
    manage: Manage,
    /// Built on first visit, then kept with its selection.
    threads: Option<Entity<ThreadsView>>,
    /// Built on first visit, then kept with their scroll position and filters.
    tasks: HashMap<Scope, Entity<TasksView>>,
    pages: Pages,
    returning: Returning,
    /// A task that has the whole window.
    task_page: Option<Entity<TaskPanel>>,
    mode: Mode,
    place: Place,
    back: Vec<Place>,
    forward: Vec<Place>,
    /// Every place once, the latest first. Unlike `back`, going back counts as
    /// a visit.
    visited: Vec<Place>,
    /// Stays set while the panel animates out.
    panel: Option<Panel>,
    is_panel_open: bool,
    panel_scroll: ScrollHandle,
    /// Around the right panel, whatever it shows.
    panel_focus: FocusHandle,
    /// What had the keyboard when the panel was opened from it.
    opener: Option<FocusHandle>,
    /// Panels of other tasks that still hold unsent text.
    unsent: HashMap<TaskId, Entity<TaskPanel>>,
    /// Requests that left the panel with a reason half-written.
    unsent_reasons: HashMap<ApprovalId, Entity<ApprovalPanel>>,
    /// Threads that left the panel while a message in them was being changed.
    unsent_replies: Vec<Entity<ThreadView>>,
    sidebar: Option<bool>,
    sidebar_scroll: ScrollHandle,
    drop_mark: Option<DropMark>,
    /// The dialog that shows it owns it.
    switcher: Option<WeakEntity<Switcher>>,
    /// The language on screen. Some texts are stored and must follow it.
    locale: Locale,
    live: Live,
    /// Where someone chooses the time for a message.
    time_picker: Option<Floating>,
    /// How many tasks that came back someone was told about.
    told_repeats: usize,
    /// Keyboard commands take effect at once; pointer commands may animate.
    is_animated: bool,
    layout: Entity<ResizableState>,
    /// Whether the right panel got its starting width. See [`Self::size_panel`].
    is_panel_sized: bool,
    focus: FocusHandle,
    subscriptions: Vec<Subscription>,
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut shell = Self::build(workspace, None, window, cx);
        Self::note_main(window, cx);
        shell.follow_session(window, cx);
        shell.chat.update(cx, |chat, cx| chat.focus(window, cx));
        // Once it is known where the last session goes on.
        cx.defer_in(window, |shell, window, cx| shell.name_window(window, cx));
        shell
    }

    fn build(
        workspace: Entity<Workspace>,
        subject: Option<Subject>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = workspace.read(cx);
        let known = data.first_conversation();
        let first = known.unwrap_or_else(|| {
            // A workspace on a server can have none, and says so then.
            let any = data.conversations().first();
            any.map_or(ConversationId(0), |chat| chat.id)
        });
        let (first, place) = Self::start_place(subject, first);
        let chat = cx.new(|cx| ChatView::new(workspace.clone(), first, window, cx));
        let layout = cx.new(|_| ResizableState::default());
        let mut subscriptions = vec![
            cx.observe_window_bounds(window, Self::size_panel),
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow_workspace(window, cx);
            }),
            cx.subscribe_in(&chat, window, Self::follow_chat),
            Self::keep_keyboard(window, cx),
            cx.observe_window_activation(window, |this, window, cx| {
                this.see_fresh(window, cx);
                this.name_window(window, cx);
                this.watch_call(window, cx);
            }),
            cx.observe_window_visibility(window, |this, _, window, cx| {
                this.watch_call(window, cx);
            }),
            cx.observe_window_appearance(window, |_, _, cx| {
                if Preferences::get(cx).appearance == Appearance::System {
                    follow_system(cx);
                }
            }),
            cx.observe_global_in::<Preferences>(window, Self::follow_preferences),
        ];
        subscriptions.extend(Self::follow_talk(window, cx));
        let told_repeats = workspace.read(cx).repeats().len();
        let shell = Self {
            workspace,
            subject,
            chat,
            split: Split::new(cx),
            office: None,
            inbox: None,
            settings: None,
            search: None,
            channels: None,
            saved: None,
            drafts: None,
            approvals: None,
            goals: None,
            manage: Manage::default(),
            threads: None,
            tasks: HashMap::new(),
            pages: Pages::default(),
            returning: Returning::default(),
            task_page: None,
            mode: Mode::Work,
            place,
            back: Vec::new(),
            forward: Vec::new(),
            visited: vec![place],
            panel: None,
            is_panel_open: false,
            panel_scroll: ScrollHandle::new(),
            panel_focus: cx.focus_handle(),
            opener: None,
            unsent: HashMap::new(),
            unsent_reasons: HashMap::new(),
            unsent_replies: Vec::new(),
            sidebar: None,
            sidebar_scroll: ScrollHandle::new(),
            drop_mark: None,
            switcher: None,
            locale: Preferences::get(cx).locale,
            live: Live::default(),
            time_picker: None,
            told_repeats,
            is_animated: true,
            layout,
            is_panel_sized: false,
            focus: cx.focus_handle(),
            subscriptions,
        };
        cx.defer_in(window, Self::keep_time);
        shell
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn chat(&self) -> &Entity<ChatView> {
        &self.chat
    }

    pub fn office(&self) -> Option<&Entity<OfficeView>> {
        self.office.as_ref()
    }

    pub fn workspace(&self) -> &Entity<Workspace> {
        &self.workspace
    }

    pub fn is_panel_open(&self) -> bool {
        self.is_panel_open
    }

    /// The width of the docked right panel, including its margin.
    pub fn panel_width(&self, cx: &App) -> Option<Pixels> {
        self.layout.read(cx).sizes().get(2).copied()
    }

    /// Changes the workspace, and announces it only if something changed.
    fn mark(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Workspace) -> bool) {
        self.workspace.update(cx, |workspace, cx| {
            if edit(workspace) {
                cx.notify();
            }
        });
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "driver")]
        crate::frames::begin();
        let frame = app_tokens(cx).frame;
        let backdrop = linear_gradient(
            135.,
            linear_color_stop(frame[0], 0.),
            linear_color_stop(frame[1], 1.),
        );
        if let Some(cover) = self.render_cover(cx) {
            // Without the shortcuts of what it covers.
            return div()
                .size_full()
                .bg(backdrop)
                .text_color(cx.theme().foreground)
                .child(cover)
                .into_any_element();
        }
        let is_overlay = self.is_panel_floating(window);
        let duration = {
            let motion = cx.theme().motion_tokens();
            if self.is_panel_open {
                motion.duration_normal
            } else {
                motion.duration_fast
            }
        };
        let sample = MotionPresence::new("side-panel", self.is_panel_open && self.panel.is_some())
            .transition(self.motion(duration, cx))
            .sample(window, cx);
        let side = if sample.should_render() {
            self.render_panel(sample.progress, is_overlay, cx)
                .map(IntoElement::into_any_element)
        } else {
            None
        };
        let (docked, floating) = if is_overlay {
            (None, side)
        } else {
            (side, None)
        };

        let body = self.render_layout(docked, window, cx);
        let root = Self::listen_for_navigation(v_flex(), cx)
            .id("shell")
            .key_context("Shell")
            .track_focus(&self.focus)
            .size_full()
            .bg(backdrop)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.after_menu(window, cx, |this, window, cx| {
                    this.open_settings(None, window, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &ToggleSwitcher, window, cx| {
                this.after_menu(window, cx, Self::open_switcher);
            }))
            .on_action(cx.listener(|this, _: &SearchMessages, window, cx| {
                this.after_menu(window, cx, |this, window, cx| {
                    this.open_search(None, window, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &ToggleOffice, window, cx| {
                this.after_menu(window, cx, |this, window, cx| {
                    let next = match this.mode {
                        Mode::Work => Mode::Office,
                        Mode::Office => Mode::Work,
                    };
                    this.set_mode(next, false, window, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &ClosePanel, window, cx| {
                if !this.cancel_drag(window, cx) {
                    this.close_panel(false, window, cx);
                }
            }))
            .children(self.time_picker.as_ref().map(Floating::render))
            .child(self.render_title_bar(self.is_sidebar_open(window), cx))
            .child(div().relative().flex_1().min_h_0().child(body).when_some(
                floating,
                |area, panel| {
                    area.child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .h_full()
                            .w(PANEL_WIDTH)
                            .pb(GUTTER)
                            .pr(GUTTER)
                            .occlude()
                            .child(panel),
                    )
                },
            ));
        #[cfg(feature = "perf")]
        let root = root.child(crate::perf::marker());
        #[cfg(feature = "driver")]
        let root = root.children(crate::frames::meter());
        root.into_any_element()
    }
}
