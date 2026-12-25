//! What was on screen when the application ended, and how it returns. Written
//! as plain `name=value` lines, like the preferences.

use gpui_kit::{
    App, Bounds, Context, DisplayId, Pixels, Size, Window, WindowBounds, component::WindowExt,
    point, px, size,
};
use inupm_domain::{
    ConversationId, DocId, Layout, Permission, ProjectId, Scope, ViewSetup, Workspace, WorkspaceId,
};
use inupm_settings::Section;
use inupm_ui::{Preferences, Start, notice, text, text_count};

use super::{Mode, Place, Shell};
use crate::store::{self, Trouble};

/// The window at the first start.
const FIRST: Size<Pixels> = size(px(1440.), px(900.));
pub const SMALLEST: Size<Pixels> = size(px(960.), px(640.));
/// How much of the window has to be on a screen, so that it can be reached.
const REACHABLE: Pixels = px(120.);

const LAYOUTS: [(&str, Layout); 5] = [
    ("list", Layout::List),
    ("board", Layout::Board),
    ("calendar", Layout::Calendar),
    ("timeline", Layout::Timeline),
    ("overview", Layout::Overview),
];

/// Pages that say nothing else about what they show.
const PAGES: [(&str, Place); 12] = [
    ("inbox", Place::Inbox),
    ("settings", Place::Settings),
    ("search", Place::Search),
    ("channels", Place::Channels),
    ("saved", Place::Saved),
    ("drafts", Place::Drafts),
    ("approvals", Place::Approvals),
    ("goals", Place::Goals),
    ("threads", Place::Threads),
    ("automation", Place::Automation),
    ("apps", Place::Apps),
    ("members", Place::Members),
];

/// The last state of the main window. What a file does not say stays empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    window: Option<WindowBounds>,
    /// The screen that the window was on, by the name the system gives it.
    display: String,
    /// The rest belongs to this workspace.
    workspace: Option<WorkspaceId>,
    place: Option<Place>,
    beside: Option<ConversationId>,
    sidebar: Option<bool>,
    /// The section of the settings, also while another page is open.
    settings: Option<Section>,
    layouts: Vec<(Scope, Layout)>,
}

impl Session {
    /// Reads what [`Self::encode`] wrote, and leaves out what makes no sense.
    pub fn decode(source: &str) -> Self {
        let mut found = Self::default();
        for (name, value) in source.lines().filter_map(|line| line.split_once('=')) {
            let words: Vec<_> = value.split_whitespace().collect();
            match name {
                "window" => found.window = read_window(&words),
                "display" => value.clone_into(&mut found.display),
                "workspace" => found.workspace = read_id(&words).map(WorkspaceId),
                "place" => found.place = read_place(&words),
                "beside" => found.beside = read_id(&words).map(ConversationId),
                "sidebar" => found.sidebar = value.parse().ok(),
                "settings" => {
                    let mut all = Section::ALL.into_iter();
                    found.settings = all.find(|section| section.code() == value);
                }
                "layout" => found.layouts.extend(read_layout(&words)),
                _ => {}
            }
        }
        found
    }

    pub fn encode(&self) -> String {
        let layouts = self.layouts.iter().filter_map(|(scope, layout)| {
            let (code, _) = LAYOUTS.iter().find(|(_, it)| it == layout)?;
            Some(("layout", format!("{code} {}", write_scope(*scope))))
        });
        let known = [
            self.window.map(|it| ("window", write_window(it))),
            Some(("display", self.display.clone())),
            self.workspace.map(|it| ("workspace", it.0.to_string())),
            self.place
                .and_then(write_place)
                .map(|place| ("place", place)),
            self.beside.map(|it| ("beside", it.0.to_string())),
            self.sidebar.map(|it| ("sidebar", it.to_string())),
            self.settings.map(|it| ("settings", it.code().to_owned())),
        ];
        let lines = known.into_iter().flatten().chain(layouts);
        let lines: Vec<_> = lines
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        lines.join("\n")
    }

    /// Where the window opens: where it was, if that is still on a screen.
    pub fn window(&self, cx: &App) -> (WindowBounds, Option<DisplayId>) {
        let displays = cx.displays();
        let known = displays.iter().find(|display| {
            // An error means that the system has no name for it.
            display
                .uuid()
                .is_ok_and(|it| it.to_string() == self.display)
        });
        let place = known.and_then(|display| {
            let bounds = fit(self.window?, display.visible_bounds())?;
            Some((bounds, Some(display.id())))
        });
        place.unwrap_or_else(|| {
            let known = self.window.map_or(FIRST, |it| it.get_bounds().size);
            let screen = cx.primary_display().map(|it| it.visible_bounds().size);
            let size = known.max(&SMALLEST);
            let size = screen.map_or(size, |screen| size.min(&screen.max(&SMALLEST)));
            (WindowBounds::centered(None, size, cx), None)
        })
    }
}

/// The same window, no larger than the screen. `None` if too little of it would
/// be there.
fn fit(window: WindowBounds, screen: Bounds<Pixels>) -> Option<WindowBounds> {
    let mut bounds = window.get_bounds();
    bounds.size = bounds.size.min(&screen.size).max(&SMALLEST);
    let is_reachable = bounds.right() > screen.left() + REACHABLE
        && bounds.left() + REACHABLE < screen.right()
        && bounds.top() >= screen.top()
        && bounds.top() + REACHABLE < screen.bottom();
    is_reachable.then_some(match window {
        WindowBounds::Windowed(_) => WindowBounds::Windowed(bounds),
        WindowBounds::Maximized(_) => WindowBounds::Maximized(bounds),
        WindowBounds::Fullscreen(_) => WindowBounds::Fullscreen(bounds),
    })
}

fn write_window(window: WindowBounds) -> String {
    let kind = match window {
        WindowBounds::Windowed(_) => "windowed",
        WindowBounds::Maximized(_) => "maximized",
        WindowBounds::Fullscreen(_) => "fullscreen",
    };
    let bounds = window.get_bounds();
    let (origin, size) = (bounds.origin, bounds.size);
    let numbers = [origin.x, origin.y, size.width, size.height].map(|it| it.as_f32().round());
    format!(
        "{kind} {} {} {} {}",
        numbers[0], numbers[1], numbers[2], numbers[3]
    )
}

fn read_window(words: &[&str]) -> Option<WindowBounds> {
    let [kind, numbers @ ..] = words else {
        return None;
    };
    let numbers: Vec<f32> = numbers.iter().filter_map(|it| it.parse().ok()).collect();
    let [x, y, width, height] = numbers[..] else {
        return None;
    };
    // More than any screen, and nothing that is no number.
    if !numbers.iter().all(|it| it.abs() < 100_000.) {
        return None;
    }
    let bounds = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
    match *kind {
        "windowed" => Some(WindowBounds::Windowed(bounds)),
        "maximized" => Some(WindowBounds::Maximized(bounds)),
        "fullscreen" => Some(WindowBounds::Fullscreen(bounds)),
        _ => None,
    }
}

fn read_id(words: &[&str]) -> Option<u64> {
    words.first()?.parse().ok()
}

fn write_scope(scope: Scope) -> String {
    match scope {
        Scope::Mine => "mine".into(),
        Scope::Project(id) => format!("project {}", id.0),
        Scope::Channel(id) => format!("channel {}", id.0),
    }
}

fn read_scope(words: &[&str]) -> Option<Scope> {
    match words {
        ["mine"] => Some(Scope::Mine),
        ["project", id] => Some(Scope::Project(ProjectId(id.parse().ok()?))),
        ["channel", id] => Some(Scope::Channel(ConversationId(id.parse().ok()?))),
        _ => None,
    }
}

fn read_layout(words: &[&str]) -> Option<(Scope, Layout)> {
    let (code, scope) = words.split_first()?;
    let (_, layout) = LAYOUTS.iter().find(|(known, _)| known == code)?;
    Some((read_scope(scope)?, *layout))
}

/// A call has no place to return to, because it ends with the application.
fn write_place(place: Place) -> Option<String> {
    Some(match place {
        Place::Conversation(id) => format!("conversation {}", id.0),
        Place::Tasks(scope) => format!("tasks {}", write_scope(scope)),
        Place::Files(id) => format!("files {}", id.0),
        Place::Docs(id) => format!("docs {}", id.0),
        Place::Doc(id) => format!("doc {}", id.0),
        Place::Call | Place::Task(_) => return None,
        page => {
            let (code, _) = PAGES.iter().find(|(_, it)| *it == page)?;
            (*code).to_owned()
        }
    })
}

fn read_place(words: &[&str]) -> Option<Place> {
    let (code, rest) = words.split_first()?;
    let id = read_id(rest);
    match *code {
        "conversation" => id.map(|id| Place::Conversation(ConversationId(id))),
        "tasks" => read_scope(rest).map(Place::Tasks),
        "files" => id.map(|id| Place::Files(ProjectId(id))),
        "docs" => id.map(|id| Place::Docs(ProjectId(id))),
        "doc" => id.map(|id| Place::Doc(DocId(id))),
        page => {
            let (_, place) = PAGES.iter().find(|(known, _)| *known == page)?;
            Some(*place)
        }
    }
}

fn is_scope_there(scope: Scope, data: &Workspace) -> bool {
    match scope {
        Scope::Mine => true,
        Scope::Project(id) => data.project(id).is_some(),
        Scope::Channel(id) => data.is_visible(id),
    }
}

/// Whether someone could go to a place now.
pub(super) fn is_there(place: Place, data: &Workspace) -> bool {
    match place {
        Place::Conversation(id) => data.is_visible(id),
        Place::Tasks(scope) => is_scope_there(scope, data),
        Place::Files(id) | Place::Docs(id) => data.project(id).is_some(),
        Place::Doc(id) => data.doc(id).is_some(),
        Place::Automation | Place::Apps | Place::Members | Place::Channels | Place::Goals => {
            data.may(Permission::SeeOpenPlaces)
        }
        Place::Task(_) | Place::Call => false,
        _ => true,
    }
}

impl Shell {
    fn session(&self, window: &Window, cx: &App) -> Session {
        // An error means that the system has no name for the screen.
        let display = window.display(cx).and_then(|it| it.uuid().ok());
        let layouts = self.tasks.iter().filter_map(|(scope, view)| {
            let layout = view.read(cx).layout();
            (layout != ViewSetup::first(*scope).layout).then_some((*scope, layout))
        });
        let mut layouts: Vec<_> = layouts.collect();
        // The same every time, so that nothing is written without a change.
        layouts.sort_by_key(|(scope, _)| write_scope(*scope));
        Session {
            window: Some(window.window_bounds()),
            display: display.map_or_default(|it| it.to_string()),
            workspace: Some(self.workspace.read(cx).id()),
            place: Some(self.place),
            beside: self.waits_beside(),
            sidebar: self.sidebar,
            settings: self.settings.as_ref().map(|it| it.read(cx).section()),
            layouts,
        }
    }

    /// Keeps what is on screen for the next start. Only the main window counts.
    pub(super) fn note_session(&self, window: &Window, cx: &mut Context<Self>) {
        if !self.is_apart() {
            store::note_session(self.session(window, cx).encode(), cx);
        }
    }

    /// Follows what is on screen from now on.
    pub(super) fn follow_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        self.subscriptions.extend([
            cx.observe_in(&this, window, |this, _, window, cx| {
                this.note_session(window, cx);
            }),
            cx.observe_window_bounds(window, |this, window, cx| this.note_session(window, cx)),
            Self::follow_sleep(cx),
        ]);
    }

    /// Returns to where someone was. What is gone by now stays at the default.
    pub fn take_up(&mut self, session: &Session, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if !data.is_signed_in() {
            self.show_sign_in(window, cx);
            return;
        }
        let is_same = session.workspace == Some(data.id());
        let place = session.place.filter(|it| is_same && is_there(*it, data));
        let beside = session.beside.filter(|_| is_same && place == session.place);
        let section = session.settings;
        let section = section.filter(|it| Section::offered(data).any(|other| other == *it));
        let layouts: Vec<_> = session
            .layouts
            .iter()
            .filter(|(scope, _)| is_same && is_scope_there(*scope, data))
            .copied()
            .collect();
        for (scope, layout) in layouts {
            self.ensure_tasks(scope, window, cx);
            if let Some(tasks) = self.tasks.get(&scope) {
                tasks.update(cx, |tasks, cx| tasks.set_layout(layout, cx));
            }
        }
        if let Some(place) = place {
            // Nobody saw what stood here first, so it is not left either.
            self.place = place;
            self.visited = vec![place];
            self.arrive(place, window, cx);
        }
        if let Some(beside) = beside {
            self.open_beside(beside, window, cx);
        }
        if let Some(section) = section {
            self.ensure_settings(window, cx);
            if let Some(settings) = &self.settings {
                settings.update(cx, |settings, cx| settings.show(section, cx));
            }
        }
        self.sidebar = session.sidebar;
        if Preferences::get(cx).start == Start::Office {
            self.set_mode(Mode::Office, false, window, cx);
        }
        cx.notify();
    }

    /// Shows other data in the place of everything there is.
    pub(crate) fn show_data(
        &mut self,
        next: Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_workspace(window, cx, |workspace| *workspace = next);
        if !self.workspace.read(cx).is_signed_in() {
            self.show_sign_in(window, cx);
        }
    }

    /// Tells once what happened to the data while the application was closed.
    pub fn tell_start(
        &self,
        trouble: Option<Trouble>,
        sent: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trouble = trouble.map(|trouble| match trouble {
            Trouble::Busy => "data.busy",
            Trouble::Older => "data.older",
            Trouble::Damaged => "data.damaged",
            Trouble::Newer => "data.newer",
            Trouble::Unreadable => "data.unreadable",
        });
        if trouble.is_none() && sent == 0 {
            return;
        }
        // The window shows notices only once it is complete.
        cx.defer_in(window, move |_, window, cx| {
            if sent > 0 {
                let words = move || text_count("data.one_sent", "data.sent", sent as u64);
                window.push_notification(notice(words).autohide(true), cx);
            }
            if let Some(words) = trouble {
                // It stays, because it says that something is missing.
                window.push_notification(notice(move || text(words)), cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn a_session_survives_saving() {
        let session = Session {
            window: Some(WindowBounds::Fullscreen(bounds(-12., 40., 1200., 800.))),
            display: "a-screen".into(),
            workspace: Some(WorkspaceId(2)),
            place: Some(Place::Tasks(Scope::Project(ProjectId(3)))),
            beside: Some(ConversationId(7)),
            sidebar: Some(false),
            settings: Some(Section::System),
            layouts: vec![
                (Scope::Mine, Layout::Calendar),
                (Scope::Channel(ConversationId(4)), Layout::Board),
            ],
        };
        assert_eq!(Session::decode(&session.encode()), session);
        assert_eq!(Session::decode(""), Session::default());
    }

    #[test]
    fn every_place_but_a_call_has_words() {
        let places = [
            Place::Conversation(ConversationId(1)),
            Place::Tasks(Scope::Mine),
            Place::Files(ProjectId(1)),
            Place::Docs(ProjectId(2)),
            Place::Doc(DocId(9)),
        ];
        for place in places.into_iter().chain(PAGES.map(|(_, place)| place)) {
            let words = write_place(place).expect("words");
            let words: Vec<_> = words.split_whitespace().collect();
            assert_eq!(read_place(&words), Some(place));
        }
        assert_eq!(write_place(Place::Call), None);
    }

    #[test]
    fn nonsense_is_left_out() {
        let source = "window=windowed 1 2 NaN 4\nplace=tasks project x\nbeside=\n\
                      sidebar=perhaps\nlayout=board nowhere\nlayout=spiral mine\nnew=1\nno line";
        assert_eq!(Session::decode(source), Session::default());
    }

    #[test]
    fn a_window_returns_only_where_it_can_be_reached() {
        let screen = bounds(0., 25., 1400., 875.);
        let there = |window| fit(WindowBounds::Windowed(window), screen);
        let same = bounds(100., 60., 1000., 700.);
        assert_eq!(there(same), Some(WindowBounds::Windowed(same)));
        let large = there(bounds(0., 30., 3000., 2000.)).expect("it");
        assert_eq!(large.get_bounds().size, screen.size);
        assert_eq!(there(bounds(1390., 60., 1000., 700.)), None);
        assert_eq!(there(bounds(100., 0., 1000., 700.)), None);
        assert_eq!(there(bounds(100., 890., 1000., 700.)), None);
    }
}
