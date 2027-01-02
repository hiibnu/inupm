//! What pages looked like before the application ended: their filters, and
//! where they were scrolled to. A page gets it back when someone opens it,
//! because most of them stay closed.

mod choices;

use std::collections::HashMap;

use gpui_kit::{App, Context, Entity, EntityId, SharedString, Subscription, Window, WindowBounds};
use inupm_domain::{ConversationId, DocHome, FileScope, MessageFilter, ViewId, ViewSetup};
use inupm_inbox::Filter;
use inupm_search::SearchKind;
use inupm_tasks::Scope;
use inupm_ui::{Chosen, Returns, Sight};

use super::{
    Place, Shell,
    kept_panel::KeptPanel,
    session::{Kept, is_there},
    windows,
};
use crate::store;

/// Places whose filters or scroll position are kept, those visited last.
pub(super) const RECENT: usize = 30;

/// How a page of tasks is set up, and the saved view it started from.
pub(super) type Look = (ViewSetup, Option<ViewId>);

/// What the search page looks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Search {
    pub kind: SearchKind,
    pub filter: MessageFilter,
    pub words: String,
}

/// What waits for its page, those visited last first.
#[derive(Default)]
pub(super) struct Returning {
    pub sights: Vec<(Place, Vec<Sight>)>,
    pub looks: Vec<(Scope, Look)>,
    pub pages: Vec<(Place, Chosen)>,
    pub inbox: Filter,
    pub search: Option<Search>,
    /// A window that came back behind the main one, or a main one that the computer
    /// opened. Nobody has looked at it yet, so nothing in it counts as read.
    pub is_behind: bool,
    /// How such a main window was, and the name of its screen. One that is out of
    /// sight does not say that it fills the screen.
    pub window: Option<(WindowBounds, String)>,
    /// Waits for someone to turn to it.
    pub turns: Option<Subscription>,
    /// The panel of such a window.
    pub panel: Option<KeptPanel>,
    /// Follows the panel on screen.
    pub panel_watch: Option<Subscription>,
    /// Pages whose changes are followed, to save where they are scrolled to.
    watched: HashMap<EntityId, Subscription>,
}

impl Returning {
    /// For a window about one thing that returns behind the main one.
    pub(super) fn behind(
        place: Place,
        sights: Vec<Sight>,
        kept: Kept,
        panel: Option<KeptPanel>,
    ) -> Self {
        Self {
            sights: [(place, sights)].into_iter().chain(kept.sights).collect(),
            looks: kept.looks,
            pages: kept.pages,
            panel,
            is_behind: true,
            ..Self::default()
        }
    }
}

/// Any page that can return to where it was.
trait Page {
    fn sights(&self, cx: &App) -> Vec<Sight>;
    fn return_to(&self, sights: &[Sight], cx: &mut App);
    fn chosen(&self, cx: &App) -> Chosen;
    fn choose_again(&self, chosen: &Chosen, window: &mut Window, cx: &mut App);
    fn watch(&self, watched: &mut HashMap<EntityId, Subscription>, cx: &mut App);
}

impl<T: Returns> Page for Entity<T> {
    fn sights(&self, cx: &App) -> Vec<Sight> {
        self.read(cx).sights(cx)
    }

    fn return_to(&self, sights: &[Sight], cx: &mut App) {
        self.update(cx, |page, cx| page.return_to(sights, cx));
    }

    fn chosen(&self, cx: &App) -> Chosen {
        self.read(cx).chosen(cx)
    }

    fn choose_again(&self, chosen: &Chosen, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.choose_again(chosen, window, cx));
    }

    fn watch(&self, watched: &mut HashMap<EntityId, Subscription>, cx: &mut App) {
        watched
            .entry(self.entity_id())
            .or_insert_with(|| cx.observe(self, |_, cx| store::note_change(cx)));
    }
}

/// The sides of a conversation that are pages have their own places.
fn places_of(place: Place) -> impl Iterator<Item = Place> {
    let sides = match place {
        Place::Conversation(id) => Some([
            Place::Tasks(Scope::Channel(id)),
            Place::ChatFiles(id),
            Place::ChatDocs(id),
        ]),
        _ => None,
    };
    [place].into_iter().chain(sides.into_iter().flatten())
}

impl Shell {
    /// The page of a place, once it was visited. A conversation is no page,
    /// because one view shows them all.
    fn page(&self, place: Place) -> Option<&dyn Page> {
        fn page<T: Returns>(view: Option<&Entity<T>>) -> Option<&dyn Page> {
            view.map(|view| view as &dyn Page)
        }
        match place {
            Place::Tasks(scope) => page(self.tasks.get(&scope)),
            Place::Files(id) => page(self.files(FileScope::Project(id))),
            Place::Docs(id) => page(self.docs(DocHome::Project(id))),
            Place::ChatFiles(id) => page(self.files(FileScope::Chat(id))),
            Place::ChatDocs(id) => page(self.docs(DocHome::Channel(id))),
            Place::Doc(id) => page(self.pages.docs.get(&id)),
            Place::Inbox => page(self.inbox.as_ref()),
            Place::Settings => page(self.settings.as_ref()),
            Place::Search => page(self.search.as_ref()),
            Place::Channels => page(self.channels.as_ref()),
            Place::Saved => page(self.saved.as_ref()),
            Place::Drafts => page(self.drafts.as_ref()),
            Place::Approvals => page(self.approvals.as_ref()),
            Place::Goals => page(self.goals.as_ref()),
            Place::Threads => page(self.threads.as_ref()),
            Place::Automation => page(self.manage.rules.as_ref()),
            Place::Apps => page(self.manage.apps.as_ref()),
            Place::Members => page(self.manage.members.as_ref()),
            Place::Projects => page(self.manage.projects.as_ref()),
            Place::Attendance => page(self.manage.attendance.as_ref()),
            Place::Sales => page(self.manage.sales.as_ref()),
            Place::Task(_) => page(self.task_page.as_ref()),
            Place::Conversation(_) | Place::Call => None,
        }
    }

    /// Where a conversation is scrolled to, in the view that showed it last.
    fn sight_in_chat(&self, id: ConversationId, cx: &App) -> Option<Sight> {
        let own = self.view_of(id);
        let all = std::iter::once(&self.chat).chain(self.split.views());
        let mut views = std::iter::once(own).chain(all.filter(|view| *view != own));
        views.find_map(|view| view.read(cx).sight(id, cx))
    }

    /// Where a place is scrolled to. Nothing at its usual start.
    pub(super) fn sights_at(&self, place: Place, cx: &App) -> Vec<Sight> {
        let waiting = self.returning.sights.iter().find(|(it, _)| *it == place);
        if let Some((_, sights)) = waiting {
            return sights.clone();
        }
        if let Place::Conversation(id) = place {
            return self.sight_in_chat(id, cx).into_iter().collect();
        }
        self.page(place).map_or_default(|page| page.sights(cx))
    }

    /// The places visited lately, the last first, and those that still wait for
    /// a visit.
    fn recent_places(
        &self,
        waiting: impl Iterator<Item = Place>,
        cx: &App,
    ) -> impl Iterator<Item = Place> {
        let visited = self.visited.iter().take(RECENT).copied();
        let mut places: Vec<Place> = Vec::new();
        for place in visited.flat_map(places_of).chain(waiting) {
            if !places.contains(&place) {
                places.push(place);
            }
        }
        let data = self.workspace.read(cx);
        places.retain(|place| is_there(*place, data));
        places.into_iter()
    }

    /// The same for every place visited lately, the last first.
    pub(super) fn recent_sights(&self, cx: &App) -> Vec<(Place, Vec<Sight>)> {
        let waiting = self.returning.sights.iter().map(|(place, _)| *place);
        self.recent_places(waiting, cx)
            .map(|place| (place, self.sights_at(place, cx)))
            .filter(|(_, sights)| !sights.is_empty())
            .take(RECENT)
            .collect()
    }

    /// Every page of tasks that looks different from a new one.
    pub(super) fn recent_looks(&self, cx: &App) -> Vec<(Scope, Look)> {
        let open = self.tasks.iter().filter_map(|(scope, tasks)| {
            let (setup, view) = tasks.read(cx).setup();
            let is_new = view.is_none() && *setup == ViewSetup::first(*scope);
            (!is_new).then(|| (*scope, (setup.clone(), view)))
        });
        let mut open: Vec<_> = open.collect();
        // A map has no order of its own, and the same state has to be written
        // in the same words.
        open.sort_by_cached_key(|(scope, _)| {
            let mut visited = self.visited.iter();
            let at = visited.position(|it| places_of(*it).any(|it| it == Place::Tasks(*scope)));
            (at.unwrap_or(usize::MAX), format!("{scope:?}"))
        });
        let waiting = self.returning.looks.iter().cloned();
        open.into_iter().chain(waiting).take(RECENT).collect()
    }

    pub(super) fn inbox_filter(&self, cx: &App) -> Filter {
        let inbox = self.inbox.as_ref();
        inbox.map_or(self.returning.inbox, |inbox| inbox.read(cx).filter())
    }

    pub(super) fn searched(&self, cx: &App) -> Option<Search> {
        let Some(page) = &self.search else {
            return self.returning.search.clone();
        };
        let page = page.read(cx);
        let search = Search {
            kind: page.kind(),
            filter: page.filter(),
            words: page.words(cx).to_string(),
        };
        (search != Search::default()).then_some(search)
    }

    /// Sets a new page of tasks up as it was.
    pub(super) fn resume_tasks(
        &mut self,
        scope: Scope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut looks = self.returning.looks.iter();
        let Some(ix) = looks.position(|(it, _)| *it == scope) else {
            return;
        };
        let (_, (setup, view)) = self.returning.looks.remove(ix);
        if let Some(tasks) = self.tasks.get(&scope) {
            tasks.update(cx, |tasks, cx| tasks.resume(&setup, view, window, cx));
        }
    }

    pub(super) fn resume_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((page, search)) = self.search.clone().zip(self.returning.search.take()) else {
            return;
        };
        let filter = search.filter.living(self.workspace.read(cx));
        page.update(cx, |page, cx| {
            page.show(search.kind, cx);
            page.search(SharedString::from(search.words), filter, window, cx);
        });
    }

    /// Someone turned to a window that came back.
    pub(super) fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.returning.is_behind && window.is_window_active() {
            self.returning.is_behind = false;
            let was = self.returning.window.take();
            if matches!(was, Some((WindowBounds::Fullscreen(_), _))) && !window.is_fullscreen() {
                window.toggle_fullscreen();
            }
            for id in self.on_screen().collect::<Vec<_>>() {
                self.enter_conversation(id, cx);
            }
            if let Place::Task(task) = self.place {
                self.mark(cx, |workspace| workspace.read_task(task));
            }
            self.read_panel(cx);
            if let Some(subject) = self.subject {
                windows::note_seen(subject, cx);
            } else {
                self.open_waiting(window, cx);
            }
            // The sidebar of the main window no longer announces it.
            self.workspace.update(cx, |_, cx| cx.notify());
        }
    }

    /// Scrolls what is on screen now to where it was before the application
    /// ended, and follows it from now on.
    pub(super) fn come_back(&mut self, cx: &mut Context<Self>) {
        for place in self.places_here() {
            let mut watched = std::mem::take(&mut self.returning.watched);
            if let Place::Conversation(id) = place {
                let view = self.view_of(id);
                watched
                    .entry(view.entity_id())
                    .or_insert_with(|| cx.observe(view, |_, _, cx| store::note_change(cx)));
            } else if let Some(page) = self.page(place) {
                page.watch(&mut watched, cx);
            }
            self.returning.watched = watched;
            self.return_one(place, cx);
        }
    }

    fn return_one(&mut self, place: Place, cx: &mut Context<Self>) {
        let is_ready = matches!(place, Place::Conversation(_)) || self.page(place).is_some();
        let mut waiting = self.returning.sights.iter();
        let ix = waiting.position(|(it, _)| *it == place);
        let Some(ix) = ix.filter(|_| is_ready) else {
            return;
        };
        let (_, sights) = self.returning.sights.remove(ix);
        if let Place::Conversation(id) = place {
            if let Some(sight) = sights.first() {
                let view = self.view_of(id).clone();
                view.update(cx, |view, cx| view.return_to(*sight, cx));
            }
        } else if let Some(page) = self.page(place) {
            page.return_to(&sights, cx);
        }
    }
}
