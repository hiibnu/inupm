//! The menus of a task on its page, from the pointer and the keyboard.

use std::rc::Rc;

use gpui_kit::{
    App, Context, Pixels, Point, Window,
    component::menu::{PopupMenu, PopupMenuItem},
    point, px,
};
use inupm_domain::{Capability, Repeat, Task, TaskId, TaskStatus, Weekdays, Workspace};
use inupm_ui::text;

use super::{Layout, TasksEvent, TasksView};
use crate::{
    Calendar, DateField, TagPicker, TaskAction, WeekdayPicker,
    menus::{self, Ask, Floating, Property},
};

impl TasksView {
    /// Opens the full menu of a task where it was clicked.
    pub(crate) fn open_context_menu(
        &mut self,
        id: TaskId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected != Some(id) {
            self.selected = Some(id);
            cx.emit(TasksEvent::Selected(id));
        }
        self.open_menu(None, at, window, cx);
        // The area around the row would take the keyboard back from the menu.
        window.prevent_default();
    }

    /// Opens one choice next to the selected task.
    pub(super) fn choose(
        &mut self,
        property: Property,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.take_start(window, cx);
        if !self.is_selection_shown() {
            return;
        }
        if self
            .selected
            .is_some_and(|id| self.refuse_archived(id, window, cx))
        {
            return;
        }
        if property == Property::Owner
            && let Some(id) = self.selected
            && self.workspace.read(cx).is_private_task(id)
        {
            // This explains why there is nobody to choose.
            self.act(id, TaskAction::Helpers, window, cx);
            return;
        }
        let at = self.beside_selection(window, cx);
        self.open_menu(Some(property), at, window, cx);
    }

    /// Explains why a task of an archived project does not change. Says
    /// whether it did.
    fn refuse_archived(&self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_fixed = !self.workspace.read(cx).can_change_task(id);
        if is_fixed {
            self.act(id, TaskAction::Relate, window, cx);
        }
        is_fixed
    }

    /// Closes what is open beside a task, once that has moved from under it.
    pub(crate) fn close_floating(&self, cx: &mut Context<Self>) {
        let open = [&self.menu, &self.calendar, &self.tag_picker];
        for floating in open.into_iter().flatten() {
            floating.close(cx);
        }
    }

    fn beside_selection(&mut self, window: &Window, cx: &mut Context<Self>) -> Point<Pixels> {
        let at = self.selected_bounds.get().map_or_else(
            || point(window.viewport_size().width / 2., px(200.)),
            |bounds| bounds.origin + point(px(24.), bounds.size.height.min(px(52.))),
        );
        match self.selected.filter(|_| self.layout() == Layout::Calendar) {
            // It may have been scrolled away.
            Some(id) if let Some(bounds) = self.selected_bounds.get() => {
                cx.notify();
                at + point(px(0.), self.month.scroll_to(id, bounds))
            }
            _ => at,
        }
    }

    pub(super) fn choose_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_start(window, cx);
        if self.is_selection_shown()
            && let Some(id) = self.selected
            && !self.refuse_archived(id, window, cx)
        {
            let at = self.beside_selection(window, cx);
            self.open_tags(id, at, window, cx);
        }
    }

    fn open_tags(
        &mut self,
        id: TaskId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.workspace.read(cx).task(id) else {
            return;
        };
        if !self.workspace.read(cx).offers(Capability::TaskDetails) {
            return;
        }
        let chosen = self.workspace.read(cx).tags_on(task);
        let workspace = self.workspace.clone();
        self.tag_picker = Some(TagPicker::open(
            at,
            self.workspace.clone(),
            chosen,
            self.focus.clone(),
            window,
            cx,
            (
                |this: &mut Self| this.tag_picker = None,
                move |tag, is_tagged, _: &mut Window, cx: &mut App| {
                    menus::edit(&workspace, cx, |data| data.set_tagged(id, tag, is_tagged));
                },
            ),
        ));
        cx.notify();
    }

    /// Opens a menu for one property of the selected task, or for all of them.
    fn open_menu(
        &mut self,
        property: Option<Property>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let selected = self.selected.and_then(|id| workspace.read(cx).task(id));
        let Some(task) = selected.cloned() else {
            return;
        };
        let id = task.id;
        let view = cx.entity().downgrade();
        let ask = {
            let view = view.clone();
            move |ask, window: &mut Window, cx: &mut App| {
                // An error means the page closed.
                _ = view.update(cx, |view, cx| match ask {
                    Ask::Calendar(field) => view.open_calendar(id, field, at, window, cx),
                    Ask::Project(to) => view.act(id, TaskAction::MoveTo(to), window, cx),
                    Ask::Repeat => Self::open_repeat_after_menu(id, at, window, cx),
                });
            }
        };
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            if let Some(property) = property {
                return menus::property(menu, property, &task, &workspace, ask, cx);
            }
            let item =
                |name: &str, choose: fn(&mut Self, TaskId, &mut Window, &mut Context<Self>)| {
                    let view = view.clone();
                    PopupMenuItem::new(text(name)).on_click(move |_, window, cx| {
                        // An error means the page closed.
                        _ = view.update(cx, |view, cx| choose(view, id, window, cx));
                    })
                };
            let act = |(action, name): (TaskAction, &str)| {
                let view = view.clone();
                PopupMenuItem::new(text(name)).on_click(move |_, window, cx| {
                    // An error means the page closed.
                    _ = view.update(cx, |view, cx| view.act(id, action, window, cx));
                })
            };
            let tagged = view.clone();
            let tags = PopupMenuItem::new(text("tag.menu")).on_click(move |_, window, cx| {
                // An error means the page closed.
                _ = tagged.update(cx, |view, cx| view.open_tags(id, at, window, cx));
            });
            let data = workspace.read(cx);
            let (ties, copies) = (ties(&task, data), TaskAction::copies(&task, data));
            let is_private = data.is_private_task(id);
            let task = Rc::new(task);
            let submenu = |menu: PopupMenu,
                           (property, name): (Property, &str),
                           window: &mut Window,
                           cx: &mut Context<PopupMenu>| {
                let (task, workspace, ask) = (task.clone(), workspace.clone(), ask.clone());
                menu.submenu(text(name), window, cx, move |menu, _, cx| {
                    menus::property(menu, property, &task, &workspace, ask.clone(), cx)
                })
            };
            let menu = menu.item(item("task.open", Self::open));
            let has_details = data.offers(Capability::TaskDetails);
            let has_templates = data.offers(Capability::Templates);
            let all = |menu, acts: Vec<_>| {
                let acts = acts.into_iter();
                acts.fold(menu, |menu: PopupMenu, it| menu.item(act(it)))
            };
            let telling = telling(&task, data);
            if !data.can_change_task(id) {
                return all(menu, telling);
            }
            let has_projects = data.projects().len() > 1;
            let mut menu = menu.separator();
            for property in [
                (Property::Status, "task.status"),
                (Property::Owner, "task.owner"),
                (Property::Priority, "task.priority"),
                (Property::Due, "task.due"),
            ] {
                // Nobody else can work on a private task.
                if !(is_private && property.0 == Property::Owner) {
                    menu = submenu(menu, property, window, cx);
                }
            }
            if has_details {
                menu = menu.item(tags);
            }
            if has_details && !is_private {
                menu = menu.item(act((TaskAction::Helpers, "helper.menu")));
            }
            menu = menu.separator();
            menu = all(menu, ties);
            if has_details && has_projects {
                menu = submenu(menu, (Property::Project, "task.move_to"), window, cx);
            }
            let has_copies = !copies.is_empty();
            menu = all(menu, copies);
            if has_templates {
                menu = menu.item(act((TaskAction::SaveAsTemplate, "template.save_task")));
            }
            if has_details || has_copies {
                menu = menu.separator();
            }
            all(menu, telling).item(act((TaskAction::Delete, "task.delete")))
        });
        let home = self.focus.clone();
        self.menu = Some(Floating::open(at, menu, window, cx, home, |this| {
            this.menu = None;
        }));
        cx.notify();
    }

    /// Opens how often the selected task comes back next to it.
    pub(super) fn choose_repeat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_start(window, cx);
        if self.is_selection_shown()
            && let Some(id) = self.selected
            && !self.refuse_archived(id, window, cx)
        {
            let at = self.beside_selection(window, cx);
            self.open_repeat(id, at, window, cx);
        }
    }

    fn open_repeat_after_menu(
        id: TaskId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The menu that led here first gives the keyboard back.
        cx.defer_in(window, move |_, window, cx| {
            cx.defer_in(window, move |this, window, cx| {
                this.open_repeat(id, at, window, cx);
            });
        });
    }

    fn open_repeat(
        &mut self,
        id: TaskId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.workspace.read(cx).task(id).cloned() else {
            return;
        };
        let is_offered = self.workspace.read(cx).offers(Capability::Repeating);
        if task.status == TaskStatus::Done || !is_offered {
            return;
        }
        let (workspace, view) = (self.workspace.clone(), cx.weak_entity());
        let menu = PopupMenu::build(window, cx, |menu, _, cx| {
            let open = move |days, window: &mut Window, cx: &mut App| {
                // An error means the page closed.
                _ = view.update(cx, |_, cx| {
                    cx.defer_in(window, move |_, window, cx| {
                        cx.defer_in(window, move |this, window, cx| {
                            this.open_weekdays(id, days, at, window, cx);
                        });
                    });
                });
            };
            menus::repeat(menu, &task, &workspace, open, cx)
        });
        let home = self.focus.clone();
        let clear = |this: &mut Self| this.menu = None;
        self.menu = Some(Floating::open(at, menu, window, cx, home, clear));
        cx.notify();
    }

    fn open_weekdays(
        &mut self,
        id: TaskId,
        days: Weekdays,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let set = move |days, cx: &mut App| {
            menus::edit(&workspace, cx, |data| {
                data.set_task_repeat(id, Some(Repeat::On(days)))
            });
        };
        set(days, cx);
        self.calendar = Some(WeekdayPicker::open(
            at,
            days,
            self.focus.clone(),
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |days, _, cx| set(days, cx),
        ));
        cx.notify();
    }

    /// Opens a calendar for one of the dates, where the menu was.
    fn open_calendar(
        &mut self,
        id: TaskId,
        field: DateField,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let dates = data.task(id).map_or_default(Task::dates);
        let days = (data.now(), dates, field);
        let (home, workspace) = (self.focus.clone(), self.workspace.clone());
        self.calendar = Some(Calendar::open(
            at,
            days,
            home,
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                menus::edit(&workspace, cx, |data| data.set_task_dates(id, dates));
            },
        ));
        cx.notify();
    }

    fn open(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        cx.emit(TasksEvent::Open {
            task: id,
            focus: false,
        });
    }

    /// Hands over what the page cannot do itself.
    fn act(&self, id: TaskId, action: TaskAction, window: &mut Window, cx: &mut Context<Self>) {
        // The menu disappears, so a dialog needs a lasting place to return the
        // keyboard to.
        self.focus.focus(window, cx);
        cx.emit(TasksEvent::Act(id, action));
    }

    /// Does something with the selected task, if the keyboard is on it.
    pub(super) fn act_by_key(
        &mut self,
        action: impl FnOnce(&Task, &Workspace) -> TaskAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.take_start(window, cx);
        let data = self.workspace.read(cx);
        let task = self.task_with_keyboard(window);
        match task.and_then(|id| data.task(id)) {
            Some(task) => {
                let event = TasksEvent::Act(task.id, action(task, data));
                cx.emit(event);
            }
            None => cx.propagate(),
        }
    }
}

/// The ways to bring a task to someone else, as far as there may be anyone.
fn telling(task: &Task, data: &Workspace) -> Vec<(TaskAction, &'static str)> {
    let mut ways = vec![(TaskAction::Share, "share.action")];
    if data.can_change_task(task.id) {
        ways.push((TaskAction::AskApproval, "approval.ask"));
        if data.is_private_task(task.id) {
            ways.clear();
        }
    }
    ways.retain(|(way, _)| way.is_offered(data));
    ways
}

/// What a task can have to do with others from here.
fn ties(task: &Task, data: &Workspace) -> Vec<(TaskAction, &'static str)> {
    let mut ties = vec![(TaskAction::Relate, "relation.menu")];
    if data.parent_of(task.id).is_some() {
        ties.push((TaskAction::Leave, "task.leave_whole"));
    } else if data.can_be_part(task.id) {
        ties.push((TaskAction::Join, "task.join_whole"));
    }
    ties.retain(|(tie, _)| tie.is_offered(data));
    ties
}
