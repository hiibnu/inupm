//! The month or week that was on screen, to open it again.

use inupm_ui::{Chosen, Marks, Sight};

use super::MonthState;
use crate::{
    agenda::Weeks,
    menus::{midday, read_day},
};

impl MonthState {
    /// Says nothing about the current month at its top, where every calendar
    /// opens.
    pub fn tell(&self, today: u32, chosen: &mut Chosen) {
        let weeks = self.weeks;
        if weeks == Weeks::of(midday(today).date().0) && self.sights().is_empty() {
            return;
        }
        let name = if weeks.is_month() { "month" } else { "week" };
        let days = weeks.own_days();
        chosen.add(name, days.start.to_string());
        if days.contains(&today) {
            chosen.add("calendar-today", today.to_string());
        }
    }

    /// Turns to the page that was open. On a later day, a page that had today
    /// on it moves on to the new one.
    pub fn choose_again(&mut self, chosen: &Chosen, today: u32) {
        let day = |name| chosen.get(name).and_then(read_day);
        let month = day("month").map(|day| Weeks::of(midday(day).date().0));
        let Some(weeks) = month.or_else(|| day("week").map(Weeks::around)) else {
            return;
        };
        self.show(weeks);
        if day("calendar-today").is_some_and(|before| before < today) {
            self.show(self.page_of(today));
            self.waits_for = Some(today);
        }
    }

    pub fn sights(&self) -> Vec<Sight> {
        self.marks.sight(&self.scroll, self.weeks.rows())
    }

    pub fn return_to(&self, sights: &[Sight]) {
        if self.waits_for.is_none() {
            self.marks.return_to(sights, self.weeks.rows());
        }
    }

    /// The weeks have their height from now on, so a day can be found.
    pub(super) fn finish_turn(&mut self) {
        if let Some(day) = self.waits_for.take() {
            self.show_day(day);
        }
    }

    pub(super) fn marks(&self) -> &Marks {
        &self.marks
    }
}
