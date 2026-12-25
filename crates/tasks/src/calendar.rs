//! The small calendar that sets one date of a task, or of one of its steps, and
//! when a message goes out.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render,
    Role, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::{FocusTrapElement, input::InputEvent},
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Dates, Due, Moment, Month};
use inupm_ui::{
    Elevation, TypeScale, date_label, full_date_label, moment_label, month_label, soft_input, text,
    text_with,
};

use crate::{
    ChooseDay, CloseCalendar, NextDay, NextMonth, NextWeek, PreviousDay, PreviousMonth,
    PreviousWeek,
    menus::{Floating, midday},
};

pub(crate) const CALENDAR_CONTEXT: &str = "DueCalendar";
/// Around the days only, so the buttons above them keep Enter.
pub(crate) const DAYS_CONTEXT: &str = "DueDays";

type Pick = Rc<dyn Fn(Dates, &mut Window, &mut App)>;

/// Which date a calendar sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateField {
    Start,
    Due,
    /// Any other day, which has no time and can be taken away.
    Day,
    /// The same where there has to be one.
    Needed,
    /// A day and a time that are still to come.
    Later,
    /// The same for anything else that ends or returns at a time.
    Until,
}

impl DateField {
    /// Whether it needs a time that is still to come.
    fn is_ahead(self) -> bool {
        matches!(self, Self::Later | Self::Until)
    }
}

/// One month at a time, to choose any day. It closes once a day is chosen. A
/// due date also takes a time of day.
pub struct Calendar {
    now: Moment,
    field: DateField,
    dates: Dates,
    time: Entity<InputState>,
    is_time_wrong: bool,
    /// The day that the keyboard is on. Its month is the one shown.
    cursor: u32,
    pick: Pick,
    focus: FocusHandle,
    /// The days are one stop for Tab, next to the buttons above them.
    days: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for Calendar {}

impl Focusable for Calendar {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Calendar {
    /// Opens a calendar below a point. It closes when the keyboard leaves it,
    /// and returns the keyboard to `home` unless something else took it.
    pub fn open<V: 'static>(
        at: Point<Pixels>,
        (now, dates, field): (Moment, Dates, DateField),
        home: FocusHandle,
        window: &mut Window,
        cx: &mut Context<V>,
        clear: fn(&mut V),
        pick: impl Fn(Dates, &mut Window, &mut App) + 'static,
    ) -> Floating {
        let calendar = cx.new(|cx| {
            let time = cx.new(|cx| {
                let time = dates.due.and_then(time_text).unwrap_or_default();
                InputState::new(window, cx)
                    .placeholder(text("date.no_time"))
                    .default_value(time)
            });
            let focus = cx.focus_handle();
            let subscriptions =
                [
                    cx.on_focus_out(&focus, window, |_, _, window, cx| {
                        // Another application may have the date that someone looks for.
                        if window.is_window_active() {
                            cx.emit(DismissEvent);
                        }
                    }),
                    cx.subscribe_in(&time, window, |this: &mut Self, _, event, window, cx| {
                        match event {
                            InputEvent::PressEnter { .. } => this.choose(this.cursor, window, cx),
                            InputEvent::Change => {
                                this.is_time_wrong = false;
                                cx.notify();
                            }
                            _ => {}
                        }
                    }),
                ];
            let mut this = Self {
                now,
                field,
                dates,
                time,
                is_time_wrong: false,
                cursor: 0,
                pick: Rc::new(pick),
                focus,
                days: cx.focus_handle().tab_stop(true),
                _subscriptions: subscriptions,
            };
            this.cursor = this
                .chosen()
                .or_else(|| dates.due.map(Due::day))
                .unwrap_or(now.day());
            this
        });
        let days = calendar.read(cx).days.clone();
        let floating = Floating::open(at, calendar, window, cx, home, clear);
        days.focus(window, cx);
        floating
    }

    fn chosen(&self) -> Option<u32> {
        match self.field {
            DateField::Start => self.dates.start.map(Moment::day),
            DateField::Due
            | DateField::Day
            | DateField::Needed
            | DateField::Later
            | DateField::Until => self.dates.due.map(Due::day),
        }
    }

    /// Work never starts after its due date, and nothing waits for the past.
    fn can_choose(&self, day: u32) -> bool {
        match self.field {
            DateField::Start => self.dates.due.is_none_or(|due| day <= due.day()),
            DateField::Later | DateField::Until => day >= self.now.day(),
            _ => true,
        }
    }

    fn month(&self) -> Month {
        midday(self.cursor).date().0
    }

    fn go(&mut self, day: Option<u32>, cx: &mut Context<Self>) {
        // There is nothing before the first day.
        if let Some(day) = day {
            self.cursor = day;
            cx.notify();
        }
    }

    /// Keeps the day of the month where the other month has it.
    fn go_to_month(&mut self, month: Option<Month>, cx: &mut Context<Self>) {
        let (_, day) = midday(self.cursor).date();
        self.go(
            month.map(|month| month.first_day() + day.min(month.days()) - 1),
            cx,
        );
    }

    /// Sets the date and closes, unless the time makes no sense.
    fn choose(&mut self, day: u32, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_choose(day) {
            return;
        }
        let dates = match self.field {
            DateField::Start => Dates {
                start: Some(Moment::new(day, 0, 0)),
                ..self.dates
            },
            DateField::Due | DateField::Later | DateField::Until => {
                let typed = self.time.read(cx).value();
                let time = time_from(&typed);
                let due = Due::on(day).with_time(time);
                let is_wrong = if self.field.is_ahead() {
                    time.is_none() || due.moment() <= self.now
                } else {
                    time.is_none() && !typed.trim().is_empty()
                };
                if is_wrong {
                    self.cursor = day;
                    self.is_time_wrong = true;
                    self.time.update(cx, |time, cx| time.focus(window, cx));
                    cx.notify();
                    return;
                }
                self.dates.due_on(Some(due))
            }
            DateField::Day | DateField::Needed => Dates {
                start: None,
                due: Some(Due::on(day)),
            },
        };
        self.finish(dates, window, cx);
    }

    fn finish(&self, dates: Dates, window: &mut Window, cx: &mut Context<Self>) {
        let pick = self.pick.clone();
        pick(dates, window, cx);
        cx.emit(DismissEvent);
    }

    /// Whether the time that was typed still has to be saved.
    fn has_new_time(&self, cx: &App) -> bool {
        let typed = self.time.read(cx).value();
        let time = time_from(&typed);
        time != self.dates.due.and_then(Due::time) && (time.is_some() || typed.trim().is_empty())
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let month = self.month();
        let step = |id: &'static str, icon, name: &str| {
            Button::new(id)
                .ghost()
                .size(rems(2.))
                .icon(icon)
                .accessibility_label(text(name))
                .tooltip(text(name))
        };
        h_flex()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .pl_2()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(month_label(month)),
            )
            .child(
                step(
                    "previous-month",
                    AppIcon::ChevronLeft,
                    "date.previous_month",
                )
                .disabled(month.previous().is_none())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.go_to_month(this.month().previous(), cx);
                })),
            )
            .child(
                step("next-month", AppIcon::ChevronRight, "date.next_month").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.go_to_month(Some(this.month().next()), cx);
                    },
                )),
            )
    }

    fn render_day(&self, day: u32, has_keyboard: bool, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let is_chosen = self.chosen() == Some(day);
        let is_today = self.now.day() == day;
        let can_choose = self.can_choose(day);
        // The days from the start to the due date.
        let is_between = self
            .dates
            .start
            .zip(self.dates.due)
            .is_some_and(|(start, due)| (start.day()..=due.day()).contains(&day));
        let (_, number) = midday(day).date();
        div()
            .id(("day", day))
            .test_support()
            .role(Role::GridCell)
            .aria_label(full_date_label(midday(day)))
            .aria_selected(is_chosen)
            .flex()
            .items_center()
            .justify_center()
            .size(rems(2.25))
            .rounded_full()
            .border_1()
            .border_color(if has_keyboard && self.cursor == day {
                theme.ring
            } else {
                theme.transparent
            })
            .map(|cell| match (is_chosen, is_between, is_today) {
                (true, ..) => cell.bg(theme.primary).text_color(theme.primary_foreground),
                (false, true, _) => cell.bg(theme.list_active),
                (false, false, true) => cell.bg(theme.list_hover),
                (false, false, false) => cell,
            })
            .when(is_today, |cell| cell.font_weight(FontWeight::SEMIBOLD))
            .when(!is_chosen && can_choose, |cell| {
                cell.hover(|cell| cell.bg(theme.list_hover))
            })
            .when(!can_choose, |cell| {
                cell.text_color(theme.muted_foreground.opacity(0.5))
            })
            .child(number.to_string())
            .when(can_choose, |cell| {
                cell.on_click(cx.listener(move |this, _, window, cx| this.choose(day, window, cx)))
            })
            .into_any_element()
    }

    fn render_days(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let month = self.month();
        let first = month.first_day();
        let lead = midday(first).weekday();
        let has_keyboard = self.days.is_focused(window);
        // Always six weeks, so the buttons above never move.
        let weeks = (0..6_u32).map(|week| {
            h_flex().children((0..7).map(|weekday| {
                let place = week * 7 + weekday;
                let day = place
                    .checked_sub(lead)
                    .filter(|day| *day < month.days())
                    .map(|day| self.render_day(first + day, has_keyboard, cx));
                day.unwrap_or_else(|| div().size(rems(2.25)).into_any_element())
            }))
        });
        v_flex()
            .id("days")
            .test_support()
            .key_context(DAYS_CONTEXT)
            .track_focus(&self.days)
            .role(Role::Grid)
            // The keyboard stays on the grid, so it names the day.
            .aria_label(full_date_label(midday(self.cursor)))
            .on_action(cx.listener(|this, _: &NextDay, _, cx| {
                this.go(this.cursor.checked_add(1), cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousDay, _, cx| {
                this.go(this.cursor.checked_sub(1), cx);
            }))
            .on_action(cx.listener(|this, _: &NextWeek, _, cx| {
                this.go(this.cursor.checked_add(7), cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousWeek, _, cx| {
                this.go(this.cursor.checked_sub(7), cx);
            }))
            .on_action(cx.listener(|this, _: &ChooseDay, window, cx| {
                this.choose(this.cursor, window, cx);
            }))
            .type_row()
            .tabular()
            .children(weeks)
    }
}

impl Calendar {
    /// The time of day under the days of a due date. Without one, the task is
    /// due some time that day.
    fn render_time(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let is_later = self.field.is_ahead();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .pl_2()
                    .type_row()
                    .child(
                        Icon::new(AppIcon::Clock)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(theme.muted_foreground)
                            .child(text("date.time")),
                    )
                    .when(!is_later && self.has_new_time(cx), |row| {
                        row.child(
                            Button::new("save-time")
                                .primary()
                                .small()
                                .label(text("helper.save"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose(this.cursor, window, cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .id("due-time")
                            .test_support()
                            .w(rems(6.5))
                            .child(soft_input(&self.time, cx).aria_label(text("date.time"))),
                    ),
            )
            .when(self.is_time_wrong, |time| {
                let typed = time_from(&self.time.read(cx).value());
                let problem = if typed.is_some() {
                    "later.has_passed"
                } else {
                    "date.time_wrong"
                };
                time.child(
                    div()
                        .px_2()
                        .type_meta()
                        .text_color(theme.danger)
                        .child(text_with(
                            problem,
                            "time",
                            &moment_label(Moment::new(0, 14, 30)),
                        )),
                )
            })
            .when(is_later, |time| {
                time.child(
                    Button::new("schedule")
                        .primary()
                        .mt_2()
                        .w_full()
                        .label(text(if self.field == DateField::Later {
                            "later.set"
                        } else {
                            "later.until_set"
                        }))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.choose(this.cursor, window, cx);
                        })),
                )
            })
    }

    /// Says how late work may start, and takes the start away again.
    fn render_start(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let latest = self.dates.due.map(|due| {
            let day = date_label(due.moment(), self.now);
            text_with("date.start_latest", "day", &day)
        });
        h_flex()
            .min_h(rems(2.))
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl_2()
                    .type_meta()
                    .text_color(cx.theme().muted_foreground)
                    .children(latest),
            )
            .children(self.dates.start.map(|_| {
                Button::new("clear-start")
                    .ghost()
                    .small()
                    .label(text("date.no_start"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let dates = Dates {
                            start: None,
                            ..this.dates
                        };
                        this.finish(dates, window, cx);
                    }))
            }))
    }
}

impl Calendar {
    /// Takes a day away again.
    fn render_clear(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        self.dates.due.map(|_| {
            h_flex().justify_end().child(
                Button::new("clear-day")
                    .ghost()
                    .small()
                    .label(text("field.clear"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.finish(Dates::default(), window, cx);
                    })),
            )
        })
    }
}

/// The time of a due date as someone would type it.
fn time_text(due: Due) -> Option<gpui_kit::SharedString> {
    due.time().map(|_| moment_label(due.moment()))
}

/// Reads a time of day: 9, 9.30, 09:30, 0930, or 2.30 pm.
pub fn time_from(typed: &str) -> Option<(u32, u32)> {
    let typed = typed.trim().to_lowercase();
    let half = |mark| typed.strip_suffix(mark).map(str::trim_end);
    let (digits, noon) = match (half("am"), half("pm")) {
        (Some(digits), _) => (digits, Some(0)),
        (_, Some(digits)) => (digits, Some(12)),
        _ => (typed.as_str(), None),
    };
    let (hour, minute) = match digits.split_once(['.', ':']) {
        Some((_, minute)) if minute.len() != 2 => return None,
        Some(parts) => parts,
        None if matches!(digits.len(), 3 | 4) => digits.split_at_checked(digits.len() - 2)?,
        None => (digits, "0"),
    };
    let number = |part: &str| {
        let is_number = part.len() <= 2 && part.bytes().all(|it| it.is_ascii_digit());
        is_number.then(|| part.parse::<u32>().ok()).flatten()
    };
    let (hour, minute) = (number(hour)?, number(minute)?);
    let hour = match noon {
        Some(noon) if (1..=12).contains(&hour) => hour % 12 + noon,
        Some(_) => return None,
        None => hour,
    };
    (hour < 24 && minute < 60).then_some((hour, minute))
}

impl Render for Calendar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.render_header(cx);
        let theme = cx.theme();
        let weekdays = h_flex()
            .type_meta()
            .text_color(theme.muted_foreground)
            .children((0..7).map(|weekday| {
                h_flex()
                    .justify_center()
                    .w(rems(2.25))
                    .child(text(&format!("date.weekday_{weekday}")))
            }));
        v_flex()
            .focus_trap("calendar", &self.focus)
            .test_support()
            .key_context(CALENDAR_CONTEXT)
            .role(Role::Dialog)
            .aria_label(text(match self.field {
                DateField::Start => "date.pick_start",
                DateField::Due => "task.pick_date_title",
                DateField::Day | DateField::Needed => "field.pick_date",
                DateField::Later => "later.pick_title",
                DateField::Until => "later.until_title",
            }))
            .occlude()
            .on_action(cx.listener(|_, _: &CloseCalendar, _, cx| cx.emit(DismissEvent)))
            .on_action(cx.listener(|this, _: &NextMonth, _, cx| {
                this.go_to_month(Some(this.month().next()), cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousMonth, _, cx| {
                this.go_to_month(this.month().previous(), cx);
            }))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
            .p_3()
            .gap_2()
            .rounded(rems(1.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .floating(cx)
            .child(header)
            .child(weekdays)
            .child(self.render_days(window, cx))
            .map(|calendar| match self.field {
                DateField::Start => calendar.child(self.render_start(cx)),
                DateField::Due | DateField::Later | DateField::Until => {
                    calendar.child(self.render_time(cx))
                }
                DateField::Day => calendar.children(self.render_clear(cx)),
                DateField::Needed => calendar,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::time_from;

    #[test]
    fn a_time_is_read_the_way_people_write_it() {
        for typed in ["14.30", "14:30", "1430", " 2.30 pm ", "2:30PM"] {
            assert_eq!(time_from(typed), Some((14, 30)), "{typed}");
        }
        assert_eq!(time_from("9"), Some((9, 0)));
        assert_eq!(time_from("930"), Some((9, 30)));
        assert_eq!(time_from("12 am"), Some((0, 0)));
        assert_eq!(time_from("12 pm"), Some((12, 0)));
        for typed in [
            "", "siang", "25", "9.5", "14.60", "13 pm", "0 am", "é30", "+9",
        ] {
            assert_eq!(time_from(typed), None, "{typed}");
        }
    }
}
