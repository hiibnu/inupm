//! The days on which a company does not work, and the form that names one.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div, point, px, rems,
};
use inupm_domain::{Dates, Due, Holiday, Moment, NameProblem, Workspace};
use inupm_tasks::{Calendar, DateField, Spot, menus::Floating, note_bounds};
use inupm_ui::{TypeScale, full_date_label, notice, text, text_with, undo_button};

use crate::shell::Form;

/// Identifies the notification that offers undo.
struct HolidayRemoved;

pub struct HolidayManager {
    workspace: Entity<Workspace>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl HolidayManager {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace,
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    /// Asks for a day and its name. A day that has one gets the new one.
    fn open_form(&self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| HolidayForm::new(self.workspace.clone(), window, cx));
        let (field, workspace) = (form.clone(), self.workspace.clone());
        Form {
            title: text("holiday.new_title"),
            confirm: "holiday.create",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some((day, name)) = form.update(cx, |form, cx| form.chosen(window, cx)) else {
                    return false;
                };
                let done = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.set_holiday(day, &name)
                });
                if done != Ok(true) {
                    form.update(cx, |form, cx| {
                        form.is_full = true;
                        cx.notify();
                    });
                }
                done == Ok(true)
            }),
        }
        .open(window, cx);
    }

    fn remove(&self, it: Holiday, window: &mut Window, cx: &mut Context<Self>) {
        let is_gone = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.remove_holiday(it.day)
        });
        if !is_gone {
            return;
        }
        // Its button is gone.
        self.focus.focus(window, cx);
        let (workspace, Holiday { day, name }) = (self.workspace.clone(), it);
        let words = text_with("holiday.removed", "name", &name);
        let undo = notice(move || words.clone())
            .id1::<HolidayRemoved>(("holiday-removed", u64::from(day)))
            .action(undo_button("undo-holiday", move |window, cx| {
                let done = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    // Somebody else may have named the day meanwhile.
                    workspace.is_holiday(day) || workspace.set_holiday(day, &name) == Ok(true)
                });
                if !done {
                    let sorry = notice(|| text("name.not_allowed")).autohide(true);
                    window.push_notification(sorry, cx);
                }
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    fn render_row(holiday: &Holiday, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let day = full_date_label(Moment::new(holiday.day, 12, 0));
        let label = text_with("holiday.remove", "name", &holiday.name);
        let of = holiday.clone();
        h_flex()
            .id(("holiday", u64::from(holiday.day)))
            .test_support()
            .role(Role::Group)
            .aria_label(format!("{}, {day}", holiday.name))
            .px_3()
            .py_2()
            .gap_3()
            .child(Icon::new(AppIcon::CalendarX).small().text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .type_row()
                    .truncate()
                    .child(SharedString::from(&holiday.name)),
            )
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(day),
            )
            .child(
                Button::new(("remove-holiday", u64::from(holiday.day)))
                    .ghost()
                    .icon(Icon::new(AppIcon::Trash).text_color(muted))
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.remove(of.clone(), window, cx);
                    })),
            )
            .into_any_element()
    }
}

impl Render for HolidayManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let holidays = self.workspace.read(cx).holidays();
        let is_empty = holidays.is_empty();
        let rows: Vec<_> = holidays.iter().map(|it| Self::render_row(it, cx)).collect();
        v_flex()
            .id("holiday-manager")
            .test_support()
            .track_focus(&self.focus)
            .gap_1()
            .children(rows)
            .children(is_empty.then(|| {
                div()
                    .px_3()
                    .type_row()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("holiday.none"))
            }))
            .child(
                h_flex().px_3().pt_4().child(
                    Button::new("new-holiday")
                        .secondary()
                        .icon(IconName::Plus)
                        .label(text("holiday.new"))
                        .on_click(cx.listener(|this, _, window, cx| this.open_form(window, cx))),
                ),
            )
    }
}

struct HolidayForm {
    workspace: Entity<Workspace>,
    day: u32,
    field: Entity<InputState>,
    /// Someone tried to go on without a name.
    is_missing: bool,
    /// The workspace has room for no more.
    is_full: bool,
    spot: Spot,
    day_focus: FocusHandle,
    calendar: Option<Floating>,
    _subscription: Subscription,
}

impl HolidayForm {
    fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("holiday.name_hint")));
        Self {
            // What is said about the name depends on the name.
            _subscription: cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.is_full = false;
                    cx.notify();
                }
            }),
            day: workspace.read(cx).now().day(),
            workspace,
            field,
            is_missing: false,
            is_full: false,
            spot: Spot::default(),
            day_focus: cx.focus_handle().tab_stop(true),
            calendar: None,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    fn check(&self, cx: &Context<Self>) -> Result<String, NameProblem> {
        let typed = self.field.read(cx).value();
        self.workspace.read(cx).check_holiday_name(&typed)
    }

    /// What can be used. Otherwise the form says why not and the keyboard
    /// returns to the name.
    fn chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<(u32, String)> {
        let name = self.check(cx);
        self.is_missing = name == Err(NameProblem::Missing);
        cx.notify();
        if name.is_err() {
            self.focus(window, cx);
        }
        Some((self.day, name.ok()?))
    }

    fn open_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = self.spot.get() else {
            return;
        };
        let dates = Dates {
            start: None,
            due: Some(Due::on(self.day)),
        };
        let form = cx.weak_entity();
        self.calendar = Some(Calendar::open(
            button.bottom_left() + point(px(0.), px(4.)),
            (self.workspace.read(cx).now(), dates, DateField::Needed),
            self.day_focus.clone(),
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                if let Some(due) = dates.due {
                    // An error means the dialog closed.
                    _ = form.update(cx, |form, cx| {
                        form.day = due.day();
                        form.is_full = false;
                        cx.notify();
                    });
                }
            },
        ));
        cx.notify();
    }

    fn render_day(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let (label, value) = (
            text("holiday.day"),
            full_date_label(Moment::new(self.day, 12, 0)),
        );
        let button = Button::new("holiday-day")
            .track_focus(&self.day_focus)
            .ghost()
            .accessibility_label(format!("{label}: {value}"))
            .child(
                h_flex()
                    .gap_2()
                    .child(value)
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_calendar(window, cx)));
        h_flex()
            .min_h(rems(2.75))
            .gap_3()
            .type_row()
            .child(Icon::new(AppIcon::Calendar).small().text_color(muted))
            .child(div().flex_none().text_color(muted).child(label))
            .child(
                h_flex()
                    .relative()
                    .child(note_bounds(&self.spot))
                    .child(button),
            )
    }
}

impl Render for HolidayForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = match self.check(cx) {
            Err(NameProblem::TooLong) => Some("holiday.name_too_long"),
            Err(NameProblem::NotAllowed) => Some("name.not_allowed"),
            Err(NameProblem::Missing) if self.is_missing => Some("holiday.name_missing"),
            _ if self.is_full => Some("holiday.full"),
            _ => None,
        };
        let note = problem.map(|problem| {
            div()
                .type_meta()
                .text_color(cx.theme().danger)
                .child(text(problem))
        });
        v_flex()
            .pt_2()
            .gap_1p5()
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text("holiday.name")),
            )
            .children(note)
            .child(self.render_day(cx))
            .children(self.calendar.as_ref().map(Floating::render))
    }
}
