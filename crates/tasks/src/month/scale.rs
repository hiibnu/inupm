//! How large the days of the calendar are, and how much fits in them.

use gpui_kit::Pixels;

use super::MonthState;

/// All in rem, so that larger text gets larger days.
pub const GAP: f32 = 0.375;
/// The line with the number of the day.
pub const DAY_LINE: f32 = 2.125;
pub const CHIP: f32 = 1.75;
/// A task with room for two lines.
const TALL_CHIP: f32 = 2.875;
/// And for three, where a day is narrow.
const LONG_CHIP: f32 = 4.;
pub const CHIP_GAP: f32 = 0.25;
/// Below the last task of a day, with its outline.
pub const FOOT: f32 = 0.5;
/// Room for one task and the note about the rest.
pub const LOWEST_WEEK: f32 = 6.5;
/// A narrower day shows keys instead of titles.
pub const TITLED: f32 = 8.;
/// And a day narrower than this only their numbers.
pub const KEYED: f32 = 6.25;
/// Here even three digits are too long, and the status stands alone.
pub const NUMBERED: f32 = 4.1;
/// The width of a task without a date.
pub const LOOSE: f32 = 13.;
/// How many more tasks one click on the note shows.
pub const MORE: usize = 50;

/// How much of a task its chip says.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// The title in three lines, where a narrow day has the page to itself.
    Long,
    /// The title in two lines.
    Tall,
    Title,
    Key,
    Number,
    Status,
}

impl Detail {
    /// For a day of some width in rem.
    fn for_width(width: f32) -> Self {
        match width {
            _ if width >= TITLED => Self::Title,
            _ if width >= KEYED => Self::Key,
            _ if width >= NUMBERED => Self::Number,
            _ => Self::Status,
        }
    }

    pub fn has_title(self) -> bool {
        matches!(self, Self::Long | Self::Tall | Self::Title)
    }

    /// Whether anything fits beside an icon.
    pub fn has_words(self) -> bool {
        self.has_title() || self == Self::Key
    }

    /// How many lines the words can take.
    pub fn lines(self) -> usize {
        match self {
            Self::Long => 3,
            Self::Tall => 2,
            _ => 1,
        }
    }

    /// The height of a chip, in rem.
    pub fn height(self) -> f32 {
        match self {
            Self::Long => LONG_CHIP,
            Self::Tall => TALL_CHIP,
            _ => CHIP,
        }
    }
}

/// How large the days are.
#[derive(Clone, Copy)]
pub struct Scale {
    pub week: Pixels,
    /// How many tasks fit on a day.
    pub room: usize,
    /// The height that the tasks of a day share, in rem.
    free: f32,
    pub detail: Detail,
    /// The width of a day, in rem.
    day: f32,
    /// Whether one week has the whole page.
    is_week: bool,
    /// How many tasks without a date fit side by side.
    pub loose: usize,
}

impl Scale {
    pub fn new(state: &MonthState, rem: Pixels) -> Self {
        let count = f32::from(u8::try_from(state.weeks.count()).unwrap_or(1));
        let size = state.area.get().unwrap_or_default().size;
        let (width, height) = (size.width / rem, size.height / rem);
        let week = LOWEST_WEEK.max((height - GAP * (count - 1.)) / count);
        let free = week - DAY_LINE - FOOT + CHIP_GAP;
        let day = (width - GAP * 6.) / 7.;
        Self {
            week: rem * week,
            room: whole(free / (CHIP + CHIP_GAP)),
            free,
            detail: Detail::for_width(day),
            day,
            is_week: !state.weeks.is_month(),
            loose: loose(width),
        }
    }

    /// For the row of tasks without a date alone, with a page of some width in
    /// rem.
    pub fn of_row(state: &MonthState, rem: Pixels, width: f32) -> Self {
        Self {
            loose: loose(width),
            ..Self::new(state, rem)
        }
    }
}

impl Scale {
    /// A day with rows for something else in it. It gets taller where they do
    /// not fit.
    pub fn beside(self, rows: usize) -> Self {
        let taken = f32::from(u8::try_from(rows).unwrap_or(u8::MAX)) * (CHIP + CHIP_GAP);
        Self {
            free: self.free - taken,
            ..self
        }
    }

    /// How much a bar over some days says.
    pub fn detail_across(&self, days: usize) -> Detail {
        let days = f32::from(u8::try_from(days).unwrap_or(1));
        Detail::for_width(self.day * days)
    }

    /// What tasks say below the bars of a day: more than usual if all of them
    /// have room for it.
    pub fn detail_below(&self, under_bars: usize, tasks: usize) -> Detail {
        let height = |lanes: usize, chip: f32| {
            f32::from(u8::try_from(lanes).unwrap_or(u8::MAX)) * (chip + CHIP_GAP)
        };
        let more: &[Detail] = match self.detail {
            Detail::Title => &[Detail::Tall],
            Detail::Key if self.is_week => &[Detail::Long, Detail::Tall],
            _ => &[],
        };
        let fits = |detail: &Detail| {
            height(under_bars, CHIP) + height(tasks, detail.height()) <= self.free
        };
        more.iter().copied().find(fits).unwrap_or(self.detail)
    }
}

/// How many tasks without a date fit side by side. The name of the row and the
/// note about the rest stand beside them.
fn loose(width: f32) -> usize {
    whole((width - 14.) / (LOOSE + GAP)).max(1)
}

/// How often something fits. No screen has room for more than a few dozen.
fn whole(times: f32) -> usize {
    (1..=64_u8)
        .take_while(|count| f32::from(*count) <= times)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_day_says_as_much_as_fits() {
        let scale = Scale {
            week: gpui_kit::px(280.),
            room: 7,
            free: 15.,
            detail: Detail::Key,
            day: 7.,
            is_week: true,
            loose: 1,
        };
        let lines = |under_bars, tasks| scale.detail_below(under_bars, tasks).lines();
        assert_eq!(lines(2, 2), 3);
        assert_eq!(lines(2, 3), 2);
        assert!(scale.detail_below(2, 5) == Detail::Key);
        let month = Scale {
            is_week: false,
            ..scale
        };
        assert!(month.detail_below(0, 1) == Detail::Key);
    }
}
