//! How a page of tasks looks, to open it like that again, and where it is
//! scrolled to.

use gpui_kit::{App, Context, Pixels, Window, point, px};
use inupm_domain::{Layout, Row, ViewId, ViewSetup};
use inupm_ui::{Chosen, Returns, Sight, list_sight, return_list};

use super::TasksView;

/// The part of a page that scrolls sideways.
const SIDEWAYS: u16 = u16::MAX;
/// Columns whose place is kept.
const COLUMNS: u16 = 12;

/// Names a row. A heading goes by the task below it.
fn number(rows: &[Row], ix: usize) -> Option<u64> {
    match rows.get(ix)? {
        Row::Task(id) => Some(id.0),
        Row::Heading { .. } => match rows.get(ix + 1)? {
            Row::Task(id) => Some(!id.0),
            Row::Heading { .. } => None,
        },
    }
}

impl TasksView {
    /// How the page is set up, and the saved view that it started from.
    pub fn setup(&self) -> (&ViewSetup, Option<ViewId>) {
        (&self.setup, self.view)
    }

    /// Opens the page as it was left. What is gone by now filters nothing.
    pub fn resume(
        &mut self,
        setup: &ViewSetup,
        view: Option<ViewId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        self.view = view.filter(|id| data.view(*id).is_some_and(|it| it.scope == self.scope));
        self.setup = setup.again(self.scope, data);
        let words = String::from(&*self.setup.filter.query);
        self.search
            .update(cx, |search, cx| search.set_value(words, window, cx));
        self.arrange(cx);
    }

    fn return_columns(&self, sights: &[Sight]) {
        for (part, column) in (1..=COLUMNS).zip(&self.columns) {
            let Some(sight) = sights.iter().find(|sight| sight.part == part) else {
                continue;
            };
            if let Some(slot) = sight.find(column.tasks.iter().map(|id| id.0)) {
                column.scroll_into(slot, px(sight.past.max(0.)));
            }
        }
        let wide = sights.iter().find(|sight| sight.part == SIDEWAYS);
        // With other columns the distance would lead somewhere else.
        if let Some(wide) = wide.filter(|it| it.id == self.columns.len() as u64) {
            self.board_scroll.set_offset(point(px(-wide.past), px(0.)));
        }
    }

    fn column_sights(&self) -> Vec<Sight> {
        let columns = (1..=COLUMNS).zip(&self.columns);
        let mut sights: Vec<_> = columns
            .filter_map(|(part, column)| {
                let (slot, past): (usize, Pixels) = column.scrolled_to()?;
                let sight = Sight::new(column.tasks.get(slot)?.0, slot, past);
                Some(Sight { part, ..sight })
            })
            .collect();
        let aside = -self.board_scroll.offset().x;
        if aside > px(0.) {
            sights.push(Sight {
                part: SIDEWAYS,
                ..Sight::new(self.columns.len() as u64, 0, aside)
            });
        }
        sights
    }
}

impl Returns for TasksView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let scroll = match self.setup.layout {
            Layout::List => &self.list_scroll,
            Layout::Timeline => &self.timeline.scroll,
            Layout::Board => return self.column_sights(),
            Layout::Calendar => return self.month.sights(),
            Layout::Overview => {
                let (scroll, marks) = &self.overview_scroll;
                return marks.sight(scroll, self.sections());
            }
        };
        let sight = list_sight(scroll, self.rows.len(), |ix| number(&self.rows, ix));
        sight.into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        let ids = (0..self.rows.len()).map(|ix| number(&self.rows, ix).unwrap_or(u64::MAX));
        match self.setup.layout {
            Layout::List => return_list(&self.list_scroll, sights, ids),
            Layout::Timeline => return_list(&self.timeline.scroll, sights, ids),
            Layout::Board => self.return_columns(sights),
            Layout::Calendar => self.month.return_to(sights),
            Layout::Overview => self.overview_scroll.1.return_to(sights, self.sections()),
        }
        cx.notify();
    }

    fn chosen(&self, cx: &App) -> Chosen {
        self.tell(cx)
    }

    fn choose_again(&mut self, chosen: &Chosen, _: &mut Window, cx: &mut Context<Self>) {
        self.follow(chosen, cx);
    }
}
