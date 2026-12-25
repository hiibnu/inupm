//! Chooses the days of the week on which a task comes back.

use std::rc::Rc;

use gpui_kit::{
    App, AppContext, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::FocusTrapElement,
    component::{ActiveTheme, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::Weekdays;
use inupm_ui::{Elevation, TypeScale, text};

use crate::{
    ChooseDay, CloseCalendar, NextDay, PreviousDay,
    calendar::{CALENDAR_CONTEXT, DAYS_CONTEXT},
    menus::Floating,
};

type Pick = Rc<dyn Fn(Weekdays, &mut Window, &mut App)>;

/// Seven days that can each be on or off. It stays open until someone leaves
/// it, and every change counts at once.
pub struct WeekdayPicker {
    chosen: Weekdays,
    /// The day that the keyboard is on.
    cursor: u32,
    pick: Pick,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<DismissEvent> for WeekdayPicker {}

impl Focusable for WeekdayPicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WeekdayPicker {
    pub fn open<V: 'static>(
        at: Point<Pixels>,
        chosen: Weekdays,
        home: FocusHandle,
        window: &mut Window,
        cx: &mut Context<V>,
        clear: fn(&mut V),
        pick: impl Fn(Weekdays, &mut Window, &mut App) + 'static,
    ) -> Floating {
        let picker = cx.new(|cx| {
            let focus = cx.focus_handle();
            let subscription = cx.on_focus_out(&focus, window, |_, _, window, cx| {
                if window.is_window_active() {
                    cx.emit(DismissEvent);
                }
            });
            Self {
                chosen,
                cursor: chosen.iter().next().unwrap_or(0),
                pick: Rc::new(pick),
                focus,
                _subscription: subscription,
            }
        });
        Floating::open(at, picker, window, cx, home, clear)
    }

    /// A task that comes back on no day at all would not come back.
    fn toggle(&mut self, day: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = day;
        let is_on = self.chosen.contains(day);
        let others = self.chosen.iter().filter(|other| *other != day);
        if let Some(chosen) = Weekdays::new(others.chain((!is_on).then_some(day))) {
            self.chosen = chosen;
            let pick = self.pick.clone();
            pick(chosen, window, cx);
        }
        cx.notify();
    }

    fn render_day(
        &self,
        day: u32,
        has_keyboard: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let is_on = self.chosen.contains(day);
        let hover = theme.list_hover;
        div()
            .id(("weekday", u64::from(day)))
            .test_support()
            .role(Role::CheckBox)
            .aria_label(text(&format!("date.weekday_name_{day}")))
            .aria_selected(is_on)
            .flex()
            .items_center()
            .justify_center()
            .size(rems(2.5))
            .rounded_full()
            .border_1()
            .border_color(if has_keyboard && self.cursor == day {
                theme.ring
            } else {
                theme.transparent
            })
            .cursor_pointer()
            .type_meta()
            .map(|cell| {
                if is_on {
                    cell.bg(theme.primary)
                        .text_color(theme.primary_foreground)
                        .font_weight(FontWeight::SEMIBOLD)
                } else {
                    cell.bg(theme.muted).hover(move |cell| cell.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| this.toggle(day, window, cx)))
            .child(text(&format!("date.weekday_{day}")))
    }

    fn spoken(&self) -> SharedString {
        let day = text(&format!("date.weekday_name_{}", self.cursor));
        if self.chosen.contains(self.cursor) {
            format!("{day}, {}", text("repeat.day_on")).into()
        } else {
            day
        }
    }
}

impl Render for WeekdayPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let has_keyboard = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let days: Vec<_> = (0..7)
            .map(|day| self.render_day(day, has_keyboard, cx))
            .collect();
        v_flex()
            .focus_trap("weekday-picker", &self.focus)
            .test_support()
            .key_context(format!("{CALENDAR_CONTEXT} {DAYS_CONTEXT}").as_str())
            .role(Role::Dialog)
            .aria_label(format!("{}: {}", text("repeat.on_days"), self.spoken()))
            .occlude()
            .on_action(cx.listener(|_, _: &CloseCalendar, _, cx| cx.emit(DismissEvent)))
            .on_action(cx.listener(|this, _: &NextDay, _, cx| {
                this.cursor = (this.cursor + 1).min(6);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PreviousDay, _, cx| {
                this.cursor = this.cursor.saturating_sub(1);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ChooseDay, window, cx| {
                this.toggle(this.cursor, window, cx);
            }))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
            .p_4()
            .gap_3()
            .rounded(rems(1.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .floating(cx)
            .child(
                div()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text("repeat.on_days")),
            )
            .child(h_flex().gap_1p5().children(days))
    }
}
