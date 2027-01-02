//! Conversations, tasks, and documents in windows of their own. They share the
//! workspace, and the main window does everything that happens by the clock.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, ClickEvent, Context, Entity, Focusable,
    Global, IntoElement, ParentElement, Pixels, SharedString, Size, Styled, Task, TitlebarOptions,
    WeakEntity, Window, WindowBounds, WindowId, WindowOptions,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Root, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div, point, px, rems, size,
};
use inupm_domain::{ConversationId, DocId, TaskId};
use inupm_ui::{Sight, TypeScale, notice, text};

use super::{
    Mode, Place, Shell,
    kept_panel::KeptPanel,
    news::show_count,
    returning::Returning,
    session::{Kept, Session, display_of, is_there, on_screen, size_on_screen},
};
use crate::{APP_NAME, panel::Panel, store, task_panel::TaskPanel};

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

/// How many windows return after a restart.
pub(super) const MOST: usize = 8;
const SMALLEST: Size<Pixels> = size(px(560.), px(480.));
/// Between windows that have no place of their own.
const STEP: Pixels = px(28.);

/// A window as it was when the application ended.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Apart {
    pub subject: Subject,
    pub window: Option<WindowBounds>,
    /// The screen that it was on, by the name the system gives it.
    pub display: String,
    pub sights: Vec<Sight>,
    pub kept: Kept,
    pub panel: Option<KeptPanel>,
}

impl Apart {
    pub fn new(subject: Subject) -> Self {
        Self {
            subject,
            window: None,
            display: String::new(),
            sights: Vec::new(),
            kept: Kept::default(),
            panel: None,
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
    /// Those that came back, as they were, until someone turns to them.
    behind: Vec<Apart>,
    /// Those that open once someone turns to the main window, see [`Shell::start_behind`].
    waiting: Vec<Apart>,
    /// Conversations whose window shows something else than their messages.
    away: Vec<ConversationId>,
}

impl Global for Windows {}

/// Puts the main window away. Tests and scripts leave it out, and there closing it
/// ends the application.
struct Hider(Hide);

type Hide = Rc<dyn Fn(&mut Window, &mut App)>;

impl Global for Hider {}

/// Lets the application go on without its main window, so that news and reminders
/// still arrive. Call once at startup.
pub fn let_main_window_hide(cx: &mut App, hide: impl Fn(&mut Window, &mut App) + 'static) {
    cx.set_global(Hider(Rc::new(hide)));
}

/// Ends the application once its main window is gone, and goes back to that window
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
    let apart = &windows.apart;
    let is_open = |it: &Apart| apart.iter().any(|(subject, _)| *subject == it.subject);
    windows.behind.retain(is_open);
    if windows.apart.len() < count
        && let Some(main) = main
    {
        activate(main, cx);
        store::note_change(cx);
    }
}

/// What every other open window shows.
pub(super) fn others(cx: &Context<Shell>) -> Vec<Entity<Shell>> {
    let (me, open) = (cx.entity_id(), cx.windows());
    let shells = cx.global::<Windows>().shells.iter();
    let others = shells.filter(|(window, shell)| shell.entity_id() != me && open.contains(window));
    others.filter_map(|(_, shell)| shell.upgrade()).collect()
}

/// A conversation goes on under another ID, and so does its window.
pub(super) fn rename(from: ConversationId, to: ConversationId, cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    for (subject, _) in &mut windows.apart {
        if *subject == Subject::Conversation(from) {
            *subject = Subject::Conversation(to);
        }
    }
    windows.away.retain(|id| *id != from);
}

/// Returns false if the window is gone.
fn activate(handle: AnyWindowHandle, cx: &mut App) -> bool {
    handle
        .update(cx, |_, window, _| window.activate_window())
        .is_ok()
}

/// Brings the main window forward, wherever it is.
pub fn show_main(cx: &mut App) {
    cx.activate(true);
    if let Some(main) = cx.try_global::<Windows>().and_then(|it| it.main) {
        activate(main, cx);
    }
}

/// The same for every window but this one, which is being changed.
pub fn finish_others(window: &Window, cx: &mut App) {
    let this = window.window_handle();
    for (handle, shell) in cx.global::<Windows>().shells.clone() {
        if handle != this {
            // An error means the window or its content is gone already.
            _ = handle.update(cx, |_, window, cx| {
                shell.update(cx, |shell, cx| shell.finish(window, cx))
            });
        }
    }
}

/// Keeps what is typed in every window, because the application ends.
pub fn finish_windows(cx: &mut App) {
    for (handle, shell) in cx.global::<Windows>().shells.clone() {
        // An error means the window or its content is gone already.
        _ = handle.update(cx, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.finish(window, cx);
            })
        });
    }
}

/// What the main window and the others show now, to save it. `None` once the
/// main window is gone: closing it noted the last state.
pub fn session_now(cx: &mut App) -> Option<String> {
    let windows = cx.global::<Windows>();
    let main = windows.main?;
    let mut shells = windows.shells.iter();
    let (_, shell) = shells.find(|(handle, _)| *handle == main)?;
    let shell = shell.clone();
    let session = main.update(cx, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.session(window, cx).encode())
    });
    // An error means it is gone already.
    session.ok()?.ok()
}

/// Every window but the main one, in the order in which they were opened.
pub(super) fn all_apart(cx: &mut App) -> Vec<Apart> {
    let windows = cx.global::<Windows>();
    let (apart, shells) = (windows.apart.clone(), windows.shells.clone());
    let (behind, waiting) = (windows.behind.clone(), windows.waiting.clone());
    let apart = apart.into_iter().map(|(subject, handle)| {
        let shell = shells.iter().find(|(other, _)| Some(*other) == handle);
        let known = shell.and_then(|(handle, shell)| {
            // An error means it closes right now.
            let state = handle.update(cx, |_, window, cx| {
                shell.update(cx, |shell, cx| Apart {
                    subject,
                    window: Some(window.window_bounds()),
                    display: display_of(window, cx),
                    sights: shell.sights_at(subject.place(), cx),
                    kept: shell.kept(subject.place(), cx),
                    // The window returns with its subject, whatever it shows.
                    panel: shell
                        .kept_panel(cx)
                        .filter(|_| shell.place == subject.place()),
                })
            });
            state.ok()?.ok()
        });
        // One that is still opening will be where it was.
        let before = || behind.iter().find(|it| it.subject == subject).cloned();
        known.or_else(before).unwrap_or_else(|| Apart::new(subject))
    });
    apart.chain(waiting).take(MOST).collect()
}

/// Says one sentence in the main window.
pub fn tell_main(words: &'static str, cx: &mut App) {
    with_main(cx, |window, cx| {
        window.push_notification(notice(move || text(words)), cx);
    });
}

/// Does something in the main window, and leaves it where it is.
pub fn with_main(cx: &mut App, then: impl FnOnce(&mut Window, &mut App)) {
    if let Some(main) = cx.try_global::<Windows>().and_then(|it| it.main) {
        // An error means it is gone already.
        _ = main.update(cx, |_, window, cx| then(window, cx));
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

/// Whether someone reads a conversation in a window of its own. Nobody has seen
/// one that came back until they turn to it, or one that shows its files.
pub(super) fn is_apart(id: ConversationId, cx: &App) -> bool {
    let chat = Subject::Conversation(id);
    let windows = cx.try_global::<Windows>();
    windows.is_some_and(|windows| {
        windows.apart.iter().any(|(subject, _)| *subject == chat)
            && windows.behind.iter().all(|it| it.subject != chat)
            && !windows.away.contains(&id)
    })
}

/// Someone turned to a window that came back.
pub(super) fn note_seen(subject: Subject, cx: &mut App) {
    let behind = &mut cx.global_mut::<Windows>().behind;
    behind.retain(|it| it.subject != subject);
}

/// Closes every window but the main one, for what they show is going away.
pub(super) fn close_apart(cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    windows.behind.clear();
    windows.waiting.clear();
    let apart = std::mem::take(&mut windows.apart);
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
    /// Nobody asked for this window yet, because the computer opened the application.
    /// Nothing in it counts as read, and the other windows wait, until
    /// [`Self::wait_for_someone`] sees someone. Comes before [`Self::take_up`].
    pub fn start_behind(&mut self, session: &Session) {
        self.returning.is_behind = true;
        let window = session.window;
        self.returning.window = window.map(|it| (it, session.display.clone()));
    }

    /// The window is out of sight now, so whoever turns to it wants to see it.
    pub fn wait_for_someone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.returning.turns = Some(cx.observe_window_activation(window, Self::look));
        // It may not have gone.
        self.look(window, cx);
    }

    /// Opens the windows that waited for the main one.
    pub(super) fn open_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = std::mem::take(&mut cx.global_mut::<Windows>().waiting);
        self.open_again(&waiting, window, cx);
    }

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
        let options = window_options(subject, self.title_of(subject, cx), cx);
        self.open_window(subject, options, Returning::default(), cx)
            .detach();
    }

    /// Opens the windows that were there when the application ended, behind
    /// this one. What they were about may be gone.
    pub(super) fn open_again(
        &mut self,
        apart: &[Apart],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.returning.is_behind {
            cx.global_mut::<Windows>().waiting = apart.to_vec();
            return;
        }
        let data = self.workspace.read(cx);
        let is_known = |subject: Subject| match subject {
            Subject::Task(id) => data.task(id).is_some(),
            other => is_there(other.place(), data),
        };
        let apart = apart.iter().filter(|apart| is_known(apart.subject));
        let apart: Vec<_> = apart.take(MOST).cloned().collect();
        if apart.is_empty() {
            return;
        }
        // This window has to be there first, or the others would lie above it.
        cx.defer_in(window, move |this, _, cx| {
            let mut opening = Vec::new();
            for (ix, apart) in apart.into_iter().enumerate() {
                let title = this.title_of(apart.subject, cx);
                let options = window_options(apart.subject, title, cx);
                let options = as_it_was(options, &apart, ix, cx);
                cx.global_mut::<Windows>().behind.push(apart.clone());
                let kept = apart.kept.living(this.workspace.read(cx));
                let place = apart.subject.place();
                let returning = Returning::behind(place, apart.sights, kept, apart.panel);
                opening.push(this.open_window(apart.subject, options, returning, cx));
            }
            cx.spawn(async move |_, cx| {
                for window in opening {
                    window.await;
                }
                // The system puts a new window in front, even without the
                // keyboard.
                cx.update(|cx| {
                    if let Some(main) = cx.global::<Windows>().main {
                        activate(main, cx);
                    }
                });
            })
            .detach();
        });
    }

    fn open_window(
        &self,
        subject: Subject,
        options: WindowOptions,
        returning: Returning,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.global_mut::<Windows>().apart.push((subject, None));
        let workspace = self.workspace.clone();
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            let handle = window.window_handle();
            let mut apart = cx.global_mut::<Windows>().apart.iter_mut();
            if let Some(known) = apart.find(|(other, _)| *other == subject) {
                known.1 = Some(handle);
            }
            cx.new(|cx| Self::apart(workspace, subject, returning, window, cx))
        });
        cx.spawn(async move |_, cx| {
            let opened = opening.await;
            cx.update(|cx| {
                let apart = &mut cx.global_mut::<Windows>().apart;
                match opened {
                    // Someone signed out or went to another workspace while it
                    // was opening.
                    Ok((window, _)) if apart.iter().all(|(_, it)| *it != Some(window)) => {
                        // An error means it is gone already.
                        _ = window.update(cx, |_, window, _| window.remove_window());
                    }
                    Ok(_) => {}
                    Err(_) => apart.retain(|(other, _)| *other != subject),
                }
                store::note_change(cx);
            });
        })
    }

    fn apart(
        workspace: gpui_kit::Entity<inupm_domain::Workspace>,
        subject: Subject,
        returning: Returning,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::build(workspace, Some(subject), window, cx);
        shell.returning = returning;
        shell.subscriptions.extend([
            Self::follow_bounds(window, cx),
            cx.observe_window_activation(window, Self::look),
        ]);
        let this = cx.entity();
        let watch = cx.observe(&this, |shell, _, cx| {
            shell.note_away(cx);
            store::note_change(cx);
        });
        shell.subscriptions.push(watch);
        shell.arrive(subject.place(), window, cx);
        if let Some(panel) = shell.returning.panel.take() {
            shell.return_panel(panel, window, cx);
        }
        Self::note_window(window, cx);
        shell.note_away(cx);
        shell
    }

    /// Tells the other windows whether this one shows the messages that it was
    /// opened for, because only then nobody has to announce them.
    fn note_away(&self, cx: &mut Context<Self>) {
        let Some(Subject::Conversation(id)) = self.subject else {
            return;
        };
        let is_here = self.place == Place::Conversation(id) && self.shows_messages(id, cx);
        let away = &mut cx.global_mut::<Windows>().away;
        if away.contains(&id) != is_here {
            return;
        }
        if is_here {
            away.retain(|other| *other != id);
        } else {
            away.push(id);
        }
        self.workspace.update(cx, |_, cx| cx.notify());
    }

    /// Keeps what is typed when the window closes.
    fn note_window(window: &Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let shells = &mut cx.global_mut::<Windows>().shells;
        shells.push((window.window_handle(), this.clone()));
        window.on_window_should_close(cx, move |window, cx| Self::may_close(&this, window, cx));
    }

    /// What the button does that the title bar draws itself on some Linux desktops.
    /// Nothing else asks there before the window closes.
    pub(super) fn on_close_button(
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let this = cx.weak_entity();
        move |_, window, cx| {
            if Self::may_close(&this, window, cx) {
                window.remove_window();
            }
        }
    }

    /// Hides the window, or gets it ready to close and returns true.
    fn may_close(this: &WeakEntity<Self>, window: &mut Window, cx: &mut App) -> bool {
        // An error means the window is closing already.
        let hide = this.update(cx, |shell, cx| shell.way_to_hide(window, cx));
        if let Ok(Some(hide)) = hide {
            hide(window, cx);
            return false;
        }
        // The same.
        _ = this.update(cx, |shell, cx| {
            shell.finish(window, cx);
            if !shell.is_apart() {
                // The other windows close after this one, and nobody closed
                // them.
                let session = shell.session(window, cx).encode();
                store::note_session(session, cx);
            }
        });
        true
    }

    /// How the window goes out of sight instead of closing. Nothing arrives for
    /// someone who is not signed in, and Windows closes one that is minimized only if
    /// someone asks for that in the taskbar. Some desktops cannot minimize at all.
    fn way_to_hide(&self, window: &Window, cx: &App) -> Option<Hide> {
        let is_meant = cfg!(windows) && !window.is_visible();
        let can_hide = cfg!(target_os = "macos") || window.window_controls().minimize;
        let goes_on = !self.is_apart() && self.workspace.read(cx).is_signed_in();
        let hider = cx.try_global::<Hider>();
        let hider = hider.filter(|_| goes_on && can_hide && !is_meant);
        hider.map(|hider| hider.0.clone())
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
        if let Some(subject) = self.subject {
            window.set_window_title(&self.title_of(subject, cx));
            return;
        }
        let count = self.waiting_count(cx);
        if count == 0 {
            window.set_window_title(APP_NAME);
        } else {
            window.set_window_title(&format!("({count}) {APP_NAME}"));
        }
        show_count(count, cx);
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
        self.finish_settings(cx);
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
        // Whoever saves next takes them along.
        self.workspace.update(cx, |data, _| data.leave_drafts());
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
            let page = cx.new(|cx| TaskPanel::new(task, workspace, shell, window, cx));
            let looks = cx.observe(&page, |this, _, cx| this.tell_looks(cx));
            self.subscriptions.push(looks);
            self.task_page = Some(page);
        }
        if !self.returning.is_behind {
            self.mark(cx, |workspace| workspace.read_task(task));
        }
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

/// Puts a window where it was, or near the middle if nobody could reach it
/// there.
fn as_it_was(options: WindowOptions, apart: &Apart, ix: usize, cx: &App) -> WindowOptions {
    // One that fills a screen would take the place of the main window.
    let window = apart.window.map(|window| match window {
        WindowBounds::Fullscreen(bounds) => WindowBounds::Windowed(bounds),
        other => other,
    });
    let place = window.and_then(|window| on_screen(window, &apart.display, SMALLEST, cx));
    let (window_bounds, display_id) = place.unwrap_or_else(|| {
        let usual = options.window_bounds.unwrap_or_default().get_bounds().size;
        let room = window.map_or(usual, |it| it.get_bounds().size);
        let mut bounds = Bounds::centered(None, size_on_screen(room, SMALLEST, cx), cx);
        let step = STEP * f32::from(u8::try_from(ix).unwrap_or(0));
        bounds.origin += point(step, step);
        (WindowBounds::Windowed(bounds), None)
    });
    WindowOptions {
        window_bounds: Some(window_bounds),
        display_id,
        focus: false,
        ..options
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
        window_min_size: Some(SMALLEST),
        app_id: Some(APP_NAME.into()),
        titlebar: Some(TitlebarOptions {
            title: Some(title),
            appears_transparent: true,
            traffic_light_position: Some(point(px(20.), px(19.))),
        }),
        ..TitleBar::window_options()
    }
}
