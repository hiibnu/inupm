//! The choices for each property of a task, the same wherever they are offered.

use std::rc::Rc;

use gpui_kit::{
    AnyView, App, Bounds, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    HitboxBehavior, IntoElement, ParentElement, Pixels, Point, Render, ScrollEvent, Styled,
    Subscription, Window, anchored,
    base::{POPUP_PRIORITY, actions::Cancel, layer_priority},
    canvas,
    component::menu::{PopupMenu, PopupMenuItem},
    deferred, div, px,
};
use inupm_domain::{
    Capability, Due, Moment, Priority, ProjectId, Repeat, StageId, Task, TaskStatus, Weekdays,
    Workspace,
};
pub(crate) use inupm_ui::{Choices, choose, people, people_in};
use inupm_ui::{date_label, due_date_label, priority_label, stage_label, text};

use crate::{DateField, labels::repeat_label};

/// Closes the menu of a button once what holds the button scrolls. Such a menu
/// moves with its button, also to where the button cannot be seen.
pub fn close_on_scroll(event: &ScrollEvent, window: &mut Window, cx: &mut App) {
    let mut focused = window.context_stack().into_iter();
    if has_moved(event) && focused.any(|it| it.contains("PopupMenu")) {
        window.dispatch_action(Box::new(Cancel), cx);
    }
}

fn has_moved(event: &ScrollEvent) -> bool {
    event.delta.pixel_delta(px(1.)) != Point::default()
}

/// The statuses of a project.
pub(crate) fn stages(project: ProjectId, data: &Workspace) -> Choices<StageId> {
    let stages = data.stages(project);
    stages.map(|stage| (stage.id, stage_label(stage))).collect()
}

pub(crate) fn priorities() -> Choices<Priority> {
    Priority::ALL
        .map(|priority| (priority, priority_label(priority)))
        .to_vec()
}

/// Some moment of a day, for labels that only show the day.
pub(crate) fn midday(day: u32) -> Moment {
    Moment::new(day, 12, 0)
}

/// A day from a file. Nothing comes this late, and more would not fit into a
/// [`Moment`].
pub(crate) fn read_day(words: &str) -> Option<u32> {
    let day = words.parse().ok()?;
    (day < 100_000).then_some(day)
}

/// What else the menu for a due date leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum More {
    Day(DateField),
    Repeat,
}

/// Offers the days people pick most, any other date in a calendar, or none.
/// Another day keeps the time that someone chose.
pub fn choose_due(
    menu: PopupMenu,
    now: Moment,
    current: Option<Due>,
    more: &[More],
    pick: impl Fn(Option<Due>, &mut Window, &mut App) + Clone + 'static,
    open: impl Fn(More, &mut Window, &mut App) + 'static,
) -> PopupMenu {
    let time = current.and_then(Due::time);
    let mut dates: Choices<Option<Due>> = [0, 1, 2, 3, 7]
        .map(|days| {
            let due = Due::on(now.day() + days);
            (Some(due.with_time(time)), date_label(due.moment(), now))
        })
        .to_vec();
    if let Some(due) = current {
        match dates.iter_mut().find(|(date, _)| *date == current) {
            Some((_, label)) => *label = due_date_label(due, now),
            None => dates.insert(0, (current, due_date_label(due, now))),
        }
    }
    let menu = choose(menu, &dates, current, pick.clone());
    let open = Rc::new(open);
    let menu = more.iter().fold(menu, |menu, more| {
        let (more, open) = (*more, open.clone());
        let label = match more {
            More::Day(DateField::Start) => "date.start_menu",
            More::Day(_) => "task.pick_date",
            More::Repeat => "repeat.menu",
        };
        let item = PopupMenuItem::new(text(label));
        menu.item(item.on_click(move |_, window, cx| open(more, window, cx)))
    });
    choose(
        menu.separator(),
        &[(None, text("task.no_due"))],
        current,
        pick,
    )
}

/// Offers how often a task comes back, or that it does not. `day` is the one
/// that the rhythm starts from.
pub fn choose_repeat(
    menu: PopupMenu,
    current: Option<Repeat>,
    day: u32,
    pick: impl Fn(Option<Repeat>, &mut Window, &mut App) + Clone + 'static,
    open_weekdays: impl Fn(Weekdays, &mut Window, &mut App) + 'static,
) -> PopupMenu {
    let (_, day_of_month) = midday(day).date();
    let monthly = match current {
        Some(monthly @ Repeat::Monthly(_)) => monthly,
        _ => Repeat::Monthly(day_of_month),
    };
    let rhythms: Choices<Option<Repeat>> = [
        Repeat::Daily,
        Repeat::WorkDays,
        Repeat::Weekly,
        Repeat::Fortnightly,
        monthly,
    ]
    .map(|repeat| (Some(repeat), repeat_label(repeat)))
    .to_vec();
    let days = match current {
        Some(Repeat::On(days)) => Some(days),
        _ => None,
    };
    let start = days.or_else(|| Weekdays::new([midday(day).weekday()]));
    let item = PopupMenuItem::new(text("repeat.on_menu")).checked(days.is_some());
    let menu = choose(menu, &rhythms, current, pick.clone())
        .item(item.on_click(move |_, window, cx| {
            if let Some(days) = start {
                open_weekdays(days, window, cx);
            }
        }))
        .separator();
    choose(menu, &[(None, text("repeat.never"))], current, pick)
}

/// What a menu of days leads to besides the days.
pub(crate) fn beyond_days(data: &Workspace) -> &'static [More] {
    const ALL: [More; 3] = [
        More::Day(DateField::Due),
        More::Day(DateField::Start),
        More::Repeat,
    ];
    let count = ALL.len() - usize::from(!data.offers(Capability::Repeating));
    &ALL[..count]
}

/// The day that the rhythm of a task starts from.
pub fn repeat_day(due: Option<Due>, now: Moment) -> u32 {
    due.map_or_else(|| now.day(), Due::day)
}

/// A property with a shortcut of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Status,
    Owner,
    Priority,
    Due,
    Project,
}

/// What a menu leaves to whoever opened it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Any other day, or a time.
    Calendar(DateField),
    /// The task gets another key there, so someone offers to undo it.
    Project(ProjectId),
    /// How often it comes back.
    Repeat,
}

/// Fills a menu that changes one property of a task.
pub fn property(
    menu: PopupMenu,
    property: Property,
    task: &Task,
    workspace: &Entity<Workspace>,
    ask: impl Fn(Ask, &mut Window, &mut App) + 'static,
    cx: &App,
) -> PopupMenu {
    let id = task.id;
    let shared = workspace.clone();
    match property {
        Property::Status => {
            let stages = stages(task.project, workspace.read(cx));
            choose(menu, &stages, task.stage(), move |stage, _, cx| {
                edit(&shared, cx, |data| data.set_task_stage(id, stage));
            })
        }
        Property::Priority => choose(menu, &priorities(), task.priority, move |value, _, cx| {
            edit(&shared, cx, |data| data.set_task_priority(id, value));
        }),
        Property::Owner => choose(
            menu,
            &people_in(workspace.read(cx), task.project),
            task.owner,
            move |owner, _, cx| {
                edit(&shared, cx, |data| data.set_task_owner(id, owner));
            },
        ),
        Property::Due => {
            let now = workspace.read(cx).now();
            let pick = move |due, _: &mut Window, cx: &mut App| {
                edit(&shared, cx, |data| data.set_task_due(id, due));
            };
            let more = [
                More::Day(DateField::Due),
                More::Day(DateField::Start),
                More::Repeat,
            ];
            // Finished work does not come back.
            let can_repeat =
                workspace.read(cx).offers(Capability::Repeating) && task.status != TaskStatus::Done;
            let count = more.len() - usize::from(!can_repeat);
            choose_due(
                menu,
                now,
                task.due,
                &more[..count],
                pick,
                move |more, window, cx| {
                    let what = match more {
                        More::Day(field) => Ask::Calendar(field),
                        More::Repeat => Ask::Repeat,
                    };
                    ask(what, window, cx);
                },
            )
        }
        Property::Project => {
            let data = workspace.read(cx);
            let projects = data.projects().into_iter();
            let projects: Choices<_> = projects
                .filter(|project| data.can_work_in(project.id))
                .map(|project| (project.id, (&project.name).into()))
                .collect();
            let ask = Rc::new(ask);
            choose(menu, &projects, task.project, move |to, window, cx| {
                ask(Ask::Project(to), window, cx);
            })
        }
    }
}

/// Fills a menu that says how often a task comes back. `open_weekdays` hears of
/// the first days when someone chooses them one by one.
pub fn repeat(
    menu: PopupMenu,
    task: &Task,
    workspace: &Entity<Workspace>,
    open_weekdays: impl Fn(Weekdays, &mut Window, &mut App) + 'static,
    cx: &App,
) -> PopupMenu {
    let (id, shared) = (task.id, workspace.clone());
    let day = repeat_day(task.due, workspace.read(cx).now());
    let pick = move |repeat, _: &mut Window, cx: &mut App| {
        edit(&shared, cx, |data| data.set_task_repeat(id, repeat));
    };
    choose_repeat(menu, task.repeat(), day, pick, open_weekdays)
}

/// Changes the workspace, and tells its readers only when something changed.
pub fn edit(
    workspace: &Entity<Workspace>,
    cx: &mut App,
    edit: impl FnOnce(&mut Workspace) -> bool,
) {
    workspace.update(cx, |workspace, cx| {
        if edit(workspace) {
            cx.notify();
        }
    });
}

/// A menu or calendar opened at a point instead of from a button. It has the
/// keyboard until it closes, and then returns it to `home`. Scrolling beside it
/// closes it, because what it belongs to would move away from under it.
pub struct Floating {
    at: Point<Pixels>,
    content: AnyView,
    close: Rc<dyn Fn(&mut App)>,
    _closed: Subscription,
}

impl Floating {
    pub fn open<V: 'static, M>(
        at: Point<Pixels>,
        menu: Entity<M>,
        window: &mut Window,
        cx: &mut Context<V>,
        home: FocusHandle,
        clear: fn(&mut V),
    ) -> Self
    where
        M: Render + Focusable + EventEmitter<DismissEvent>,
    {
        menu.focus_handle(cx).focus(window, cx);
        let closed = cx.subscribe_in(
            &menu,
            window,
            move |this, menu, _: &DismissEvent, window, cx| {
                // A click that closes the menu may already have focused a field.
                let is_free = window.focused(cx).is_none();
                if is_free || menu.focus_handle(cx).contains_focused(window, cx) {
                    home.focus(window, cx);
                }
                clear(this);
                cx.notify();
            },
        );
        let shown = menu.downgrade();
        let close = move |cx: &mut App| {
            // An error means that it closed already.
            _ = shown.update(cx, |_, cx| cx.emit(DismissEvent));
        };
        Self {
            at,
            content: menu.into(),
            close: Rc::new(close),
            _closed: closed,
        }
    }

    pub(crate) fn close(&self, cx: &mut App) {
        (self.close)(cx);
    }

    pub fn render(&self) -> impl IntoElement + use<> {
        let close = self.close.clone();
        // Lies over the window and under the menu, and lets everything through.
        let beside = canvas(
            |_, window, _| {
                let window_bounds = Bounds::new(Point::default(), window.viewport_size());
                window.insert_hitbox(window_bounds, HitboxBehavior::Normal)
            },
            move |_, beside, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase.bubble() && has_moved(event) && beside.should_handle_scroll(window) {
                        close(cx);
                    }
                });
            },
        );
        deferred(
            div().absolute().child(beside.absolute()).child(
                anchored()
                    .position(self.at)
                    .snap_to_window_with_margin(px(8.))
                    .child(self.content.clone()),
            ),
        )
        // Above a dialog that it was opened from.
        .with_priority(layer_priority(POPUP_PRIORITY))
    }
}
