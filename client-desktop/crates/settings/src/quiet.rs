//! The times when nobody should disturb the current member, and the words that
//! count as a mention.

use gpui_kit::{
    App, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        menu::DropdownMenu,
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Capability, Moment, QuietHours, Weekdays, Workspace};
use inupm_ui::{
    TypeScale, choose, end_label, moment_label, notice, soft_input, text, text_count, text_with,
    undo_button,
};

use crate::{
    SettingsView,
    controls::{block, row, rows},
};

/// Identifies the notice about a removed keyword.
struct KeywordRemoved;

pub fn quiet_block(workspace: &Entity<Workspace>, cx: &App) -> impl IntoElement + use<> {
    let data = workspace.read(cx);
    let hours = data.quiet_hours();
    let schedule = {
        let workspace = workspace.clone();
        Switch::new("quiet-schedule")
            .checked(hours.is_some())
            .accessibility_label(text("settings.quiet_week"))
            .on_change(move |is_on, _, cx| {
                let hours = is_on.then(QuietHours::after_work).flatten();
                set_hours(&workspace, hours, cx);
            })
    };
    let mut parts = vec![
        now_row(workspace, cx),
        row(
            text("settings.quiet_week"),
            Some(text("settings.quiet_week_hint")),
            schedule,
            cx,
        ),
    ];
    if let Some(hours) = hours {
        parts.push(row(
            text("settings.quiet_days"),
            None,
            days(hours, workspace, cx),
            cx,
        ));
        parts.push(row(
            text("settings.quiet_from"),
            None,
            time_button(hours, false, workspace, cx),
            cx,
        ));
        parts.push(row(
            text("settings.quiet_to"),
            None,
            time_button(hours, true, workspace, cx),
            cx,
        ));
    }
    // Without an inbox on the server it stays on this device.
    let hint = if workspace.read(cx).offers(Capability::Inbox) {
        "settings.quiet_hint"
    } else {
        "settings.quiet_hint_here"
    };
    block("quiet.title", Some(hint), cx).child(rows(parts, cx))
}

fn change(workspace: &Entity<Workspace>, cx: &mut App, edit: impl FnOnce(&mut Workspace)) {
    workspace.update(cx, |workspace, cx| {
        edit(workspace);
        cx.notify();
    });
}

fn set_hours(workspace: &Entity<Workspace>, hours: Option<QuietHours>, cx: &mut App) {
    change(workspace, cx, |data| _ = data.set_quiet_hours(hours));
}

/// Starts it for a while, or says until when it runs and ends it.
fn now_row(workspace: &Entity<Workspace>, cx: &App) -> Div {
    let data = workspace.read(cx);
    let now = data.now();
    if let Some(until) = data.quiet_until(data.me()) {
        let held = data.held_count() as u64;
        let held =
            (held > 0).then(|| text_count("settings.quiet_held_one", "settings.quiet_held", held));
        let workspace = workspace.clone();
        let end = Button::new("end-quiet")
            .outline()
            .border_color(cx.theme().border)
            .label(text("quiet.end"))
            .on_click(move |_, _, cx| change(&workspace, cx, |data| _ = data.end_quiet()));
        let title = text_with("quiet.until", "at", &end_label(until, now));
        return row(title, held, end, cx);
    }
    let spans = [
        ("quiet.half_hour", now.plus_minutes(30)),
        ("quiet.hour", now.plus_minutes(60)),
        ("quiet.tomorrow", now.next_mornings().0),
    ];
    let spans = spans.map(|(key, until)| {
        let workspace = workspace.clone();
        Button::new(key)
            .outline()
            .border_color(cx.theme().border)
            .label(text(key))
            .on_click(move |_, _, cx| change(&workspace, cx, |data| data.set_quiet(until)))
    });
    row(
        text("settings.quiet_now"),
        Some(text("settings.quiet_now_hint")),
        h_flex().flex_wrap().gap_2().children(spans),
        cx,
    )
}

/// The days on which the hours begin. One of them always stays.
fn days(hours: QuietHours, workspace: &Entity<Workspace>, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    h_flex()
        .flex_wrap()
        .gap_1p5()
        .children((0..7u32).map(|day| {
            let is_on = hours.days.contains(day);
            let workspace = workspace.clone();
            let (ring, hover) = (theme.ring, theme.list_hover);
            div()
                .id(("quiet-day", u64::from(day)))
                .test_support()
                .role(Role::CheckBox)
                .aria_label(text(&format!("date.weekday_name_{day}")))
                .aria_selected(is_on)
                .focusable()
                .tab_index(0)
                .flex()
                .items_center()
                .justify_center()
                .size(rems(2.5))
                .rounded_full()
                .border_1()
                .border_color(theme.transparent)
                .focus_visible(move |day| day.border_color(ring))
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
                .on_click(move |_, _, cx| {
                    let others = hours.days.iter().filter(|other| *other != day);
                    if let Some(days) = Weekdays::new(others.chain((!is_on).then_some(day))) {
                        set_hours(&workspace, Some(QuietHours { days, ..hours }), cx);
                    }
                })
                .child(text(&format!("date.weekday_{day}")))
        }))
}

fn clock(minutes: u32) -> SharedString {
    moment_label(Moment::new(0, 0, 0).plus_minutes(minutes))
}

/// The hour at which it begins or ends.
fn time_button(
    hours: QuietHours,
    is_end: bool,
    workspace: &Entity<Workspace>,
    cx: &App,
) -> impl IntoElement + use<> {
    let (id, name, current) = if is_end {
        ("quiet-to", "settings.quiet_to", hours.to)
    } else {
        ("quiet-from", "settings.quiet_from", hours.from)
    };
    let shown = if is_end && hours.to <= hours.from {
        text_with("settings.quiet_next_day", "at", &clock(current))
    } else {
        clock(current)
    };
    let workspace = workspace.clone();
    Button::new(id)
        .outline()
        .border_color(cx.theme().border)
        .accessibility_label(format!("{}: {shown}", text(name)))
        .child(
            h_flex().gap_1p5().tabular().child(shown).child(
                Icon::new(IconName::ChevronDown)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            ),
        )
        .dropdown_menu(move |menu, _, _| {
            let workspace = workspace.clone();
            let times: Vec<_> = (0..24).map(|hour| (hour * 60, clock(hour * 60))).collect();
            choose(menu, &times, current, move |time, _, cx| {
                let hours = if is_end {
                    QuietHours { to: time, ..hours }
                } else {
                    QuietHours {
                        from: time,
                        ..hours
                    }
                };
                set_hours(&workspace, Some(hours), cx);
            })
        })
}

pub fn keyword_block(
    workspace: &Entity<Workspace>,
    field: &Entity<InputState>,
    cx: &Context<SettingsView>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let is_empty = field.read(cx).value().trim().is_empty();
    let is_full = workspace.read(cx).has_all_keywords();
    let words = workspace.read(cx).keywords();
    let words: Vec<_> = words
        .iter()
        .enumerate()
        .map(|(ix, word)| {
            let word = SharedString::from(word);
            let label = text_with("settings.keyword_remove", "word", &word);
            let removed = word.clone();
            h_flex()
                .pl_3()
                .pr_1()
                .py_1()
                .gap_1()
                .rounded_full()
                .bg(theme.muted)
                .type_row()
                .child(div().max_w(rems(16.)).truncate().child(word))
                .child(
                    Button::new(("remove-keyword", ix))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .accessibility_label(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.remove_keyword(&removed, window, cx);
                        })),
                )
        })
        .collect();
    let list = (!words.is_empty()).then(|| h_flex().flex_wrap().gap_2().children(words));
    let hint = if is_full {
        "settings.keywords_full"
    } else {
        "settings.keywords_hint"
    };
    block("settings.keywords", Some(hint), cx).child(
        v_flex().gap_3().children(list).child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .max_w(rems(20.))
                        .child(soft_input(field, cx).aria_label(text("settings.keywords"))),
                )
                .child(
                    Button::new("add-keyword")
                        .outline()
                        .border_color(theme.border)
                        .label(text("settings.keyword_add"))
                        .disabled(is_empty || is_full)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_keyword(window, cx);
                        })),
                ),
        ),
    )
}

impl SettingsView {
    pub(crate) fn add_keyword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.read(cx).has_all_keywords() {
            return;
        }
        let typed = self.keyword.read(cx).value();
        change(&self.workspace, cx, |data| _ = data.add_keyword(&typed));
        self.keyword.update(cx, |field, cx| {
            field.set_value("", window, cx);
            field.focus(window, cx);
        });
    }

    fn remove_keyword(&mut self, word: &str, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.workspace.read(cx).keywords();
        let Some(word) = known.iter().find(|it| ***it == *word).cloned() else {
            return;
        };
        let place = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.remove_keyword(&word)
        });
        let Some(place) = place else {
            return;
        };
        // The button that was pressed is gone.
        self.keyword.update(cx, |field, cx| field.focus(window, cx));
        let workspace = self.workspace.clone();
        let title = text_with("settings.keyword_removed", "word", &word);
        let undo = notice(move || title.clone())
            .id1::<KeywordRemoved>(SharedString::from(&word))
            .action(undo_button("undo-keyword", move |_, cx| {
                let word = word.clone();
                change(&workspace, cx, |data| {
                    data.restore_keyword(place, word);
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}
