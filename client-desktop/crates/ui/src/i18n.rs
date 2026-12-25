use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{App, SharedString};
use inupm_domain::{Due, Moment, Month, Presence, Priority, Task, TaskStatus};
use rust_i18n::t;

use crate::preferences::{Clock, Setting};

/// Belongs to the process, like the locale.
static HAS_TWELVE_HOURS: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locale {
    Indonesian,
    English,
}

impl Setting for Locale {
    const NAME: &'static str = "locale";
    const ALL: &'static [Self] = &[Self::Indonesian, Self::English];

    fn code(self) -> &'static str {
        match self {
            Self::Indonesian => "id",
            Self::English => "en",
        }
    }

    /// The language's own name, which is never translated.
    fn label(self) -> SharedString {
        match self {
            Self::Indonesian => "Bahasa Indonesia",
            Self::English => "English",
        }
        .into()
    }
}

impl Locale {
    pub fn current() -> Self {
        if rust_i18n::locale().starts_with("en") {
            Self::English
        } else {
            Self::Indonesian
        }
    }

    pub(crate) fn apply(self, cx: &mut App) {
        rust_i18n::set_locale(self.code());
        cx.refresh_windows();
    }
}

pub fn text(key: &str) -> SharedString {
    t!(key).into()
}

/// Looks up `key` and fills one `%{name}` placeholder.
pub fn text_with(key: &str, name: &str, value: &str) -> SharedString {
    t!(key).replace(&format!("%{{{name}}}"), value).into()
}

/// The same for more than one value.
pub fn text_with_all(key: &str, values: &[(&str, &str)]) -> SharedString {
    let mut words = t!(key).into_owned();
    for (name, value) in values {
        words = words.replace(&format!("%{{{name}}}"), value);
    }
    words.into()
}

pub fn presence_label(presence: Presence) -> SharedString {
    text(match presence {
        Presence::Open => "presence.open",
        Presence::Focusing => "presence.focusing",
        Presence::InConversation => "presence.in_conversation",
        Presence::Away => "presence.away",
        Presence::Offline => "presence.offline",
    })
}

/// `one` for a count of one, otherwise `many` with its count.
pub fn text_count(one: &str, many: &str, count: u64) -> SharedString {
    if count == 1 {
        text(one)
    } else {
        text_with(many, "count", &count.to_string())
    }
}

pub fn status_label(status: TaskStatus) -> SharedString {
    text(match status {
        TaskStatus::NotStarted => "status.not_started",
        TaskStatus::InProgress => "status.in_progress",
        TaskStatus::InReview => "status.in_review",
        TaskStatus::Blocked => "status.blocked",
        TaskStatus::Done => "status.done",
    })
}

pub fn priority_label(priority: Priority) -> SharedString {
    text(match priority {
        Priority::Normal => "priority.normal",
        Priority::High => "priority.high",
        Priority::Urgent => "priority.urgent",
    })
}

/// How late a task is, or the day it is due.
pub fn due_label(task: &Task, now: Moment) -> Option<SharedString> {
    match task.days_late(now) {
        0 => task.due.map(|due| due_date_label(due, now)),
        days => Some(text_count("task.one_day_late", "task.late", days.into())),
    }
}

/// The day something is due, with the time if someone chose one: "Besok 14.30".
pub fn due_date_label(due: Due, now: Moment) -> SharedString {
    let day = date_label(due.moment(), now);
    match due.time() {
        Some(_) => format!("{day} {}", moment_label(due.moment())).into(),
        None => day,
    }
}

pub(crate) fn set_clock(clock: Clock) {
    HAS_TWELVE_HOURS.store(clock == Clock::Hours12, Ordering::Relaxed);
}

/// Time of day: 09.41 in Indonesian, 09:41 in English, and 9:41 PM for people
/// who prefer twelve hours.
pub fn moment_label(moment: Moment) -> SharedString {
    let separator = match Locale::current() {
        Locale::Indonesian => '.',
        Locale::English => ':',
    };
    let (hour, minute) = (moment.hour(), moment.minute());
    if HAS_TWELVE_HOURS.load(Ordering::Relaxed) {
        let half = if hour < 12 { "AM" } else { "PM" };
        let hour = (hour + 11) % 12 + 1;
        return format!("{hour}{separator}{minute:02} {half}").into();
    }
    format!("{hour:02}{separator}{minute:02}").into()
}

/// How long people talked: "45 menit" or "1 jam 30 menit".
pub fn length_label(minutes: u32) -> SharedString {
    let (hours, rest) = (u64::from(minutes / 60), u64::from(minutes % 60));
    let hours_label = || text_count("date.one_hour", "date.hours", hours);
    let rest_label = || text_count("date.one_minute", "date.minutes", rest);
    match (hours, rest) {
        (0, 0) => text("date.under_a_minute"),
        (0, _) => rest_label(),
        (_, 0) => hours_label(),
        _ => format!("{} {}", hours_label(), rest_label()).into(),
    }
}

/// How long something lasts: "sampai 14.00" or "sampai akhir hari".
pub fn until_label(until: Moment, now: Moment) -> SharedString {
    let is_midnight = until.hour() == 0 && until.minute() == 0;
    if is_midnight && until.day() == now.day() + 1 {
        return text("date.until_day_ends");
    }
    let time = moment_label(until);
    if until.day() == now.day() {
        return text_with("date.until", "time", &time);
    }
    let day = date_label(until, now);
    text_with("date.until", "time", &format!("{day} {time}"))
}

/// Such as "Januari 2027".
pub fn month_label(month: Month) -> SharedString {
    let name = t!(format!("date.month_name_{}", month.number));
    format!("{name} {}", month.year).into()
}

/// Such as "Jan".
pub fn short_month(month: Month) -> SharedString {
    text(&format!("date.month_{}", month.number))
}

/// Some days in a row, such as "4–10 Januari 2027" or "1 Feb – 3 Mar 2027",
/// with both years where they differ. Where there is little room, the name of the month is always short.
pub fn days_label(first: Moment, last: Moment, is_short: bool) -> SharedString {
    let ((from, start), (to, end)) = (first.date(), last.date());
    let name = |month: Month| t!(format!("date.month_{}", month.number));
    if from == to {
        return if is_short {
            format!("{start}–{end} {} {}", name(to), to.year).into()
        } else {
            format!("{start}–{end} {}", month_label(to)).into()
        };
    }
    let from_year = (from.year != to.year).then(|| format!(" {}", from.year));
    format!(
        "{start} {}{} – {end} {} {}",
        name(from),
        from_year.unwrap_or_default(),
        name(to),
        to.year
    )
    .into()
}

/// Such as "Jum, 8 Januari 2027".
pub fn full_date_label(moment: Moment) -> SharedString {
    let (month, day) = moment.date();
    let weekday = t!(format!("date.weekday_{}", moment.weekday()));
    format!("{weekday}, {day} {}", month_label(month)).into()
}

/// "Hari ini", "Kemarin", "Besok", or a short date such as "Jum, 8 Jan". The
/// year follows when the day is more than half a year away.
pub fn date_label(moment: Moment, now: Moment) -> SharedString {
    if moment.day() == now.day() {
        return text("date.today");
    }
    if moment.day() + 1 == now.day() {
        return text("date.yesterday");
    }
    if moment.day() == now.day() + 1 {
        return text("date.tomorrow");
    }
    let (month, day) = moment.date();
    let weekday = t!(format!("date.weekday_{}", moment.weekday()));
    let name = t!(format!("date.month_{}", month.number));
    let label = format!("{weekday}, {day} {name}");
    if moment.day().abs_diff(now.day()) > 183 {
        return format!("{label} {}", month.year).into();
    }
    label.into()
}

/// When something will happen, such as "besok 09.00".
pub fn plan_label(at: Moment, now: Moment) -> SharedString {
    let time = moment_label(at);
    match at.day().checked_sub(now.day()) {
        Some(0) => text_with("date.today_at", "time", &time),
        Some(1) => text_with("date.tomorrow_at", "time", &time),
        _ => text_with_all(
            "date.day_at",
            &[("day", &date_label(at, now)), ("time", &time)],
        ),
    }
}

/// The same where nothing comes before it: "Besok 09.00".
pub fn plan_title(at: Moment, now: Moment) -> SharedString {
    let label = plan_label(at, now);
    let mut letters = label.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect::<String>().into()
}

/// The mark between whole numbers and decimals.
pub fn decimal_mark() -> char {
    match Locale::current() {
        Locale::Indonesian => ',',
        Locale::English => '.',
    }
}

/// The time for something that happened today, otherwise the day.
pub fn when_label(at: Moment, now: Moment) -> SharedString {
    if at.day() == now.day() {
        moment_label(at)
    } else {
        date_label(at, now)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::Path};

    const INDONESIAN: &str = include_str!("../../../locales/id.yml");
    const ENGLISH: &str = include_str!("../../../locales/en.yml");

    /// Reads `group.key` paths from the two-level locale files.
    fn keys(source: &str) -> BTreeSet<String> {
        let mut group = "";
        let mut keys = BTreeSet::new();
        for line in source.lines().filter(|line| !line.trim().is_empty()) {
            let (name, _) = line.split_once(':').expect("every line is a mapping");
            if line.starts_with(' ') {
                keys.insert(format!("{group}.{}", name.trim()));
            } else {
                group = name;
            }
        }
        keys
    }

    #[test]
    fn days_across_a_year_name_both_years() {
        let (last_year, this_year) = (super::Moment::new(91, 9, 0), super::Moment::new(118, 9, 0));
        let years = |first, last| {
            let label = super::days_label(first, last, true);
            label.matches("202").count()
        };
        let next_month = super::Moment::new(140, 9, 0);
        assert_eq!(last_year.date().0.year + 1, this_year.date().0.year);
        assert_eq!(years(last_year, this_year), 2);
        assert_eq!(years(this_year, next_month), 1);
    }

    /// One word for one thing, as the table in `docs/DESIGN.md` has it.
    #[test]
    fn indonesian_keeps_to_its_terms() {
        for word in [
            "diedit",
            "mengedit",
            "Edit ",
            "\"Edit\"",
            "ercakapan",
            "isenyapkan",
            "daftar senyap",
            "minimap\"",
            "Bunyikan mikrofon",
            "terhambat",
            "Buka pertama kali",
        ] {
            assert!(!INDONESIAN.contains(word), "{word}");
        }
    }

    /// A name without a text would stand on screen as it is in the code.
    #[test]
    fn every_text_in_the_code_exists() {
        let known = keys(INDONESIAN);
        let groups: BTreeSet<_> = known.iter().filter_map(|it| it.split_once('.')).collect();
        let groups: BTreeSet<_> = groups.into_iter().map(|(group, _)| group).collect();
        let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("..")];
        let mut seen = 0;
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).expect("a folder") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.extension().is_none_or(|it| it != "rs") {
                    continue;
                }
                let source = fs::read_to_string(&path).expect("a source file");
                for words in source.split('"') {
                    let Some((group, key)) = words.split_once('.') else {
                        continue;
                    };
                    let is_name = |it: char| it.is_ascii_lowercase() || it == '_';
                    // The file of the workspace is called `workspace.inupm`.
                    if key.is_empty()
                        || key == "inupm"
                        || !key.chars().all(is_name)
                        || !groups.contains(group)
                    {
                        continue;
                    }
                    assert!(known.contains(words), "{words} in {}", path.display());
                    seen += 1;
                }
            }
        }
        assert!(seen > 1_000, "{seen}");
    }

    #[test]
    fn both_languages_define_the_same_keys() {
        assert_eq!(keys(INDONESIAN), keys(ENGLISH));
    }
}
