//! Conversations, tasks, and documents in windows of their own. They share the
//! workspace, and the main window does everything that happens by the clock.

use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, Context, Focusable, Global, IntoElement,
    ParentElement, SharedString, Styled, TitlebarOptions, WeakEntity, Window, WindowBounds,
    WindowId, WindowOptions,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Root, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div, point, px, rems, size,
};
use inupm_domain::{ConversationId, DocId, TaskId};
use inupm_ui::{TypeScale, notice, text};

use super::{Mode, Place, Shell};
use crate::{APP_NAME, panel::Panel, task_panel::TaskPanel};

/// What a window of its own is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Conversation(ConversationId),
    Task(TaskId),
    Doc(DocId),
}

impl Subject {
    fn place(self) -> Place {
        match self {
            Self::Conversation(id) => Place::Conversation(id),
            Self::Task(id) => Place::Task(id),
            Self::Doc(id) => Place::Doc(id),
        }
    }
}

/// Every open window.
#[derive(Default)]
struct Windows {
    main: Option<AnyWindowHandle>,
    /// Without a handle until the window is there.
    apart: Vec<(Subject, Option<AnyWindowHandle>)>,
    /// What each window shows, also the main one.
    shells: Vec<(AnyWindowHandle, WeakEntity<Shell>)>,
}

impl Global for Windows {}

/// Ends the application with its main window, and goes back to that window
/// when another one closes. Call once at startup.
pub fn init(cx: &mut App) {
    cx.set_global(Windows::default());
    cx.on_window_closed(|cx, id| forget(id, cx)).detach();
}

fn forget(id: WindowId, cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    let main = windows.main;
    windows
        .shells
        .retain(|(handle, _)| handle.window_id() != id);
    if main.is_none_or(|main| main.window_id() == id) {
        cx.quit();
        return;
    }
    let count = windows.apart.len();
    windows
        .apart
        .retain(|(_, handle)| handle.is_none_or(|handle| handle.window_id() != id));
    if windows.apart.len() < count
        && let Some(main) = main
    {
        activate(main, cx);
    }
}

/// Returns false if the window is gone.
fn activate(handle: AnyWindowHandle, cx: &mut App) -> bool {
    handle
        .update(cx, |_, window, _| window.activate_window())
        .is_ok()
}

/// Keeps what is typed in every window, because the application ends.
pub fn finish_windows(cx: &mut App) {
    for (handle, shell) in cx.global::<Windows>().shells.clone() {
        // An error means the window or its content is gone already.
        _ = handle.update(cx, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.finish(window, cx);
                shell.note_session(window, cx);
            })
        });
    }
}

/// Says one sentence in the main window.
pub fn tell_main(words: &'static str, cx: &mut App) {
    if let Some(main) = cx.global::<Windows>().main {
        // An error means it is gone already.
        _ = main.update(cx, |_, window, cx| {
            window.push_notification(notice(move || text(words)), cx);
        });
    }
}

/// Goes on in the main window.
pub(super) fn in_main(
    cx: &mut App,
    then: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>),
) {
    let Some(main) = cx.global::<Windows>().main else {
        return;
    };
    // An error means the window closed, and the application with it.
    _ = main.update(cx, |root, window, cx| {
        let root = root.downcast::<Root>().ok();
        let view = root.map(|root| root.read(cx).view().clone());
        if let Some(shell) = view.and_then(|view| view.downcast::<Shell>().ok()) {
            window.activate_window();
            shell.update(cx, |shell, cx| then(shell, window, cx));
        }
    });
}

/// Whether a conversation is open in a window of its own.
pub(super) fn is_apart(id: ConversationId, cx: &App) -> bool {
    let windows = cx.try_global::<Windows>();
    windows.is_some_and(|windows| {
        let mut apart = windows.apart.iter();
        apart.any(|(subject, _)| *subject == Subject::Conversation(id))
    })
}

/// Closes every window but the main one, for what they show is going away.
pub(super) fn close_apart(cx: &mut App) {
    let apart = std::mem::take(&mut cx.global_mut::<Windows>().apart);
    for (_, handle) in apart {
        // The current window is busy until the update ends.
        cx.defer(move |cx| {
            if let Some(handle) = handle {
                // An error means it is gone already.
                _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        });
    }
}

impl Shell {
    /// Opens something in a window of its own, or goes to the one it has.
    pub fn open_apart(&mut self, subject: Subject, window: &mut Window, cx: &mut Context<Self>) {
        let apart = &cx.global::<Windows>().apart;
        let known = apart.iter().find(|(other, _)| *other == subject);
        if let Some((_, handle)) = known {
            let handle = *handle;
            // This window is busy until the update ends.
            cx.defer(move |cx| {
                if let Some(handle) = handle {
                    activate(handle, cx);
                }
            });
            return;
        }
        // The other window starts with what stands here now.
        self.save_open_text(window, cx);
        if let Subject::Task(task) = subject
            && self.shown_task(cx) == Some(task)
        {
            self.close_panel(false, window, cx);
        }
        cx.global_mut::<Windows>().apart.push((subject, None));
        let title = self.title_of(subject, cx);
        let options = window_options(subject, title, cx);
        let workspace = self.workspace.clone();
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            let handle = window.window_handle();
            let mut apart = cx.global_mut::<Windows>().apart.iter_mut();
            if let Some(known) = apart.find(|(other, _)| *other == subject) {
                known.1 = Some(handle);
            }
            cx.new(|cx| Self::apart(workspace, subject, window, cx))
        });
        cx.spawn(async move |_, cx| {
            if opening.await.is_err() {
                cx.update(|cx| {
                    let apart = &mut cx.global_mut::<Windows>().apart;
                    apart.retain(|(other, _)| *other != subject);
                });
            }
        })
        .detach();
    }

    fn apart(
        workspace: gpui_kit::Entity<inupm_domain::Workspace>,
        subject: Subject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::build(workspace, Some(subject), window, cx);
        shell.arrive(subject.place(), window, cx);
        Self::note_window(window, cx);
        shell
    }

    /// Keeps what is typed when the window closes.
    fn note_window(window: &Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let shells = &mut cx.global_mut::<Windows>().shells;
        shells.push((window.window_handle(), this.clone()));
        window.on_window_should_close(cx, move |window, cx| {
            // An error means the window is closing already.
            _ = this.update(cx, |shell, cx| {
                shell.finish(window, cx);
                shell.note_session(window, cx);
            });
            true
        });
    }

    pub(super) fn start_place(
        subject: Option<Subject>,
        first: ConversationId,
    ) -> (ConversationId, Place) {
        let place = subject.map_or(Place::Conversation(first), Subject::place);
        match place {
            Place::Conversation(id) => (id, place),
            _ => (first, place),
        }
    }

    /// Notes the window that the application lives in.
    pub(super) fn note_main(window: &Window, cx: &mut Context<Self>) {
        cx.global_mut::<Windows>().main = Some(window.window_handle());
        Self::note_window(window, cx);
    }

    /// Whether another window shows a place. A blank document stays that long.
    pub(super) fn is_shown_elsewhere(place: Place, cx: &Context<Self>) -> bool {
        let (me, open) = (cx.entity_id(), cx.windows());
        let mut shells = cx.global::<Windows>().shells.iter();
        shells.any(|(window, shell)| {
            open.contains(window)
                && shell.entity_id() != me
                && shell.upgrade().is_some_and(|it| it.read(cx).place == place)
        })
    }

    /// Whether this window was opened for one thing.
    pub fn is_apart(&self) -> bool {
        self.subject.is_some()
    }

    /// What someone could take to a window of its own from here.
    pub(super) fn subject_here(&self, cx: &App) -> Option<Subject> {
        let subject = match (self.shown_task(cx), self.mode, self.here()) {
            (Some(task), ..) => Subject::Task(task),
            (_, Mode::Work, Place::Conversation(id)) => Subject::Conversation(id),
            (_, Mode::Work, Place::Doc(id)) => Subject::Doc(id),
            _ => return None,
        };
        (self.subject != Some(subject)).then_some(subject)
    }

    fn title_of(&self, subject: Subject, cx: &App) -> SharedString {
        let data = self.workspace.read(cx);
        let title = match subject {
            Subject::Conversation(id) => {
                let chat = data.conversation(id);
                chat.map(|chat| chat.title().into())
            }
            Subject::Task(id) => {
                let task = data.task(id);
                task.map(|task| format!("{} {}", task.key, task.title).into())
            }
            Subject::Doc(id) => {
                let doc = data.doc(id).filter(|doc| !doc.title().is_empty());
                doc.map(|doc| SharedString::from(doc.title().to_owned()))
            }
        };
        title.unwrap_or_else(|| APP_NAME.into())
    }

    /// Keeps the name of the window in step with what it shows.
    pub(super) fn name_window(&self, window: &mut Window, cx: &App) {
        let title = match (self.subject, self.waiting_count(cx)) {
            (Some(subject), _) => self.title_of(subject, cx),
            (None, 0) => APP_NAME.into(),
            (None, count) => format!("({count}) {APP_NAME}").into(),
        };
        window.set_window_title(&title);
    }

    fn save_open_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = match &self.panel {
            Some(Panel::Task(panel)) => Some(panel),
            _ => None,
        };
        for panel in shown.into_iter().chain(&self.task_page) {
            panel.update(cx, |panel, cx| panel.save_fields(window, cx));
        }
    }

    /// Everything that counts as done once the window is gone.
    pub(crate) fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_open_text(window, cx);
        let shown = match &self.panel {
            Some(Panel::Task(panel)) => Some(panel),
            _ => None,
        };
        // Also of tasks that someone left half-written.
        let panels = shown.into_iter().chain(&self.task_page);
        for panel in panels.chain(self.unsent.values()) {
            panel.update(cx, TaskPanel::save_description);
        }
        self.leave_doc(cx);
        for id in self.on_screen().collect::<Vec<_>>() {
            self.leave_messages(id, cx);
        }
    }

    /// Closes the side or the window that has the keyboard. The main window
    /// stays, because the application ends with it.
    pub(super) fn close_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_side(window, cx) {
            return;
        }
        if self.is_apart() {
            self.finish(window, cx);
            window.remove_window();
        } else {
            cx.propagate();
        }
    }

    // A task as a page

    pub(super) fn ensure_task_page(
        &mut self,
        task: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = self.task_page.as_ref();
        if known.is_none_or(|page| page.read(cx).task() != task) {
            let (workspace, shell) = (self.workspace.clone(), cx.weak_entity());
            self.task_page = Some(cx.new(|cx| TaskPanel::new(task, workspace, shell, window, cx)));
        }
        self.mark(cx, |workspace| workspace.read_task(task));
    }

    pub(super) fn focus_task_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.task_page {
            Some(page) => page.focus_handle(cx).focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }

    pub(super) fn render_task_page(&self, id: TaskId, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let (Some(task), Some(page)) = (data.task(id), &self.task_page) else {
            return self.render_gone("window.task_gone", cx);
        };
        let project = data.project(task.project);
        let project = project.map(|project| SharedString::from(&project.name));
        let column = || div().w_full().max_w(rems(48.)).mx_auto();
        v_flex()
            .size_full()
            .child(
                column().child(
                    h_flex()
                        .h(rems(4.75))
                        .px_6()
                        .gap_3()
                        .pt_2()
                        .child(
                            div()
                                .type_heading()
                                .tabular()
                                .child(SharedString::from(&task.key)),
                        )
                        .children(project.map(|name| {
                            div()
                                .min_w_0()
                                .truncate()
                                .type_row()
                                .text_color(cx.theme().muted_foreground)
                                .child(name)
                        })),
                ),
            )
            .child(column().flex_1().min_h_0().child(page.clone()))
            .into_any_element()
    }

    /// The thing a window was for is out of reach. An undo brings it back.
    pub(super) fn render_gone(&self, words: &str, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                div()
                    .type_message()
                    .text_color(cx.theme().muted_foreground)
                    .child(text(words)),
            )
            .children(self.is_apart().then(|| {
                Button::new("close-window")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("window.close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_view(window, cx)))
            }))
            .into_any_element()
    }

    /// The button in the panel of a task.
    pub(super) fn render_apart(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let task = self.shown_task(cx)?;
        Some(
            Button::new("open-apart")
                .ghost()
                .icon(AppIcon::AppWindow)
                .accessibility_label(text("window.new"))
                .tooltip(text("window.new"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_apart(Subject::Task(task), window, cx);
                })),
        )
    }
}

fn window_options(subject: Subject, title: SharedString, cx: &App) -> WindowOptions {
    let room = match subject {
        Subject::Conversation(_) => size(px(780.), px(820.)),
        Subject::Task(_) => size(px(760.), px(860.)),
        Subject::Doc(_) => size(px(920.), px(860.)),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, room, cx))),
        window_min_size: Some(size(px(560.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some(title),
            appears_transparent: true,
            traffic_light_position: Some(point(px(20.), px(19.))),
        }),
        ..TitleBar::window_options()
    }
}
