//! The application: window, navigation, and the panels around chat and office.

mod approvals;
mod apps;
mod attendance;
mod automation;
mod calls;
mod conversation_panel;
mod custom_emoji;
mod data;
mod devices;
#[cfg(feature = "driver")]
mod frames;
mod goals;
mod heading;
mod holidays;
mod icons;
mod meetings;
mod members;
mod nav;
mod one;
mod pages;
mod panel;
#[cfg(feature = "perf")]
mod perf;
mod person_panel;
mod person_row;
mod pins;
mod project_updates;
mod projects;
mod relate_form;
mod remote;
mod reveal;
mod room_panel;
mod rooms;
mod sales;
mod section_form;
mod shell;
mod shortcuts;
mod startup;
mod store;
mod switcher;
mod task_panel;
mod teams;
mod threads;
mod update;
mod welcome;

use std::{path::Path, sync::Arc, time::Duration};

#[cfg(not(any(feature = "driver", feature = "perf")))]
use gpui_kit::Window;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Entity, KeyBinding, Menu, MenuItem, Result, Task, TaskExt,
    TitlebarOptions, WindowBounds, WindowOptions, actions, component::TitleBar, point, px,
};
use inupm_chat::FindInChat;
use inupm_domain::mock;
use inupm_ui::{Preferences, cmd, text};
use update::Releases;

pub use approvals::ApprovalsView;
pub use apps::AppsView;
pub use automation::RulesView;
pub use calls::CallView;
pub use goals::GoalsView;
pub use members::{MembersView, Side};
pub use projects::ProjectsView;
pub use shell::{
    Mode, Session, Shell, Subject, let_colleagues_answer, let_count_show, let_main_window_hide,
    let_notices_ring, show_main,
};
pub use shortcuts::SHORTCUTS;
pub use startup::{Starter, let_it_start_itself};
pub use switcher::{Choice, Command, Switcher};
pub use threads::ThreadsView;
pub use update::{UpdateProblem, Updater, let_it_update};

/// Working name. Everything that shows the product name reads this. Linux finds
/// the icon of a window by it, in the file `inupm.desktop`.
pub const APP_NAME: &str = "inupm";

/// What Windows groups notices by. A working name as well.
const APP_ID: &str = "inupm.desktop";

/// Scripts and measurements run beside the application of the person.
const IS_ALONE: bool = cfg!(not(any(feature = "driver", feature = "perf")));

/// The computer opened the application, and nobody asked for its window.
const BACKGROUND: &str = "--background";

actions!(
    inupm,
    [
        Quit,
        ToggleSidebar,
        ToggleOffice,
        GoBack,
        GoForward,
        PreviousConversation,
        NextConversation,
        ClosePanel,
        ToggleSwitcher,
        OpenSettings,
        SearchMessages,
        NewChat,
        BrowseChannels,
        OpenThreads,
        ShowMessages,
        ShowFiles,
        ShowDocs,
        ShowTasks,
        /// Closes the side or the window with the keyboard.
        CloseView,
        OpenBeside,
        ToggleUnreadOnly,
        RowUp,
        RowDown,
        /// Goes to what the latest notice was about.
        OpenLatestNews,
        /// Asks to be left alone for an hour, or ends that.
        ToggleQuiet,
    ]
);

pub fn run() {
    #[cfg(feature = "perf")]
    perf::begin();
    let folder = store::folder();
    let is_behind = IS_ALONE && std::env::args_os().any(|it| it == BACKGROUND);
    let mut lock = None;
    if let Some(folder) = folder.as_ref().filter(|_| IS_ALONE) {
        lock = one::take(folder, is_behind);
        if lock.is_none() {
            return;
        }
    }
    let application = gpui_kit::application().with_assets(icons::AppAssets);
    // Someone chose the icon in the Dock while no window was in sight.
    application.on_reopen(show_main);
    application.run(move |cx| {
        init(cx);
        #[cfg(not(feature = "perf"))]
        let_colleagues_answer(cx);
        #[cfg(not(any(feature = "driver", feature = "perf")))]
        meet_system(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        if let Some(lock) = lock {
            store::hold(lock, cx);
        }
        let opening = launch(folder.as_deref(), is_behind, cx);
        if IS_ALONE {
            one::listen(cx);
            // One that saves nothing is not the one that people go on with.
            if let Some(releases) = Releases::of_this_build().filter(|_| !store::is_busy(cx)) {
                let_it_update(cx, Arc::new(releases));
            }
        }
        if is_behind {
            stay_behind(opening, cx).detach_and_log_err(cx);
        } else {
            opening.detach_and_log_err(cx);
            cx.activate(true);
        }
    });
}

/// Everything that reaches people outside the window.
#[cfg(not(any(feature = "driver", feature = "perf")))]
fn meet_system(cx: &mut App) {
    let bell = inupm_media::Bell::new();
    let_notices_ring(cx, move || bell.ring());
    let_main_window_hide(cx, put_away);
    #[cfg(target_os = "macos")]
    {
        let (badge, awake) = (
            inupm_media::Badge::default(),
            inupm_media::Awake::for_news(),
        );
        let_count_show(cx, move |count| badge.show(count));
        // It lasts as long as the application.
        std::mem::forget(awake);
    }
    if let Some(autostart) = inupm_media::Autostart::new(BACKGROUND) {
        let autostart = Arc::new(autostart);
        let_it_start_itself(cx, autostart.clone());
        // A copy that someone is working on does not take the place of the real one.
        if cfg!(not(debug_assertions)) {
            cx.background_spawn(async move {
                if let Err(error) = autostart.mend() {
                    eprintln!("{APP_NAME}: it may not open with the computer: {error}");
                }
            })
            .detach();
        }
    }
}

/// Keeps the main window out of sight until someone asks for it. On macOS it was never
/// shown. Elsewhere it waits in the taskbar, where the system shows it for a moment.
fn stay_behind(
    opening: Task<Result<(AnyWindowHandle, Entity<Shell>)>>,
    cx: &mut App,
) -> Task<Result<()>> {
    /// How long a system may take to put a new window away. Until then it may say that
    /// someone turned to it.
    const GOES: Duration = Duration::from_secs(1);

    cx.spawn(async move |cx| {
        let (window, shell) = opening.await?;
        if !cfg!(target_os = "macos") {
            window.update(cx, |_, window, _| window.minimize_window())?;
        }
        cx.background_executor().timer(GOES).await;
        window.update(cx, |_, window, cx| {
            shell.update(cx, |shell, cx| shell.wait_for_someone(window, cx));
        })
    })
}

/// Takes the main window out of sight while the application goes on. macOS hides the
/// whole application, and its icon in the Dock brings it back. Elsewhere the window
/// waits in the taskbar.
#[cfg(not(any(feature = "driver", feature = "perf")))]
fn put_away(window: &mut Window, cx: &mut App) {
    /// How long macOS takes to end a full screen. It hides none.
    const LEAVES: Duration = Duration::from_secs(1);

    if !cfg!(target_os = "macos") {
        window.minimize_window();
    } else if window.is_fullscreen() {
        window.toggle_fullscreen();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(LEAVES).await;
            cx.update(|cx| cx.hide());
        })
        .detach();
    } else {
        cx.hide();
    }
}

/// Opens the main window as the application does: a folder without anything in
/// it means that nobody signed in yet, and one that cannot be read does not say
/// who did. With `is_behind` nobody asked for the window, see [`Shell::start_behind`].
pub fn launch(
    folder: Option<&Path>,
    is_behind: bool,
    cx: &mut App,
) -> Task<Result<(AnyWindowHandle, Entity<Shell>)>> {
    launch_at(folder, remote::address(), is_behind, cx)
}

fn launch_at(
    folder: Option<&Path>,
    server: Option<remote::Address>,
    is_behind: bool,
    cx: &mut App,
) -> Task<Result<(AnyWindowHandle, Entity<Shell>)>> {
    let mut left = folder.map(|folder| store::open(folder, cx));
    if let Some(left) = &mut left {
        left.workspace.get_or_insert_with(mock::first_start);
    }
    show(left.unwrap_or_default(), server, is_behind, cx)
}

/// Opens the main window with everything as it was left in a folder. Without
/// anything there it shows the sample to the one it belongs to, and without a
/// folder nothing is kept.
pub fn start(
    folder: Option<&Path>,
    cx: &mut App,
) -> Task<Result<(AnyWindowHandle, Entity<Shell>)>> {
    let left = folder.map(|folder| store::open(folder, cx));
    show(left.unwrap_or_default(), remote::address(), false, cx)
}

fn show(
    left: store::Left,
    server: Option<remote::Address>,
    is_behind: bool,
    cx: &mut App,
) -> Task<Result<(AnyWindowHandle, Entity<Shell>)>> {
    let mut data = left.workspace.unwrap_or_else(mock::workspace);
    let server = server.map(|address| remote::prepare(address, &mut data, cx));
    if server.is_none() && !data.leave_unlinked() {
        data = mock::first_start();
    }
    let session = Session::decode(&left.session);
    let usual = window_options(&session, cx);
    let bounds = usual.window_bounds.map(|bounds| match bounds {
        // macOS would show one that fills a screen. It does so again once someone comes.
        WindowBounds::Fullscreen(bounds) if is_behind => WindowBounds::Windowed(bounds),
        other => other,
    });
    let options = WindowOptions {
        window_bounds: bounds,
        // Elsewhere a window that was never shown is in no taskbar.
        show: !(is_behind && cfg!(target_os = "macos")),
        focus: !is_behind,
        ..usual
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        let workspace = cx.new(|_| data);
        store::watch(&workspace, cx);
        if let Some(prepared) = server {
            remote::begin(prepared, &workspace, cx);
        }
        let shell = cx.new(|cx| {
            let mut shell = Shell::new(workspace, window, cx);
            if is_behind {
                shell.start_behind(&session);
            }
            shell.take_up(&session, window, cx);
            shell.tell_start(left.trouble, left.sent, window, cx);
            shell.meet_server(window, cx);
            shell
        });
        #[cfg(feature = "perf")]
        perf::start(&shell, window, cx);
        shell
    })
}

/// Theme, language, and shortcuts. Shared with the interface tests.
pub fn init(cx: &mut App) {
    cx.set_app_identity(APP_ID, APP_NAME);
    inupm_ui::init(cx);
    shell::follow_windows(cx);
    shell::follow_system_notices(cx);
    inupm_channels::init(cx);
    inupm_chat::init(cx);
    inupm_docs::init(cx);
    inupm_files::init(cx);
    inupm_inbox::init(cx);
    inupm_office::init(cx);
    inupm_search::init(cx);
    inupm_tasks::init(cx);
    pages::init(cx);
    task_panel::init(cx);
    calls::init(cx);
    let shell = Some("Shell");
    let row = Some(shell::ROW_CONTEXT);
    cx.bind_keys([
        KeyBinding::new(cmd!("q"), Quit, None),
        KeyBinding::new(cmd!(","), OpenSettings, shell),
        KeyBinding::new(cmd!("k"), ToggleSwitcher, shell),
        KeyBinding::new(cmd!("k"), ToggleSwitcher, Some(switcher::CONTEXT)),
        KeyBinding::new(cmd!("shift-f"), SearchMessages, shell),
        KeyBinding::new(cmd!("n"), NewChat, shell),
        KeyBinding::new(cmd!("shift-l"), BrowseChannels, shell),
        KeyBinding::new(cmd!("shift-t"), OpenThreads, shell),
        KeyBinding::new(cmd!("1"), ShowMessages, shell),
        KeyBinding::new(cmd!("2"), ShowFiles, shell),
        KeyBinding::new(cmd!("3"), ShowDocs, shell),
        KeyBinding::new(cmd!("4"), ShowTasks, shell),
        KeyBinding::new(cmd!("f"), FindInChat, shell),
        // The kit searches inside the field with this, which matters only in code.
        KeyBinding::new(cmd!("f"), FindInChat, Some("Shell > Input")),
        KeyBinding::new(cmd!("\\"), ToggleSidebar, shell),
        KeyBinding::new(cmd!("shift-o"), ToggleOffice, shell),
        KeyBinding::new(cmd!("["), GoBack, shell),
        KeyBinding::new(cmd!("]"), GoForward, shell),
        // The kit indents text with these, which matters only in code.
        KeyBinding::new(cmd!("["), GoBack, Some("Shell > Input")),
        KeyBinding::new(cmd!("]"), GoForward, Some("Shell > Input")),
        KeyBinding::new("alt-up", PreviousConversation, shell),
        KeyBinding::new("alt-down", NextConversation, shell),
        KeyBinding::new("escape", ClosePanel, shell),
        KeyBinding::new(cmd!("w"), CloseView, shell),
        KeyBinding::new(cmd!("shift-u"), ToggleUnreadOnly, shell),
        // Without a place: outside macOS, the kit opens its inspector with this in a
        // debug build, and only a later binding of the same kind comes before it.
        KeyBinding::new(cmd!("shift-i"), OpenLatestNews, None),
        KeyBinding::new(cmd!("shift-m"), ToggleQuiet, shell),
        KeyBinding::new(cmd!("enter"), OpenBeside, row),
        // More specific than the bindings of the field itself.
        KeyBinding::new(cmd!("enter"), OpenBeside, Some("Switcher > Input")),
        KeyBinding::new("alt-shift-up", RowUp, row),
        KeyBinding::new("alt-shift-down", RowDown, row),
    ]);
    set_menus(cx);
    let mut shown = Preferences::get(cx).locale;
    cx.observe_global::<Preferences>(move |cx| {
        let locale = Preferences::get(cx).locale;
        if locale != shown {
            shown = locale;
            set_menus(cx);
        }
    })
    .detach();
}

fn set_menus(cx: &mut App) {
    cx.set_menus(vec![Menu::new(APP_NAME).items([
        MenuItem::action(text("settings.open"), OpenSettings),
        MenuItem::separator(),
        MenuItem::action(text("nav.quit"), Quit),
    ])]);
}

fn window_options(session: &Session, cx: &App) -> WindowOptions {
    let (bounds, display_id) = session.window(cx);
    WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        // GPUI slows windows in the background, which would spoil a measurement.
        #[cfg(feature = "perf")]
        inactive_frame_interval: None,
        window_min_size: Some(shell::SMALLEST),
        app_id: Some(APP_NAME.into()),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_NAME.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(20.), px(19.))),
        }),
        ..TitleBar::window_options()
    }
}
