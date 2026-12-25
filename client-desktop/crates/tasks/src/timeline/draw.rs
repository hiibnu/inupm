//! Drawing the timeline: its controls, the scale, and the rows.

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, DispatchPhase, DragMoveEvent, FontWeight, HitboxBehavior,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels,
    Point, Rems, Role, ScrollEvent, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div, fill, point,
    prelude::FluentBuilder,
    px, rems, size, uniform_list,
};
use inupm_domain::{Row, Scope, TaskId, TaskStatus};
use inupm_ui::{
    PersonToken, StatusGlyph, TokenSize, TypeScale, app_tokens, days_label, exact_list,
    month_label, switch_option, text,
};

use super::{
    TasksView,
    arrows::arrows,
    axis::{Axis, Zoom},
    bar::DraggedEnd,
};
use crate::{
    board::DraggedTask,
    list::spoken,
    menus::midday,
    month::{Scale, reveal_after_drawing},
    view::{Width, note_bounds},
};

/// The height of a row, in rem.
pub const ROW: f32 = 2.75;
/// The months, and the days below them.
const SCALE: f32 = 3.5;

impl TasksView {
    /// The width of the column with the titles.
    fn names_width(&self) -> Rems {
        rems(match self.width {
            Width::Compact => 11.,
            Width::Snug => 15.,
            Width::Medium => 19.,
            Width::Wide | Width::Roomy => 24.,
        })
    }

    pub(crate) fn render_timeline(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rem = window.rem_size();
        let names = self.names_width();
        let axis = self.timeline.axis;
        let page = (axis.width / rem) + names.0;
        let scale = Scale::of_row(&self.month, rem, page);
        let settle = self.settle(window, cx);
        let rows = uniform_list(
            "timeline-rows",
            self.rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|ix| this.render_timeline_row(ix, rem, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .size_full();
        let rows = exact_list(rows, &self.timeline.scroll);
        // Beside the names, over the whole height of the rows.
        let beside = |element: gpui_kit::Div| element.absolute().inset_0().left(names);
        let is_empty = self.rows.is_empty();
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .px_6()
            .pb_5()
            .child(self.render_timeline_bar(cx))
            .child(self.render_undated(scale, settle, cx))
            .child(
                v_flex()
                    .id("timeline")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .rounded(rems(1.))
                    .border_1()
                    .border_color(cx.theme().border)
                    .overflow_hidden()
                    .on_drag_move(
                        cx.listener(|this, event: &DragMoveEvent<DraggedTask>, _, cx| {
                            let (id, at) = (event.drag(cx).id, event.event.position);
                            this.pull(id, None, at, event.bounds.contains(&at), cx);
                        }),
                    )
                    .on_drag_move(
                        cx.listener(|this, event: &DragMoveEvent<DraggedEnd>, _, cx| {
                            let DraggedEnd { id, end } = event.drag(cx).clone();
                            let at = event.event.position;
                            this.pull(id, Some(end), at, event.bounds.contains(&at), cx);
                        }),
                    )
                    .on_drop(cx.listener(|this, dragged: &DraggedTask, _, cx| {
                        this.finish_pull(dragged.id, cx);
                    }))
                    .on_drop(cx.listener(|this, dragged: &DraggedEnd, _, cx| {
                        this.finish_pull(dragged.id, cx);
                    }))
                    .child(self.render_scale(names, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .relative()
                            .child(beside(div()).child(self.render_grid(cx)))
                            .child(beside(div()).child(arrows(cx.entity()).size_full()))
                            .child(rows)
                            .child(beside(div()).child(pan_sideways(cx.weak_entity())))
                            .when(is_empty, |area| {
                                area.child(
                                    div()
                                        .absolute()
                                        .top_4()
                                        .left_4()
                                        .type_row()
                                        .text_color(muted)
                                        .child(text("timeline.none")),
                                )
                            })
                            .vertical_scrollbar(&self.timeline.scroll),
                    ),
            )
            .child(self.follow_drawing(cx))
            .child(reveal_after_drawing(cx.entity().downgrade()))
    }

    /// The days on screen, how closely to look at them, and the way back to
    /// today.
    fn render_timeline_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let axis = &self.timeline.axis;
        let days = axis.days();
        let name = days_label(
            midday(days.start),
            midday(axis.day_at(axis.width - px(1.))),
            true,
        );
        let turn = |id: &'static str, icon, name: &str, forward| {
            Button::new(id)
                .ghost()
                .icon(icon)
                .accessibility_label(text(name))
                .tooltip(text(name))
                .on_click(cx.listener(move |this, _, _, cx| this.turn_days(true, forward, cx)))
        };
        h_flex()
            .flex_none()
            .pt_1p5()
            .pb_3()
            .gap_1()
            .child(turn(
                "timeline-previous",
                AppIcon::ChevronLeft,
                "timeline.earlier",
                false,
            ))
            .child(turn(
                "timeline-next",
                AppIcon::ChevronRight,
                "timeline.later",
                true,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .type_heading()
                    .tabular()
                    .pl_2()
                    // A cut name says nothing, and the months are below.
                    .children((!self.is_compact()).then_some(name)),
            )
            .child(self.render_zoom(cx))
            .child(
                Button::new("timeline-today")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("date.today"))
                    .on_click(cx.listener(|this, _, _, cx| this.show_today(cx))),
            )
    }

    fn render_zoom(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let options = Zoom::ALL.map(|zoom| {
            let (id, label, icon) = match zoom {
                Zoom::Day => ("timeline-by-day", "timeline.day", AppIcon::CalendarDays),
                Zoom::Week => ("timeline-by-week", "calendar.week", AppIcon::CalendarRange),
                Zoom::Month => ("timeline-by-month", "calendar.month", AppIcon::Calendar),
            };
            let choose = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                this.set_zoom(zoom, window, cx);
                this.focus.focus(window, cx);
            });
            let is_chosen = self.timeline.zoom == zoom;
            switch_option(
                id,
                text(label),
                icon,
                is_chosen,
                !self.is_snug(),
                cx,
                choose,
            )
        });
        h_flex()
            .id("timeline-zoom")
            .role(Role::TabList)
            .flex_none()
            .mr_2()
            .p(rems(0.1875))
            .gap(rems(0.1875))
            .rounded(rems(0.8125))
            .bg(cx.theme().tab_bar_segmented)
            .children(options)
    }

    /// The names of the months, and of the days or weeks where they fit.
    fn render_scale(&self, names: Rems, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let axis = self.timeline.axis;
        let months = axis.months();
        // A name needs room before the next one.
        let ends = months.iter().skip(1).map(|(_, x)| *x);
        let ends: Vec<_> = ends.chain([axis.width]).collect();
        let is_far = self.timeline.zoom == Zoom::Month;
        let (whole, short) = (px(130.), px(48.));
        let months = months
            .into_iter()
            .zip(ends)
            .filter_map(|((month, x), end)| {
                let is_short = end - x < whole;
                (end - x >= short).then(|| {
                    div()
                        .absolute()
                        .left(x + px(8.))
                        .top(rems(if is_far { 1.1875 } else { 0.375 }))
                        .type_meta()
                        .font_weight(FontWeight::MEDIUM)
                        .whitespace_nowrap()
                        .child(if is_short {
                            text(&format!("date.month_{}", month.number))
                        } else {
                            month_label(month)
                        })
                })
            });
        let days = self.render_days(axis, cx);
        h_flex()
            .flex_none()
            .h(rems(SCALE))
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_none()
                    .h_full()
                    .w(names)
                    .px_4()
                    .items_end()
                    .pb_2()
                    .border_r_1()
                    .border_color(theme.border)
                    .type_meta()
                    .text_color(theme.muted_foreground)
                    .child(text("nav.tasks")),
            )
            .child(
                div()
                    .id("timeline-days")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .child(note_bounds(&self.timeline.track))
                    .children(months)
                    .children(days),
            )
    }

    /// Every day, or every Monday where the days are narrow. Today stands out.
    fn render_days(&self, axis: Axis, cx: &Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let today = self.workspace.read(cx).now().day();
        let zoom = self.timeline.zoom;
        let is_named = |day: u32| match zoom {
            Zoom::Day => true,
            // Two numbers side by side would touch.
            Zoom::Week => midday(day).weekday() == 0 && day.abs_diff(today) > 1 || day == today,
            Zoom::Month => false,
        };
        let label = |day: u32| {
            let is_today = day == today;
            let moment = midday(day);
            let number = moment.date().1;
            let weekday = moment.weekday();
            h_flex()
                .absolute()
                .bottom(rems(0.375))
                .left(axis.x(day) - px(20.))
                .w(axis.day + px(40.))
                .justify_center()
                .gap_1()
                .type_meta()
                .tabular()
                .text_color(theme.muted_foreground)
                .when(zoom == Zoom::Day, |label| {
                    label.child(text(&format!("date.weekday_{weekday}")))
                })
                .child(
                    h_flex()
                        .justify_center()
                        .min_w(rems(1.375))
                        .h(rems(1.375))
                        .rounded_full()
                        .when(is_today, |mark| {
                            mark.bg(theme.primary)
                                .text_color(theme.primary_foreground)
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .child(number.to_string()),
                )
                .into_any_element()
        };
        axis.days()
            .filter(|day| is_named(*day))
            .map(label)
            .collect()
    }

    /// Weekends, the lines between days, weeks, or months, and today.
    fn render_grid(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (axis, zoom) = (self.timeline.axis, self.timeline.zoom);
        let today = self.workspace.read(cx).now().day();
        let theme = cx.theme();
        let (line, now) = (theme.border.opacity(0.7), theme.link);
        let (rest, edge) = (app_tokens(cx).lane, theme.border);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let mut band = |x: Pixels, width: Pixels, color: Hsla| {
                    let left = x.max(px(0.));
                    let right = (x + width).min(bounds.size.width);
                    if right > left {
                        let origin = bounds.origin + point(left, px(0.));
                        let area = size(right - left, bounds.size.height);
                        window.paint_quad(fill(gpui_kit::Bounds::new(origin, area), color));
                    }
                };
                for day in axis.days() {
                    let moment = midday(day);
                    let x = axis.x(day);
                    if zoom != Zoom::Month && moment.weekday() >= 5 {
                        band(x, axis.day, rest);
                    }
                    let is_edge = match zoom {
                        Zoom::Day => true,
                        Zoom::Week => moment.weekday() == 0,
                        Zoom::Month => moment.date().1 == 1,
                    };
                    if is_edge {
                        band(x, px(1.), line);
                    }
                }
                band(px(0.), px(1.), edge);
                band(axis.x(today) + axis.day / 2. - px(0.75), px(1.5), now);
            },
        )
        .size_full()
    }

    fn render_timeline_row(&self, ix: usize, rem: Pixels, cx: &mut Context<Self>) -> AnyElement {
        match self.rows.get(ix) {
            Some(&Row::Heading { group, count }) => {
                let heading = self.render_heading(group, count, cx);
                heading.h(rems(ROW)).into_any_element()
            }
            Some(&Row::Task(id)) => self.render_timeline_task(id, rem, cx),
            None => div().into_any_element(),
        }
    }

    fn render_timeline_task(&self, id: TaskId, rem: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let Some(task) = data.task(id) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let is_selected = self.selected == Some(id);
        let days = self.days_drawn(task, cx);
        let days = days.map(|days| days_label(midday(*days.start()), midday(*days.end()), true));
        let label = format!("{}, {}", spoken(task, data), days.unwrap_or_default());
        let (selection, hover) = (theme.list_active, theme.list_hover);
        let owner = data.member(task.owner);
        let has_face = self.scope != Scope::Mine && self.width > Width::Compact;
        let owner = owner.filter(|_| has_face && !data.is_private_task(id));
        let names = h_flex()
            .id(("timeline-task", id.0))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(is_selected)
            .relative()
            .flex_none()
            .w(self.names_width())
            .h_full()
            .pl_4()
            .pr_3()
            .gap_2()
            .bg(theme.background)
            .cursor_pointer()
            .map(|names| {
                if is_selected {
                    names
                        .bg(selection)
                        .aria_active_descendant()
                        .child(note_bounds(&self.selected_bounds))
                } else {
                    names
                        .hover(|style| style.bg(hover))
                        .children(self.start_ring(id, rems(0.5)))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| this.click(id, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.open_context_menu(id, event.position, window, cx);
                }),
            )
            .child(StatusGlyph::of(task, data))
            .when(self.width >= Width::Wide, |names| {
                names.child(
                    div()
                        .flex_none()
                        .w(rems(3.75))
                        .type_meta()
                        .tabular()
                        .text_color(theme.muted_foreground)
                        .child(SharedString::from(&task.key)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .type_row()
                    .when(task.status == TaskStatus::Done, |title| {
                        title.text_color(theme.muted_foreground)
                    })
                    .child(SharedString::from(&task.title)),
            )
            .children(owner.map(|owner| PersonToken::new(owner).size(TokenSize::Small)));
        h_flex()
            .w_full()
            .h(rems(ROW))
            .child(names)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .children(self.render_track(task, rem, cx)),
            )
            .into_any_element()
    }

    /// Takes over the width of the page once it is drawn, and then brings the
    /// selected task into view.
    fn follow_drawing(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let track = self.timeline.track.clone();
        let view = cx.weak_entity();
        canvas(
            move |_, window, cx| {
                let width = track.get().unwrap_or_default().size.width;
                let day = |zoom: Zoom| rems(zoom.day()).to_pixels(window.rem_size());
                let next = view.read_with(cx, |view, _| {
                    let axis = &view.timeline.axis;
                    let is_new = axis.width != width || axis.day != day(view.timeline.zoom);
                    (is_new, view.timeline.to_reveal.is_some())
                });
                // An error means the page closed.
                let (is_new, reveals) = next.unwrap_or_default();
                if is_new || reveals {
                    window.on_next_frame(move |window, cx| {
                        _ = view.update(cx, |view, cx| {
                            if is_new {
                                view.fit_axis(width, window, cx);
                            }
                            view.finish_reveal_bar(window, cx);
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0()
    }
}

/// Lets a gesture to the side move the days, which the rows alone would take
/// for one up or down.
fn pan_sideways(view: WeakEntity<TasksView>) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx: &mut App| {
                if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                    return;
                }
                let delta: Point<Pixels> = event.delta.pixel_delta(window.line_height());
                if delta.x.abs() > delta.y.abs() {
                    cx.stop_propagation();
                    // An error means the page closed.
                    _ = view.update(cx, |view, cx| view.pan(-delta.x, cx));
                }
            });
        },
    )
    .size_full()
}

impl TasksView {
    fn pan(&mut self, by: Pixels, cx: &mut Context<Self>) {
        let next = self.timeline.axis.panned(by);
        if next != self.timeline.axis {
            self.timeline.axis = next;
            self.close_floating(cx);
            cx.notify();
        }
    }
}
