//! What was on screen when the application ended, and how it returns. Written
//! as plain `name=value` lines, like the preferences.

mod kept;
mod lines;

use gpui_kit::{
    App, Bounds, Context, DisplayId, Pixels, Size, Subscription, Window, WindowBounds,
    component::WindowExt, point, px, size,
};
use inupm_domain::{
    Capability, ConversationId, DocId, Layout, Permission, ProjectId, Scope, ViewSetup, Workspace,
    WorkspaceId,
};
use inupm_inbox::Filter;
use inupm_settings::Section;
use inupm_ui::{Chosen, Preferences, Sight, Start, notice, text, text_count};

use super::{
    Mode, Place, Shell,
    kept_panel::KeptPanel,
    returning::{Look, RECENT, Search},
    windows::{self, Apart},
};
use crate::store::{self, Trouble};
pub(super) use kept::Kept;

/// The window at the first start.
const FIRST: Size<Pixels> = size(px(1440.), px(900.));
pub const SMALLEST: Size<Pixels> = size(px(960.), px(640.));
/// Scroll positions of one place, which has one for every column of a board.
const PARTS: usize = 16;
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
const PAGES: [(&str, Place); 15] = [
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
    ("projects", Place::Projects),
    ("attendance", Place::Attendance),
    ("sales", Place::Sales),
];

/// The last state of the windows. What a file does not say stays empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub(super) window: Option<WindowBounds>,
    /// The screen that the window was on, by the name the system gives it.
    pub(super) display: String,
    /// The rest belongs to this workspace.
    workspace: Option<WorkspaceId>,
    place: Option<Place>,
    beside: Option<ConversationId>,
    sidebar: Option<bool>,
    /// The section of the settings, also while another page is open.
    settings: Option<Section>,
    /// From a file of an earlier version. [`Self::looks`] says more.
    layouts: Vec<(Scope, Layout)>,
    looks: Vec<(Scope, Look)>,
    /// What someone chose on other pages.
    pages: Vec<(Place, Chosen)>,
    inbox: Filter,
    search: Option<Search>,
    /// Where the places visited last were scrolled to.
    sights: Vec<(Place, Vec<Sight>)>,
    panel: Option<KeptPanel>,
    apart: Vec<Apart>,
}

impl Session {
    pub fn workspace(&self) -> Option<WorkspaceId> {
        self.workspace
    }

    /// Where someone was, without anything that they typed or chose there. It
    /// waits while others may sign in.
    #[must_use]
    pub fn place_alone(&self) -> Self {
        Self {
            workspace: self.workspace,
            place: self.place,
            ..Self::default()
        }
    }

    /// Reads what [`Self::encode`] wrote, and leaves out what makes no sense.
    pub fn decode(source: &str) -> Self {
        let mut found = Self::default();
        // The lines after a window tell more about it.
        let mut is_apart_known = false;
        for (name, value) in source.lines().filter_map(|line| line.split_once('=')) {
            let words: Vec<_> = value.split_whitespace().collect();
            match name {
                "window" => found.window = read_window(&words),
                "display" => value.clone_into(&mut found.display),
                "workspace" => found.workspace = read_id(&words).map(WorkspaceId),
                "place" => found.place = read_place(&words).filter(|it| !is_side(*it)),
                "beside" => found.beside = read_id(&words).map(ConversationId),
                "sidebar" => found.sidebar = value.parse().ok(),
                "settings" => {
                    let mut all = Section::ALL.into_iter();
                    found.settings = all.find(|section| section.code() == value);
                }
                "layout" => push(&mut found.layouts, RECENT, read_layout(&words)),
                "tasks" => push(&mut found.looks, RECENT, lines::read_look(&words)),
                "page" => kept::add(&mut found.pages, lines::read_page(&words)),
                "inbox" => found.inbox = lines::read_filter(value).unwrap_or_default(),
                "search" => found.search = lines::read_search(value),
                "at" => kept::add_sight(&mut found.sights, lines::read_place_sight(&words)),
                "panel" => found.panel = lines::read_panel(&words),
                "panel-at" => lines::read_depth(value, &mut found.panel),
                "apart" => {
                    let subject = lines::read_subject(&words);
                    let subject = subject.filter(|it| found.apart.iter().all(|a| a.subject != *it));
                    is_apart_known = subject.is_some() && found.apart.len() < windows::MOST;
                    push(&mut found.apart, windows::MOST, subject.map(Apart::new));
                }
                more if is_apart_known => {
                    if let Some(apart) = found.apart.last_mut() {
                        match more {
                            "apart-window" => apart.window = read_window(&words),
                            "apart-display" => value.clone_into(&mut apart.display),
                            "apart-at" => push(&mut apart.sights, PARTS, lines::read_sight(&words)),
                            "apart-panel" => apart.panel = lines::read_panel(&words),
                            "apart-panel-at" => lines::read_depth(value, &mut apart.panel),
                            more => apart.kept.read(more, &words),
                        }
                    }
                }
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
        let looks = self.looks.iter();
        let looks = looks.map(|(scope, look)| ("tasks", lines::write_look(*scope, look)));
        let pages = self.pages.iter();
        let pages = pages.filter_map(|(place, chosen)| lines::write_page(*place, chosen));
        let inbox = lines::write_filter(self.inbox).map(|filter| ("inbox", filter));
        let search = self.search.as_ref().and_then(lines::write_search);
        let sights = self.sights.iter();
        let sights = sights.flat_map(|(place, sights)| lines::write_sights(*place, sights));
        let apart = self.apart.iter().flat_map(|apart| {
            let window = apart.window.map(|it| ("apart-window", write_window(it)));
            let sights = apart.sights.iter();
            [("apart", lines::write_subject(apart.subject))]
                .into_iter()
                .chain(window)
                .chain([("apart-display", apart.display.clone())])
                .chain(sights.map(|sight| ("apart-at", lines::write_sight(sight))))
                .chain(apart.kept.write())
                .chain(
                    apart
                        .panel
                        .map(|it| ("apart-panel", lines::write_panel(it.about))),
                )
                .chain(
                    apart
                        .panel
                        .and_then(|it| lines::write_depth(it.depth))
                        .map(|depth| ("apart-panel-at", depth)),
                )
        });
        let lines = known.into_iter().flatten().chain(layouts).chain(looks);
        let lines = lines.chain(pages.map(|page| ("page", page))).chain(inbox);
        let lines = lines.chain(search.map(|search| ("search", search)));
        let lines = lines.chain(sights.map(|sight| ("at", sight)));
        let panel = self.panel.iter().flat_map(|panel| {
            let depth = lines::write_depth(panel.depth);
            let about = ("panel", lines::write_panel(panel.about));
            std::iter::once(about).chain(depth.map(|depth| ("panel-at", depth)))
        });
        let lines = lines.chain(panel).chain(apart);
        let lines: Vec<_> = lines
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        lines.join("\n")
    }

    /// Where the window opens: where it was, if that is still on a screen.
    pub fn window(&self, cx: &App) -> (WindowBounds, Option<DisplayId>) {
        let known = self.window;
        known
            .and_then(|window| on_screen(window, &self.display, SMALLEST, cx))
            .unwrap_or_else(|| {
                let size = known.map_or(FIRST, |it| it.get_bounds().size);
                let size = size_on_screen(size, SMALLEST, cx);
                (WindowBounds::centered(None, size, cx), None)
            })
    }
}

fn push<T>(all: &mut Vec<T>, most: usize, next: Option<T>) {
    if all.len() < most {
        all.extend(next);
    }
}

/// The window on the screen that it was on. `None` if that is gone, or if too
/// little of the window would be there.
pub(super) fn on_screen(
    window: WindowBounds,
    display: &str,
    smallest: Size<Pixels>,
    cx: &App,
) -> Option<(WindowBounds, Option<DisplayId>)> {
    let displays = cx.displays();
    let mut displays = displays.iter();
    // An error means that the system has no name for it.
    let known = displays.find(|it| it.uuid().is_ok_and(|it| it.to_string() == display))?;
    let bounds = fit(window, known.visible_bounds(), smallest)?;
    Some((bounds, Some(known.id())))
}

/// A size that has room on the first screen.
pub(super) fn size_on_screen(size: Size<Pixels>, smallest: Size<Pixels>, cx: &App) -> Size<Pixels> {
    let screen = cx.primary_display().map(|it| it.visible_bounds().size);
    let size = size.max(&smallest);
    screen.map_or(size, |screen| size.min(&screen.max(&smallest)))
}

/// The name that the system gives the screen of a window.
pub(super) fn display_of(window: &Window, cx: &App) -> String {
    // An error means that the system has no name for the screen.
    let display = window.display(cx).and_then(|it| it.uuid().ok());
    display.map_or_default(|it| it.to_string())
}

/// The same window, no larger than the screen. `None` if too little of it would
/// be there.
fn fit(
    window: WindowBounds,
    screen: Bounds<Pixels>,
    smallest: Size<Pixels>,
) -> Option<WindowBounds> {
    let mut bounds = window.get_bounds();
    bounds.size = bounds.size.min(&screen.size).max(&smallest);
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
        Place::ChatFiles(id) => format!("chat-files {}", id.0),
        Place::ChatDocs(id) => format!("chat-docs {}", id.0),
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
        "chat-files" => id.map(|id| Place::ChatFiles(ConversationId(id))),
        "chat-docs" => id.map(|id| Place::ChatDocs(ConversationId(id))),
        "doc" => id.map(|id| Place::Doc(DocId(id))),
        page => {
            let (_, place) = PAGES.iter().find(|(known, _)| *known == page)?;
            Some(*place)
        }
    }
}

/// A part of a conversation, which is no place to open.
fn is_side(place: Place) -> bool {
    matches!(place, Place::ChatFiles(_) | Place::ChatDocs(_))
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
    let needed = match place {
        Place::Inbox => Some(Capability::Inbox),
        Place::Saved => Some(Capability::Pins),
        Place::Threads => Some(Capability::Threads),
        Place::Approvals => Some(Capability::Approvals),
        Place::Goals => Some(Capability::Goals),
        Place::Automation => Some(Capability::Automation),
        Place::Apps => Some(Capability::Apps),
        Place::Members => Some(Capability::Members),
        Place::Attendance => Some(Capability::Attendance),
        Place::Sales => Some(Capability::Sales),
        Place::Files(_) | Place::ChatFiles(_) => Some(Capability::Files),
        Place::Docs(_) | Place::Doc(_) | Place::ChatDocs(_) => Some(Capability::Documents),
        _ => None,
    };
    if !needed.is_none_or(|it| data.offers(it)) {
        return false;
    }
    match place {
        Place::Conversation(id) | Place::ChatFiles(id) | Place::ChatDocs(id) => data.is_visible(id),
        Place::Tasks(scope) => is_scope_there(scope, data),
        Place::Files(id) | Place::Docs(id) => data.project(id).is_some(),
        Place::Doc(id) => data.doc(id).is_some(),
        // The list holds secrets there, and only managers get it.
        Place::Apps if data.is_on_server() => data.may(Permission::ConnectApps),
        // The clock of a server counts.
        Place::Attendance => data.is_on_server() && data.may(Permission::SeeOpenPlaces),
        Place::Sales => data.sees_sales(),
        Place::Automation
        | Place::Apps
        | Place::Members
        | Place::Projects
        | Place::Channels
        | Place::Goals => data.may(Permission::SeeOpenPlaces),
        Place::Task(_) | Place::Call => false,
        _ => true,
    }
}

impl Shell {
    /// What is on screen, also in the windows that were opened from here.
    pub(super) fn session(&self, window: &Window, cx: &mut Context<Self>) -> Session {
        let was = self.returning.window.clone();
        let (bounds, display) =
            was.unwrap_or_else(|| (window.window_bounds(), display_of(window, cx)));
        // While nobody is in, whoever left is the one who comes back.
        if let Some(left) = self.left_session(cx) {
            return Session {
                window: Some(bounds),
                display,
                ..left.clone()
            };
        }
        let apart = windows::all_apart(cx);
        Session {
            window: Some(bounds),
            display,
            workspace: Some(self.workspace.read(cx).id()),
            place: Some(self.place),
            beside: self.waits_beside(),
            sidebar: self.sidebar,
            settings: self.settings.as_ref().map(|it| it.read(cx).section()),
            layouts: Vec::new(),
            looks: self.recent_looks(cx),
            pages: self.recent_pages(cx),
            inbox: self.inbox_filter(cx),
            search: self.searched(cx),
            sights: self.recent_sights(cx),
            panel: self.kept_panel(cx),
            apart,
        }
    }

    /// Follows what is on screen from now on.
    pub(super) fn follow_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        self.subscriptions.extend([
            cx.observe(&this, |_, _, cx| store::note_change(cx)),
            Self::follow_bounds(window, cx),
            Self::follow_sleep(cx),
        ]);
        self.subscriptions.extend(Self::follow_server(window, cx));
    }

    pub(super) fn follow_bounds(window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.observe_window_bounds(window, |_, _, cx| store::note_change(cx))
    }

    /// Returns to where someone was. What is gone by now stays at the default.
    pub fn take_up(&mut self, session: &Session, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if !data.is_signed_in() {
            self.keep_left(session.place_alone());
            self.show_sign_in(window, cx);
            return;
        }
        let is_same = session.workspace == Some(data.id());
        let place = session.place.filter(|it| is_same && is_there(*it, data));
        let beside = session.beside.filter(|_| is_same && place == session.place);
        let section = session.settings;
        let section = section.filter(|it| Section::offered(data).any(|other| other == *it));
        if is_same {
            self.wait_for_pages(session, cx);
            self.open_again(&session.apart, window, cx);
        }
        if let Some(section) = section {
            self.ensure_settings(window, cx);
            if let Some(settings) = &self.settings {
                settings.update(cx, |settings, cx| settings.show(section, cx));
            }
        }
        if let Some(place) = place {
            // Nobody saw what stood here first, so it is not left either.
            self.place = place;
            self.visited = vec![place];
            self.arrive(place, window, cx);
        } else {
            self.dress(window, cx);
            self.come_back(cx);
        }
        if let Some(beside) = beside {
            self.open_beside(beside, window, cx);
        }
        self.drop_sides();
        self.sidebar = session.sidebar;
        if Preferences::get(cx).start == Start::Office {
            self.set_mode(Mode::Office, false, window, cx);
        }
        // Without its place it would stand next to something else.
        if let Some(panel) = session.panel.filter(|_| place.is_some()) {
            self.return_panel(panel, window, cx);
        }
        cx.notify();
    }

    /// Hands filters and scroll positions to the pages that open later.
    fn wait_for_pages(&mut self, session: &Session, cx: &App) {
        let data = self.workspace.read(cx);
        let sights = session.sights.iter();
        let sights = sights.filter(|(place, _)| is_there(*place, data));
        self.returning.sights = sights.cloned().collect();
        let mut looks: Vec<(Scope, Look)> = Vec::new();
        for (scope, look) in &session.looks {
            // A second one would come back after the first was reset.
            if looks.iter().all(|(other, _)| other != scope) {
                looks.push((*scope, look.clone()));
            }
        }
        for (scope, layout) in &session.layouts {
            if looks.iter().all(|(other, _)| other != scope) {
                let first = ViewSetup::first(*scope);
                let setup = ViewSetup {
                    layout: *layout,
                    ..first
                };
                looks.push((*scope, (setup, None)));
            }
        }
        looks.retain(|(scope, _)| is_scope_there(*scope, data));
        self.returning.looks = looks;
        let pages = session.pages.iter();
        let pages = pages.filter(|(place, _)| is_there(*place, data));
        self.returning.pages = pages.cloned().collect();
        self.returning.inbox = session.inbox;
        self.returning.search.clone_from(&session.search);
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
    use crate::shell::{Subject, kept_panel::About};
    use inupm_domain::{MemberId, MessageFilter, MessageId, TaskId, ViewId};
    use inupm_search::SearchKind;
    use inupm_ui::Depth;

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
            ..Session::default()
        };
        assert_eq!(Session::decode(&session.encode()), session);
        assert_eq!(Session::decode(""), Session::default());
    }

    fn sight(id: u64) -> Sight {
        Sight {
            part: 2,
            id,
            row: 7,
            past: -12.5,
        }
    }

    fn full() -> Session {
        let mut setup = ViewSetup::first(Scope::Mine);
        setup.filter.query = "rak = besi".into();
        let channel = Place::Conversation(ConversationId(4));
        let page = Place::Tasks(Scope::Project(ProjectId(3)));
        let files = Place::ChatFiles(ConversationId(4));
        let mut chosen = Chosen::default();
        chosen.add("kind", "sheet");
        chosen.add_words("rak: 100% besi");
        Session {
            looks: vec![
                (Scope::Mine, (setup.clone(), None)),
                (Scope::Project(ProjectId(3)), (setup, Some(ViewId(2)))),
            ],
            inbox: Filter::Later,
            search: Some(Search {
                kind: SearchKind::Docs,
                filter: MessageFilter {
                    author: Some(MemberId(3)),
                    ..MessageFilter::default()
                },
                words: "dua  kata = satu".into(),
            }),
            sights: vec![
                (channel, vec![sight(u64::MAX)]),
                (page, vec![sight(5), sight(6)]),
            ],
            pages: vec![(page, chosen.clone()), (Place::Goals, chosen.clone())],
            panel: Some(KeptPanel {
                about: About::Thread(ConversationId(4), MessageId(12)),
                depth: Depth::End,
            }),
            apart: vec![
                Apart {
                    window: Some(WindowBounds::Windowed(bounds(10., 40., 800., 600.))),
                    display: "a-screen".into(),
                    sights: vec![sight(9)],
                    kept: Kept {
                        looks: vec![(Scope::Mine, (ViewSetup::first(Scope::Mine), None))],
                        pages: vec![(files, chosen)],
                        sights: vec![(files, vec![sight(2)])],
                    },
                    panel: Some(KeptPanel {
                        about: About::Task(TaskId(3)),
                        depth: Depth::Past(px(12.5)),
                    }),
                    ..Apart::new(Subject::Conversation(ConversationId(4)))
                },
                Apart::new(Subject::Task(TaskId(8))),
                Apart::new(Subject::Doc(DocId(1))),
            ],
            ..Session::default()
        }
    }

    #[test]
    fn windows_filters_and_positions_survive_saving() {
        assert_eq!(Session::decode(&full().encode()), full());
    }

    #[test]
    fn a_panel_that_makes_no_sense_stays_away() {
        for about in [
            "", "task", "task x", "thread 1", "room 1", "Task 1", "goal -1",
        ] {
            let source = format!("panel={about}\npanel-at=12\npanel-at=end");
            assert_eq!(Session::decode(&source), Session::default(), "{about}");
        }
        for depth in ["NaN", "inf", "-4", "1e9", "END", ""] {
            let source = format!("panel=rule 2\npanel-at={depth}\napart-panel=task 1");
            let panel = Session::decode(&source).panel.expect("a panel");
            assert!(panel.depth.is_start(), "{depth}");
        }
    }

    #[test]
    fn a_damaged_line_takes_nothing_else_along() {
        let whole = full().encode();
        // Every beginning of the file, as if writing it had stopped there.
        for (at, _) in whole.char_indices() {
            Session::decode(&whole[..at]);
        }
        let source = "apart=doc 1\napart=task x\napart-at=0 1 2 3\napart=doc 1\n\
                      apart-at=0 1 2 3\nat=0 1 2 NaN inbox\nat=0 1\nat=0 1 2 3 nowhere\n\
                      tasks=- 00ff mine\ntasks=- é mine\nsearch=messages\ninbox=spam\n\
                      page=words:a\npage=mine\npage=kind goals\napart-page=words:a\n\
                      apart-tasks=- 00ff mine\napart-side-at=0 1 2 3\nplace=chat-docs 1";
        let apart = vec![Apart::new(Subject::Doc(DocId(1)))];
        let rest = Session {
            apart,
            ..Session::default()
        };
        assert_eq!(Session::decode(source), rest);
    }

    #[test]
    fn a_very_long_file_stays_harmless() {
        let line = lines::write_look(Scope::Mine, &full().looks[0].1);
        let lines = (0..50_000).flat_map(|ix| {
            [
                format!("apart=task {ix}\napart-at=0 {ix} 0 0"),
                format!("at=0 {ix} 0 0 conversation {ix}\nat=0 {ix} 0 0 inbox"),
                format!("tasks={line}\nlayout=board mine"),
                format!("page=words:a files {ix}\npage=words:b goals"),
            ]
        });
        let source = lines.collect::<Vec<_>>().join("\n");
        let found = Session::decode(&source);
        assert_eq!(found.apart.len(), windows::MOST);
        assert_eq!(found.sights.len(), RECENT);
        assert_eq!(found.sights[1].1.len(), PARTS);
        assert_eq!((found.looks.len(), found.layouts.len()), (RECENT, RECENT));
        assert_eq!(found.pages.len(), RECENT);

        // Words that nobody would search for are left out of the file.
        let mut long = full();
        long.looks[0].1.0.filter.query = "a".repeat(100_000);
        long.search.as_mut().expect("a search").words = "a".repeat(100_000);
        assert!(long.encode().len() < 4_000);
        assert_eq!(Session::decode(&long.encode()).looks.len(), 2);
    }

    #[test]
    fn every_place_but_a_call_has_words() {
        let places = [
            Place::Conversation(ConversationId(1)),
            Place::Tasks(Scope::Mine),
            Place::Files(ProjectId(1)),
            Place::Docs(ProjectId(2)),
            Place::Doc(DocId(9)),
            Place::ChatFiles(ConversationId(1)),
            Place::ChatDocs(ConversationId(2)),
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
        let there = |window| fit(WindowBounds::Windowed(window), screen, SMALLEST);
        let same = bounds(100., 60., 1000., 700.);
        assert_eq!(there(same), Some(WindowBounds::Windowed(same)));
        let large = there(bounds(0., 30., 3000., 2000.)).expect("it");
        assert_eq!(large.get_bounds().size, screen.size);
        assert_eq!(there(bounds(1390., 60., 1000., 700.)), None);
        assert_eq!(there(bounds(100., 0., 1000., 700.)), None);
        assert_eq!(there(bounds(100., 890., 1000., 700.)), None);
    }
}
