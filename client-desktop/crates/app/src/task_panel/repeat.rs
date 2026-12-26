//! How often a task comes back, in its panel.

use gpui_kit::{
    AnyElement, App, Context, FocusHandle, IntoElement, ParentElement, SharedString, Styled,
    Window,
    assets::IconName as AppIcon,
    component::{
        Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::PopupMenu,
    },
    point, px, rems,
};
use inupm_domain::{Capability, Repeat, Task, TaskStatus, Weekdays, Workspace};
use inupm_tasks::{
    WeekdayPicker,
    menus::{self, Floating, Property},
    note_bounds, repeat_label,
};
use inupm_ui::{text, text_with};

use super::{TaskPanel, properties::property};

impl TaskPanel {
    /// The rhythm once there is one, or the task that took over when this one
    /// was finished.
    pub(super) fn render_repeat(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let button = |id: &'static str, label: SharedString| {
            Button::new(id)
                .ghost()
                .h_8()
                .max_w_full()
                .px(rems(0.625))
                .ml(rems(-0.625))
                .rounded(px(16.))
                .accessibility_label(format!("{}: {label}", text("repeat.title")))
        };
        if let Some(next) = data.next_of(task.id) {
            let (shell, id) = (self.shell.clone(), next.id);
            let label = text_with("repeat.goes_on", "key", &next.key);
            let button = button("go-to-next", label.clone())
                .label(label)
                .on_click(move |_, window, cx| Self::visit(&shell, id, window, cx));
            let value = h_flex().child(button);
            return Some(property(AppIcon::Repeat, "repeat.title", value, cx).into_any_element());
        }
        let label = repeat_label(task.repeat()?);
        if self.is_fixed(cx) {
            return Some(property(AppIcon::Repeat, "repeat.title", label, cx).into_any_element());
        }
        let button = button("task-repeat", label.clone())
            .track_focus(&self.repeat_focus)
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .child(gpui_kit::div().min_w_0().truncate().child(label))
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .tooltip(text("shortcuts.change_repeat"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_repeat(this.repeat_focus.clone(), window, cx);
            }));
        let value = h_flex()
            .relative()
            .child(note_bounds(&self.repeat_spot))
            .child(button);
        Some(property(AppIcon::Repeat, "repeat.title", value, cx).into_any_element())
    }

    pub(super) fn open_repeat_after_menu(
        home: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The menu that led here first gives the keyboard back.
        cx.defer_in(window, move |_, window, cx| {
            cx.defer_in(window, move |this, window, cx| {
                this.open_repeat(home, window, cx);
            });
        });
    }

    /// Below its own button, once there is one.
    fn repeat_place(&self, cx: &App) -> Option<gpui_kit::Point<gpui_kit::Pixels>> {
        let task = self.workspace.read(cx).task(self.task)?;
        let due = &self.spots[Property::Due as usize];
        let own = task.repeat().and_then(|_| self.repeat_spot.get());
        let button = own.or_else(|| due.get())?;
        Some(button.bottom_left() + point(px(0.), px(4.)))
    }

    pub(super) fn open_repeat(
        &mut self,
        home: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = self.workspace.read(cx).task(self.task).cloned();
        let (Some(task), Some(at)) = (task, self.repeat_place(cx)) else {
            return;
        };
        if self.refuse_archived(window, cx)
            || !self.workspace.read(cx).offers(Capability::TaskDetails)
        {
            return;
        }
        // Finished work does not come back.
        if task.status == TaskStatus::Done {
            return;
        }
        let (workspace, panel) = (self.workspace.clone(), cx.weak_entity());
        let back = home.clone();
        let menu = PopupMenu::build(window, cx, |menu, _, cx| {
            let open = move |days, window: &mut Window, cx: &mut App| {
                let home = home.clone();
                // An error means the panel closed.
                _ = panel.update(cx, |_, cx| {
                    cx.defer_in(window, move |_, window, cx| {
                        cx.defer_in(window, move |this, window, cx| {
                            this.open_weekdays(days, home, window, cx);
                        });
                    });
                });
            };
            menus::repeat(menu, &task, &workspace, open, cx)
        });
        let clear = |this: &mut Self| this.menu = None;
        self.menu = Some(Floating::open(at, menu, window, cx, back, clear));
        cx.notify();
    }

    fn open_weekdays(
        &mut self,
        days: Weekdays,
        home: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.repeat_place(cx) else {
            return;
        };
        let (id, workspace) = (self.task, self.workspace.clone());
        let set = move |days, cx: &mut App| {
            menus::edit(&workspace, cx, |data| {
                data.set_task_repeat(id, Some(Repeat::On(days)))
            });
        };
        set(days, cx);
        let clear = |this: &mut Self| this.calendar = None;
        let pick = move |days, _: &mut Window, cx: &mut App| set(days, cx);
        self.calendar = Some(WeekdayPicker::open(at, days, home, window, cx, clear, pick));
        cx.notify();
    }
}
