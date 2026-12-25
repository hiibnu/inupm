//! The search page, and finding in the open conversation.

use gpui_kit::{AppContext, Context, Entity, Focusable, Pixels, Point, SharedString, Window};
use inupm_domain::{Dates, Due, InboxSource, MessageFilter};
use inupm_search::{Edge, SearchEvent, SearchKind, SearchView};
use inupm_tasks::{Calendar, DateField};

use super::{Mode, Place, Shell};

impl Shell {
    /// The search page, once it was visited.
    pub fn search(&self) -> Option<&Entity<SearchView>> {
        self.search.as_ref()
    }

    /// Opens the search page, as it was left or with a new search.
    pub fn open_search(
        &mut self,
        search: Option<(SharedString, MessageFilter)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(Place::Search, window, cx);
        if let (Some(page), Some((words, filter))) = (&self.search, search) {
            page.update(cx, |page, cx| {
                page.show(SearchKind::Messages, cx);
                page.search(words, filter, window, cx);
                page.focus(window, cx);
            });
        }
    }

    pub(super) fn ensure_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() {
            return;
        }
        let search = cx.new(|cx| SearchView::new(self.workspace.clone(), window, cx));
        self.subscriptions.push(
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match *event {
                SearchEvent::Open(path) => this.go_to_path(path, window, cx),
                SearchEvent::OpenFile(place, file) => {
                    this.open_found_file(place, file, window, cx);
                }
                SearchEvent::OpenDoc(id) => this.open_doc(id, window, cx),
                SearchEvent::OpenComment(task, comment) => {
                    this.visit_source(InboxSource::Comment(task, comment), window, cx);
                }
                SearchEvent::OpenGoal(id) => this.visit_goal(id, window, cx),
                SearchEvent::PickDay(edge, at) => this.pick_day(edge, at, window, cx),
            }),
        );
        self.search = Some(search);
        self.resume_search(window, cx);
    }

    fn pick_day(
        &mut self,
        edge: Edge,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &self.search else {
            return;
        };
        let (home, page) = (page.focus_handle(cx), page.downgrade());
        let now = self.workspace.read(cx).now();
        let days = (now, Dates::default(), DateField::Day);
        let clear = |this: &mut Self| this.time_picker = None;
        let picker = Calendar::open(
            at,
            days,
            home,
            window,
            cx,
            clear,
            move |dates, window, cx| {
                if let Some(day) = dates.due.map(Due::day) {
                    // An error means the page closed.
                    _ = page.update(cx, |page, cx| page.set_day(edge, day, window, cx));
                }
            },
        );
        self.time_picker = Some(picker);
        cx.notify();
    }

    /// Goes on from the bar in a conversation to its threads as well.
    pub(super) fn search_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.active_chat().read(cx);
        let filter = MessageFilter {
            place: Some(chat.conversation()),
            ..MessageFilter::default()
        };
        let words = chat.find_bar().map(|bar| bar.read(cx).words(cx));
        self.open_search(Some((words.unwrap_or_default(), filter)), window, cx);
    }

    /// Opens the bar in the conversation on screen.
    pub(super) fn find_in_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Work && matches!(self.place, Place::Conversation(_)) {
            self.after_menu(window, cx, |this, window, cx| {
                this.uncover(window, cx);
                let chat = this.active_chat().clone();
                if chat.read(cx).shows_messages() {
                    chat.update(cx, |chat, cx| chat.open_find(window, cx));
                } else {
                    // Another side has a field of its own.
                    this.focus_main(window, cx);
                }
            });
        } else {
            cx.propagate();
        }
    }
}
