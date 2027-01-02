//! Checking in and out. Only in a workspace on a server, whose clock counts.
//! Nothing here follows what people do: every mark is a click of their own.

mod report;

use std::time::Duration;

use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Access, Capability, Member, MemberId, Moment, Month, Permission, Workspace};
use inupm_protocol::{
    Attendance, AttendanceToday, Day, Timestamp, WorkDay, WorkMark, WorkState,
    attendance::{minutes, state_after},
    limits,
};
use inupm_ui::{
    IconTile, PersonToken, Returns, Sight, TokenSize, TypeScale, app_tokens, copy_words,
    date_label, length_label, moment_label, month_label, notice, text, text_with, text_with_all,
};

use report::{MonthReport, hours_of, months_to};

use crate::{
    members::request_words,
    pages,
    remote::{Failure, Remote},
};

/// Time goes on, people use several devices, and nothing tells of a change.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// Identifies the notification about it.
struct MonthCopied;

pub struct AttendanceView {
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    /// The earlier month that is shown instead of this one.
    month: Option<Month>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    /// Why what is shown may be old or missing.
    failure: Option<Failure>,
    /// What was asked for last, and why that did not work.
    problem: Option<(WorkState, Failure)>,
    /// What the server is asked to change just now.
    busy: Option<(WorkState, Task<()>)>,
    /// Goes on asking while someone sees the page.
    looking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Focusable for AttendanceView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The rows come from the server each time, so there is nothing to return to.
impl Returns for AttendanceView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        Vec::new()
    }

    fn return_to(&mut self, _: &[Sight], _: &mut Context<Self>) {}
}

fn is_manager(data: &Workspace) -> bool {
    data.may(Permission::ManageMembers)
}

impl AttendanceView {
    pub fn new(
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe(&remote, |_, _, cx| cx.notify()),
            cx.observe(&workspace, |_, _, cx| cx.notify()),
        ];
        Self {
            workspace,
            remote,
            month: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            failure: None,
            problem: None,
            busy: None,
            looking: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_shown(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        match (is_shown, self.looking.is_some()) {
            (true, false) => {
                self.problem = None;
                self.month = None;
                self.look(cx);
            }
            (false, true) => self.looking = None,
            _ => {}
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, cx| {
                    let data = this.workspace.read(cx);
                    let (id, sees_all) = (data.id(), is_manager(data));
                    let month = this.month;
                    this.remote.update(cx, |remote, cx| {
                        // What is over does not change any more.
                        let month = month.filter(|it| remote.attendance_in(id, *it).is_none());
                        let own = remote.ask_attendance(cx);
                        let month = month.map(|it| remote.ask_attendance_in(it, cx));
                        let today = sees_all.then(|| remote.ask_attendance_today(cx));
                        (own, [month, today])
                    })
                });
                // An error means that the page closed.
                let Ok((own, others)) = asked else {
                    return;
                };
                let mut failure = own.await.err();
                let is_known = failure.is_none();
                for other in others.into_iter().flatten() {
                    failure = failure.or(other.await.err());
                }
                let told = this.update(cx, |this, cx| {
                    this.failure = failure;
                    if is_known {
                        this.forget_solved(cx);
                    }
                    // Also without an answer, because the day may be over.
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    fn show_month(&mut self, month: Option<Month>, cx: &mut Context<Self>) {
        self.month = month;
        self.failure = None;
        self.look(cx);
        cx.notify();
    }

    /// Only the answer got lost if the server has what was asked for.
    fn forget_solved(&mut self, cx: &Context<Self>) {
        let id = self.workspace.read(cx).id();
        let own = self.remote.read(cx).attendance(id);
        let state = own.map(|own| state_after(own.marks_today()));
        self.problem = self.problem.filter(|(to, _)| Some(*to) != state);
    }

    /// Asks for one change at a time.
    fn attend(&mut self, to: WorkState, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        // The button that had the keyboard may go.
        self.focus.focus(window, cx);
        self.problem = None;
        let asked = self.remote.update(cx, |remote, cx| remote.attend(to, cx));
        let asking = cx.spawn(async move |this, cx| {
            let failure = asked.await.err();
            // An error means that the page closed.
            _ = this.update(cx, |this, cx| {
                this.busy = None;
                this.problem = failure.map(|failure| (to, failure));
                // Managers see themselves among the others, and after a failure
                // what is shown may be wrong.
                if this.looking.is_some() {
                    this.look(cx);
                }
                cx.notify();
            });
        });
        self.busy = Some((to, asking));
        cx.notify();
    }

    // Drawing

    fn render_own(&self, own: &Attendance, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let marks = own.marks_today();
        let state = state_after(marks);
        let name = state_words(marks);
        let detail = match marks.last() {
            None => text("attendance.not_yet_hint"),
            Some(last) => {
                let (work, rest) = minutes(marks, Some(own.now));
                let since = moment_label(data.moment_of(last.at));
                let since = text_with("attendance.since", "time", &since);
                format!("{since} · {}", lengths(work, rest)).into()
            }
        };
        let day = marks.iter().map(|mark| {
            let time = moment_label(data.moment_of(mark.at));
            format!("{time} {}", mark_words(mark.state))
        });
        let day = day.collect::<Vec<_>>().join("  ·  ");
        let theme = cx.theme();
        let head = h_flex()
            .id("attendance-state")
            .test_support()
            .role(Role::Status)
            .aria_label(format!("{name}, {detail}"))
            .gap_3()
            .child(IconTile::new(
                Icon::new(icon(state)),
                app_tokens(cx).pastel(tint(state)),
                2.75,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().child(name))
                    .child(
                        div()
                            .type_row()
                            .tabular()
                            .text_color(theme.muted_foreground)
                            .child(detail),
                    ),
            );
        v_flex()
            .mx_3()
            .p_4()
            .gap_4()
            .rounded(rems(1.))
            .border_1()
            .border_color(theme.border)
            .child(head)
            .when(marks.len() > 1, |card| {
                let line = div().id("attendance-marks").test_support();
                let line = line.role(Role::Note).aria_label(day.clone());
                let line = line.type_meta().tabular();
                card.child(line.text_color(theme.muted_foreground).child(day))
            })
            .child(self.render_buttons(state, !marks.is_empty(), cx))
            .into_any_element()
    }

    fn render_buttons(
        &self,
        from: WorkState,
        was_here: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let busy = self.busy.as_ref().map(|it| it.0);
        let all = [
            (WorkState::Working, "attend-working"),
            (WorkState::Break, "attend-break"),
            (WorkState::Outside, "attend-outside"),
            (WorkState::Off, "attend-off"),
        ];
        let all = all
            .into_iter()
            .filter(|(to, _)| *to != from && from.allows(*to));
        let buttons = all.map(|(to, id)| {
            let words = match (from, to) {
                (WorkState::Off, _) if was_here => "attendance.in_again",
                (WorkState::Off, _) => "attendance.in",
                (WorkState::Outside, WorkState::Working) => "attendance.to_office",
                (_, WorkState::Working) => "attendance.go_on",
                (_, WorkState::Break) => "attendance.take_break",
                (_, WorkState::Outside) => "attendance.go_outside",
                _ => "attendance.out",
            };
            let button = Button::new(id)
                .large()
                .label(text(words))
                .disabled(busy.is_some())
                .loading(busy == Some(to))
                .on_click(cx.listener(move |this, _, window, cx| this.attend(to, window, cx)));
            if to == WorkState::Working {
                button.primary()
            } else {
                button.outline().border_color(border)
            }
        });
        h_flex()
            .flex_wrap()
            .gap_2()
            .children(buttons.collect::<Vec<_>>())
    }

    /// Everybody who works here, also whoever did not come yet.
    fn render_today(&self, today: &AttendanceToday, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let members = data.members().iter();
        let members = members.filter(|it| data.access_of(it.id) != Access::Guest);
        let day = data.now().day();
        let away = data.away();
        let mut here = 0;
        let rows = members.map(|member| {
            let known = today
                .people
                .iter()
                .find(|it| member.id == MemberId::from(it.member));
            let marks = known.map_or_default(|it| &it.marks[..]);
            here += usize::from(!marks.is_empty());
            let is_away = away
                .iter()
                .any(|it| it.member == member.id && it.from <= day && it.to >= day);
            render_person(member, marks, is_away, today.now, data, cx)
        });
        let rows: Vec<_> = rows.collect();
        let count = text_with_all(
            "attendance.came",
            &[
                ("count", &here.to_string()),
                ("all", &rows.len().to_string()),
            ],
        );
        v_flex()
            .id("attendance-today")
            .test_support()
            .role(Role::List)
            .aria_label(text("attendance.today"))
            .child(heading(text("attendance.today"), Some(count), cx))
            .children(rows)
            .into_any_element()
    }

    fn render_history(&self, own: &Attendance, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let now = data.moment_of(own.now);
        let past = own.days.iter().filter(|it| it.day != own.today);
        let rows: Vec<_> = past
            .map(|day| render_day(day, None, now, data, cx))
            .collect();
        let title = text_with(
            "attendance.history",
            "count",
            &limits::ATTENDANCE_DAYS.to_string(),
        );
        let is_empty = rows.is_empty();
        v_flex()
            .id("attendance-history")
            .test_support()
            .role(Role::List)
            .aria_label(title.clone())
            .child(heading(title, None, cx))
            .children(rows)
            .when(is_empty, |list| {
                let none = div().px_3().type_row();
                let none = none.text_color(cx.theme().muted_foreground);
                list.child(none.child(text("attendance.no_history")))
            })
            .into_any_element()
    }

    /// One month with its sum, where the server keeps more than the last days.
    fn render_month(&self, own: &Attendance, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let muted = cx.theme().muted_foreground;
        let this_month = beginning(own.today).date().0;
        let month = self.month.unwrap_or(this_month);
        let title = month_label(month);
        let known = if month == this_month {
            Some(own)
        } else {
            self.remote.read(cx).attendance_in(data.id(), month)
        };
        let report = known.map(|it| MonthReport::new(month, it));
        let is_empty = report.as_ref().is_some_and(|it| it.days.is_empty());
        let report = report.filter(|it| !it.days.is_empty());
        let step = |id: &'static str, icon, label, to: Option<Month>| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .accessibility_label(text(label))
                .tooltip(text(label))
                .disabled(to.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show_month(to.filter(|it| *it != this_month), cx);
                }))
        };
        let earlier = month.previous();
        let earlier = earlier.filter(|it| months_to(*it, this_month) <= limits::ATTENDANCE_MONTHS);
        let later = (month != this_month).then(|| month.next());
        let copy = report.as_ref().map(|_| {
            Button::new("copy-attendance")
                .outline()
                .small()
                .border_color(cx.theme().border)
                .label(text("attendance.copy"))
                .on_click(cx.listener(move |this, _, window, cx| this.copy(month, window, cx)))
        });
        let head = h_flex()
            .px_3()
            .pb_1()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.clone()),
            )
            .children(copy)
            .child(step(
                "earlier-month",
                AppIcon::ChevronLeft,
                "attendance.earlier",
                earlier,
            ))
            .child(step(
                "later-month",
                AppIcon::ChevronRight,
                "attendance.later",
                later,
            ));
        let now = data.moment_of(own.now);
        let sum = report.as_ref().map(|report| {
            let words = report.sum();
            let line = div().id("attendance-sum").test_support().role(Role::Note);
            let line = line.aria_label(words.clone()).px_3().pb_1().type_meta();
            line.tabular().text_color(muted).child(words)
        });
        let rows = report.iter().flat_map(|it| {
            let rows = it.days.iter();
            rows.map(|day| render_day(day, it.until(day), now, data, cx))
        });
        let list = v_flex()
            .id("attendance-history")
            .test_support()
            .role(Role::List)
            .aria_label(title)
            .children(rows);
        v_flex()
            .child(head)
            .children(sum)
            .child(list)
            .when(is_empty, |it| {
                let none = div().px_3().type_row().text_color(muted);
                it.child(none.child(text("attendance.empty_month")))
            })
            .when(known.is_none() && self.failure.is_none(), |it| {
                it.child(div().px_3().child(Spinner::new().color(muted)))
            })
            .into_any_element()
    }

    fn copy(&self, month: Month, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let remote = self.remote.read(cx);
        let own = remote.attendance(data.id());
        let own = own.filter(|it| beginning(it.today).date().0 == month);
        let Some(known) = own.or_else(|| remote.attendance_in(data.id(), month)) else {
            return;
        };
        let table = MonthReport::new(month, known).table(data);
        copy_words(table, cx);
        let done = notice(|| text("attendance.copied")).id::<MonthCopied>();
        window.push_notification(done.autohide(true), cx);
    }

    fn render_problems(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.failure.is_none() && self.problem.is_none() {
            return None;
        }
        let line = |id: &'static str, words: SharedString| {
            div()
                .id(id)
                .test_support()
                .role(Role::Alert)
                .aria_label(words.clone())
                .type_row()
                .text_color(cx.theme().danger)
                .child(words)
        };
        let change = self
            .problem
            .map(|(_, it)| line("attend-problem", change_words(it)));
        let list = self.failure.map(|failure| {
            let words = match failure {
                Failure::Unreachable => text("attendance.offline"),
                Failure::Failing | Failure::Malformed => text("attendance.failing"),
                other => request_words(other),
            };
            let again = Button::new("attendance-again")
                .outline()
                .border_color(cx.theme().border)
                .label(text("attendance.again"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.failure = None;
                    this.look(cx);
                    cx.notify();
                }));
            v_flex()
                .gap_3()
                .child(line("attendance-problem", words))
                .child(h_flex().child(again))
        });
        Some(v_flex().px_3().gap_3().children(change).children(list))
    }
}

/// Why checking in or out did not work.
fn change_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Changed => text("attendance.changed"),
        Failure::TooMany(_) => text("attendance.too_often"),
        // The server may have taken it, and only its answer got lost.
        Failure::Unreachable | Failure::Failing | Failure::Malformed => text("attendance.unsure"),
        other => request_words(other),
    }
}

fn icon(state: WorkState) -> AppIcon {
    match state {
        WorkState::Working => AppIcon::Briefcase,
        WorkState::Break => AppIcon::Utensils,
        WorkState::Outside => AppIcon::Footprints,
        WorkState::Off | WorkState::Unknown => AppIcon::House,
    }
}

fn tint(state: WorkState) -> u64 {
    match state {
        WorkState::Working => 3,
        WorkState::Break => 1,
        WorkState::Outside => 5,
        WorkState::Off | WorkState::Unknown => 4,
    }
}

/// What a mark says by itself.
fn mark_words(state: WorkState) -> SharedString {
    text(match state {
        WorkState::Working => "attendance.working",
        WorkState::Break => "attendance.break",
        WorkState::Outside => "attendance.outside",
        WorkState::Off => "attendance.off",
        WorkState::Unknown => "attendance.unknown",
    })
}

/// What somebody is after the marks of today.
fn state_words(marks: &[WorkMark]) -> SharedString {
    match marks.last() {
        None => text("attendance.not_yet"),
        Some(last) => mark_words(last.state),
    }
}

/// "Bekerja 7 jam 30 menit · Istirahat 45 menit". A day without a break does
/// not mention any.
fn lengths(work: u32, rest: u32) -> SharedString {
    let work = text_with("attendance.worked", "length", &length_label(work));
    if rest == 0 {
        return work;
    }
    let rest = text_with("attendance.rested", "length", &length_label(rest));
    format!("{work} · {rest}").into()
}

/// The midnight that a day of the server begins with.
fn beginning(day: Day) -> Moment {
    let day = day.get() - Day::FIRST_IN_APP.get();
    Moment::new(u32::try_from(day).unwrap_or(0), 0, 0)
}

fn heading(title: SharedString, aside: Option<SharedString>, cx: &App) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .px_3()
        .pb_1()
        .gap_3()
        .child(
            div()
                .flex_1()
                .type_row()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .children(aside.map(|it| div().type_meta().tabular().text_color(muted).child(it)))
}

fn render_person(
    member: &Member,
    marks: &[WorkMark],
    is_away: bool,
    now: Timestamp,
    data: &Workspace,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let name = SharedString::from(&member.name);
    let state = match marks.last() {
        None if is_away => text("attendance.on_leave"),
        None => text("attendance.not_yet"),
        Some(last) => {
            let since = moment_label(data.moment_of(last.at));
            format!("{}, {since}", mark_words(last.state)).into()
        }
    };
    let length = (!marks.is_empty()).then(|| {
        let (work, _) = minutes(marks, Some(now));
        length_label(work)
    });
    let label = match &length {
        Some(length) => format!("{name}, {state}, {length}"),
        None => format!("{name}, {state}"),
    };
    h_flex()
        .id(("attending", member.id.0))
        .test_support()
        .role(Role::ListItem)
        .aria_label(label)
        .h(rems(2.75))
        .px_3()
        .gap_3()
        .type_row()
        .child(PersonToken::new(member).size(TokenSize::Small))
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(
            div()
                .flex_none()
                .tabular()
                .when(marks.is_empty(), |it| it.text_color(muted))
                .child(state),
        )
        .child(
            div()
                .flex_none()
                .w(rems(8.5))
                .text_right()
                .tabular()
                .text_color(muted)
                .children(length),
        )
        .into_any_element()
}

/// A day that is over, or the one that goes on `until` now.
fn render_day(
    day: &WorkDay,
    until: Option<Timestamp>,
    now: Moment,
    data: &Workspace,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let title = date_label(beginning(day.day), now);
    let (from, to) = hours_of(day, data);
    let to = to.unwrap_or_else(|| match until {
        Some(_) => text("attendance.still_in"),
        None => text("attendance.no_out"),
    });
    let hours = format!("{from} – {to}");
    let (work, rest) = minutes(&day.marks, until);
    let length = lengths(work, rest);
    h_flex()
        .id(("attended", u64::try_from(day.day.get()).unwrap_or(0)))
        .test_support()
        .role(Role::ListItem)
        .aria_label(format!("{title}, {hours}, {length}"))
        .min_h(rems(2.75))
        .px_3()
        .gap_3()
        .type_row()
        .tabular()
        .child(div().flex_none().w(rems(8.)).child(title))
        .child(div().flex_1().min_w_0().truncate().child(hours))
        .child(div().flex_none().text_color(muted).child(length))
        .into_any_element()
}

impl Render for AttendanceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.workspace.read(cx);
        let (id, sees_all) = (data.id(), is_manager(data));
        let remote = self.remote.read(cx);
        let own = remote.attendance(id);
        let today = remote.attendance_today(id).filter(|_| sees_all);
        let muted = cx.theme().muted_foreground;
        let is_loading = own.is_none() && self.failure.is_none();
        let body = v_flex()
            .px_3()
            .pt_2()
            .pb_8()
            .gap_6()
            .children(self.render_problems(cx))
            .children(own.map(|own| self.render_own(own, cx)))
            .child(
                div()
                    .id("attendance-told")
                    .test_support()
                    .role(Role::Note)
                    .aria_label(text("attendance.told"))
                    .px_3()
                    .type_meta()
                    .text_color(muted)
                    .child(text("attendance.told")),
            )
            .children(today.map(|today| self.render_today(today, cx)))
            .children(own.map(|own| {
                if data.offers(Capability::AttendanceMonths) {
                    self.render_month(own, cx)
                } else {
                    self.render_history(own, cx)
                }
            }))
            .when(is_loading, |body| {
                body.child(div().px_3().child(Spinner::new().color(muted)))
            });
        v_flex()
            .id("attendance-page")
            .test_support()
            .size_full()
            .child(pages::header(
                AppIcon::Clock,
                app_tokens(cx).pastel(1),
                text("attendance.title"),
                text("attendance.hint"),
                cx,
            ))
            .child(
                div()
                    .id("attendance")
                    .track_focus(&self.focus)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("attendance-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(body),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}
