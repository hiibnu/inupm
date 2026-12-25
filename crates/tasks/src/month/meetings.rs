//! Meetings in the calendar of My tasks: quiet rows below the tasks of a day.

use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex},
    div, rems,
};
use inupm_domain::{Meeting, Scope};
use inupm_ui::{TypeScale, moment_label, text_with};

use super::scale::{CHIP, Scale};
use crate::{TasksEvent, TasksView};

/// How many rows a day of a month has for meetings.
const ROWS: usize = 2;

impl TasksView {
    /// The meetings of each day of a week, in the order of the day.
    pub(super) fn meetings_in(&self, days: [Option<u32>; 7], cx: &Context<Self>) -> Rows {
        let mut rows = Rows::default();
        if self.scope != Scope::Mine {
            return rows;
        }
        for meeting in self.workspace.read(cx).my_meetings() {
            let day = Some(meeting.at.day());
            if let Some(ix) = days.iter().position(|other| *other == day) {
                rows.days[ix].push(meeting.clone());
            }
        }
        for day in &mut rows.days {
            day.sort_by_key(|meeting| meeting.at);
        }
        rows.is_cut = self.month.weeks.is_month();
        rows
    }

    pub(super) fn render_meetings(
        &self,
        meetings: &[Meeting],
        is_cut: bool,
        scale: Scale,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let shown = if is_cut && meetings.len() > ROWS {
            ROWS - 1
        } else {
            meetings.len()
        };
        let (shown, rest) = meetings.split_at(shown);
        let rows = shown.iter().map(|it| self.render_meeting(it, scale, cx));
        let mut rows: Vec<_> = rows.collect();
        if let Some(next) = rest.first() {
            rows.push(render_more(next.at.day(), rest.len(), scale, cx));
        }
        rows
    }

    fn render_meeting(&self, meeting: &Meeting, scale: Scale, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let is_over = meeting.end() <= self.workspace.read(cx).now();
        let id = meeting.id;
        let time = moment_label(meeting.at);
        let name = format!("{time} {}", meeting.title);
        let words = if scale.detail.has_title() {
            Some(SharedString::from(name.clone()))
        } else {
            scale.detail.has_words().then(|| time.clone())
        };
        let label = text_with("calendar.meeting", "name", &name);
        row(("calendar-meeting", id.0), label, words, cx)
            .opacity(if is_over { 0.6 } else { 1. })
            .text_color(theme.muted_foreground)
            .on_click(cx.listener(move |_, _, window, cx| {
                let focus = window.last_input_was_keyboard();
                cx.emit(TasksEvent::OpenMeeting { meeting: id, focus });
            }))
            .into_any_element()
    }
}

/// The meetings of a week.
#[derive(Default)]
pub(super) struct Rows {
    pub days: [Vec<Meeting>; 7],
    /// Whether a day has room for a few only.
    pub is_cut: bool,
}

/// The week has room for all of them.
fn render_more(day: u32, count: usize, scale: Scale, cx: &Context<TasksView>) -> AnyElement {
    let label = text_with("calendar.more_meetings", "count", &count.to_string());
    let words = if scale.detail.has_title() {
        label.clone()
    } else {
        format!("+{count}").into()
    };
    row(
        ("calendar-meetings", u64::from(day)),
        label,
        Some(words),
        cx,
    )
    .text_color(cx.theme().muted_foreground)
    .on_click(cx.listener(move |this, _, window, cx| {
        this.show_week_of(day, cx);
        this.focus.focus(window, cx);
    }))
    .into_any_element()
}

/// Without a surface of its own: a meeting is no task, and cannot be moved.
fn row(
    id: (&'static str, u64),
    label: SharedString,
    words: Option<SharedString>,
    cx: &Context<TasksView>,
) -> impl StatefulInteractiveElement + Styled + IntoElement + use<> {
    let theme = cx.theme();
    let (hover, ring) = (theme.list_hover, theme.ring);
    h_flex()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_index(0)
        .h(rems(CHIP))
        .w_full()
        .min_w_0()
        .px_1p5()
        .gap_1p5()
        .rounded(rems(0.5))
        .border_1()
        .border_color(theme.transparent)
        .type_meta()
        .tabular()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_color(ring))
        .child(Icon::new(AppIcon::CalendarDays).xsmall())
        .children(words.map(|words| div().flex_1().min_w_0().truncate().child(words)))
}
