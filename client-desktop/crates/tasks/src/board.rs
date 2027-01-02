use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, AppContext, Context, DragMoveEvent, Entity, FontWeight, InteractiveElement,
    IntoElement, ListAlignment, ListOffset, ListState, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Render, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    WeakEntity, Window,
    base::{Presence as MotionPresence, Transition},
    canvas,
    component::{
        ActiveTheme, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div, list, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{
    Filter, Group, Layout, Placement, Sort, TagId, Task, TaskId, TaskStatus, Workspace, grouped,
    select,
};
use inupm_ui::{
    Elevation, PersonToken, Reach, TokenSize, TypeScale, app_tokens, notice, person_link, text,
    text_with, text_with_all, undo_button,
};

use crate::{
    TaskAction, TasksEvent, TasksView,
    labels::{group_face, group_label},
    list::spoken,
    menus, parts,
    tags::{tag_names, tag_pills},
    undo::refuse_archived,
    view::note_bounds,
};

const COLUMN: f32 = 18.5;
/// Between cards, and room for the insertion marker.
const GAP: f32 = 0.75;
/// Dragging this close to an edge scrolls.
const EDGE: Pixels = px(56.);
const SCROLL_STEP: Pixels = px(14.);
const LIKELY_CARD: Pixels = px(150.);
const LOWEST_CARD: Pixels = px(100.);
const SETTLE: Duration = Duration::from_millis(180);

/// Identifies the notification about tags that a drop took off.
struct Untagged;

/// The card dropped last, while it comes to rest.
pub struct Landing {
    task: TaskId,
    /// Tells repeated drops apart.
    turn: usize,
    at: Instant,
}

/// The tasks of one group.
pub struct Column {
    pub group: Group,
    pub tasks: Vec<TaskId>,
    scroll: ListState,
    /// The kit drops estimated heights when it first draws a list.
    is_estimated: bool,
}

impl Column {
    pub fn new(group: Group) -> Self {
        Self {
            group,
            tasks: Vec::new(),
            // One more than the tasks: the space below the last card.
            scroll: ListState::new(1, ListAlignment::Top, px(300.)),
            is_estimated: false,
        }
    }

    pub fn position(&self, id: TaskId) -> Option<usize> {
        self.tasks.iter().position(|other| *other == id)
    }

    /// Takes over the tasks of the group and keeps the scroll position.
    pub fn fill(&mut self, next: Vec<TaskId>) {
        let pairs = || self.tasks.iter().zip(&next);
        let head = pairs().take_while(|(old, new)| old == new).count();
        let shorter = self.tasks.len().min(next.len());
        let tail = self
            .tasks
            .iter()
            .rev()
            .zip(next.iter().rev())
            .take(shorter - head)
            .take_while(|(old, new)| old == new)
            .count();
        self.scroll
            .splice(head..self.tasks.len() - tail, next.len() - tail - head);
        // A card that stays can still change height, for example with a due date.
        self.scroll.remeasure();
        self.tasks = next;
        self.estimate();
    }

    /// Counts cards never drawn with a likely height; the others keep theirs.
    fn estimate(&mut self) {
        self.scroll = self.scroll.clone().with_uniform_item_height(LIKELY_CARD);
        self.is_estimated = self.is_drawn();
    }

    fn is_drawn(&self) -> bool {
        self.scroll.viewport_bounds().size.height > px(0.)
    }

    /// Scrolls no further than needed to show a card.
    fn reveal(&self, slot: usize) {
        if !self.is_drawn() {
            // The first frame is followed by another call.
            return;
        }
        let height = self.scroll.viewport_bounds().size.height;
        let top = self.scroll.logical_scroll_top().item_ix;
        // Estimated heights add up to a wrong place over a long distance.
        let distance = u16::try_from(slot.saturating_sub(top)).unwrap_or(u16::MAX);
        let is_far = LOWEST_CARD * f32::from(distance) > height;
        if is_far {
            self.scroll_to(slot);
        } else {
            self.scroll.scroll_to_reveal_item(slot);
        }
    }

    /// The place in manual order that matches a slot in this column. Cards
    /// hidden by a filter keep their distance to the visible ones.
    fn placement(&self, slot: usize) -> Option<Placement> {
        match self.tasks.get(slot) {
            Some(&next) => Some(Placement::Before(next)),
            None => self.tasks.last().map(|&last| Placement::After(last)),
        }
    }

    pub fn scroll_to(&self, slot: usize) {
        self.scroll_into(slot, px(0.));
    }

    pub fn scroll_into(&self, slot: usize, past: Pixels) {
        self.scroll.scroll_to(ListOffset {
            item_ix: slot.min(self.tasks.len()),
            offset_in_item: past,
        });
    }

    /// The card at the top and how much of it is out of sight. Nothing at the
    /// start.
    pub fn scrolled_to(&self) -> Option<(usize, Pixels)> {
        let top = self.scroll.logical_scroll_top();
        let is_start = top.item_ix == 0 && top.offset_in_item <= px(0.);
        (!is_start).then_some((top.item_ix, top.offset_in_item))
    }

    /// Where a card dropped at this height would go.
    fn slot_at(&self, y: Pixels) -> usize {
        let mut slot = self.scroll.logical_scroll_top().item_ix;
        while slot < self.tasks.len() {
            match self.scroll.bounds_for_item(slot) {
                Some(bounds) if y >= bounds.center().y => slot += 1,
                _ => break,
            }
        }
        slot
    }
}

/// Where the dragged card would land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropSpot {
    pub group: Group,
    pub slot: usize,
}

#[derive(Clone)]
pub struct DraggedTask {
    pub id: TaskId,
    pub workspace: Entity<Workspace>,
}

/// The card under the pointer while dragging.
struct DragPreview(DraggedTask);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.0.workspace.read(cx);
        div()
            .w(rems(COLUMN - 1.5))
            .children(data.task(self.0.id).map(|task| {
                card(task, data, cx)
                    .border_color(cx.theme().ring)
                    .floating(cx)
            }))
    }
}

impl TasksView {
    pub(crate) fn render_board(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let columns: Vec<AnyElement> = (0..self.columns.len())
            .map(|ix| self.render_column(ix, window, cx))
            .collect();
        div()
            .size_full()
            .relative()
            .child(
                h_flex()
                    .id("board")
                    .size_full()
                    .items_start()
                    .overflow_x_scroll()
                    .track_scroll(&self.board_scroll)
                    .px_6()
                    .pb_5()
                    .gap_3()
                    .on_drag_move(
                        cx.listener(|this, event: &DragMoveEvent<DraggedTask>, _, cx| {
                            this.scroll_sideways(event, cx);
                        }),
                    )
                    .children(columns),
            )
            .horizontal_scrollbar(&self.board_scroll)
            .child(settle_after_drawing(cx.entity().downgrade()))
    }

    fn render_column(&self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let column = &self.columns[ix];
        let group = column.group;
        let data = self.workspace.read(cx);
        let (label, face) = (group_label(group, data), group_face(group, data, cx));
        let settle = self.settle(window, cx);
        let theme = cx.theme();
        let is_target = cx.has_active_drag()
            && self.drop_spot.is_some_and(|spot| spot.group == group)
            && !self.is_arranged_by_hand();
        let add = text_with("task.new_in", "status", &label);
        let can_add = self.takes_tasks(cx);
        let cards = list(
            column.scroll.clone(),
            cx.processor(move |this, slot: usize, _, cx| this.render_slot(ix, slot, settle, cx)),
        )
        .size_full();
        v_flex()
            .id(("board-column", ix))
            .test_support()
            .role(Role::Group)
            .aria_label(format!("{label}, {}", column.tasks.len()))
            .flex_none()
            .w(rems(COLUMN))
            .h_full()
            .rounded(rems(1.125))
            .border_1()
            .border_color(if is_target {
                theme.ring
            } else {
                theme.transparent
            })
            .bg(app_tokens(cx).lane)
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedTask>, _, cx| {
                    this.drag_over(ix, event, cx);
                }),
            )
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, window, cx| {
                this.drop_card(dragged.id, ix, window, cx);
            }))
            .child(
                h_flex()
                    .flex_none()
                    .h(rems(3.25))
                    .pl_4()
                    .pr_2()
                    .gap_2()
                    .children(face)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .type_row()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .type_meta()
                            .tabular()
                            .text_color(theme.muted_foreground)
                            .child(column.tasks.len().to_string()),
                    )
                    .children(can_add.then(|| {
                        Button::new(("new-task-in", ix))
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .accessibility_label(add.clone())
                            .tooltip(add)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.create(Some(group), cx)),
                            )
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(cards)
                    .vertical_scrollbar(&column.scroll),
            )
            .into_any_element()
    }

    /// Lets a dropped task come to rest.
    pub(crate) fn land(&mut self, id: TaskId) {
        let turn = self.landed.as_ref().map_or(0, |landing| landing.turn + 1);
        self.landed = Some(Landing {
            task: id,
            turn,
            at: Instant::now(),
        });
    }

    /// Whether this task was dropped last.
    pub(crate) fn has_landed(&self, id: TaskId) -> bool {
        let landed = self.landed.as_ref();
        landed.is_some_and(|landing| landing.task == id)
    }

    /// How far the task dropped last has come to rest, from 0 to 1.
    pub(crate) fn settle(&self, window: &mut Window, cx: &mut App) -> f32 {
        // An older drop has settled, even if the board was hidden since.
        let recent = self.landed.as_ref();
        let Some(landing) = recent.filter(|landing| landing.at.elapsed() < SETTLE * 2) else {
            return 1.;
        };
        let motion = cx.theme().motion_tokens();
        let transition = Transition::new(SETTLE).easing(motion.easing_enter.clone());
        MotionPresence::new(format!("card-landed-{}", landing.turn), true)
            .transition(transition)
            .sample(window, cx)
            .progress
    }

    /// A card with the gap above it, or the space below the last card.
    fn render_slot(
        &self,
        column: usize,
        slot: usize,
        settle: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let Column { group, tasks, .. } = &self.columns[column];
        let is_marked = cx.has_active_drag()
            && self.is_arranged_by_hand()
            && self.drop_spot
                == Some(DropSpot {
                    group: *group,
                    slot,
                });
        let marker = is_marked.then(|| {
            div()
                .absolute()
                .top(rems(if slot == 0 { 0. } else { GAP / 2. - 0.09 }))
                .left_3()
                .right_3()
                .h(rems(0.1875))
                .rounded_full()
                .bg(theme.link)
        });
        let wrapper = div()
            .relative()
            .px_3()
            .pt(rems(if slot == 0 { 0.25 } else { GAP }))
            .children(marker);
        match tasks.get(slot) {
            Some(&id) => wrapper
                .children(self.render_card(id, settle, cx))
                .into_any_element(),
            None => wrapper
                .h(rems(4.))
                .when(tasks.is_empty(), |space| {
                    space.child(
                        div()
                            .px_1()
                            .type_meta()
                            .text_color(theme.muted_foreground)
                            .child(text("task.empty_column")),
                    )
                })
                .into_any_element(),
        }
    }

    fn render_card(
        &self,
        id: TaskId,
        settle: f32,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        let task = data.task(id)?;
        let theme = cx.theme();
        let is_selected = self.selected == Some(id);
        let label = spoken(task, data);
        let can_move = data.can_change_task(id);
        let progress = if self.has_landed(id) { settle } else { 1. };
        let dragged = DraggedTask {
            id,
            workspace: self.workspace.clone(),
        };
        let is_dragged = cx.has_active_drag() && self.dragging == Some(id);
        let hover = theme.muted_foreground.opacity(0.45);
        Some(
            card(task, data, cx)
                .id(("card", id.0))
                .test_support()
                .role(Role::ListBoxOption)
                .aria_label(label)
                .aria_selected(is_selected)
                .raised(cx)
                .cursor_pointer()
                .map(|card| {
                    if is_selected {
                        card.border_color(theme.ring)
                            .aria_active_descendant()
                            .child(note_bounds(&self.selected_bounds))
                    } else {
                        card.hover(|style| style.border_color(hover))
                            .children(self.start_ring(id, rems(0.875)))
                    }
                })
                .top(rems(0.375 * (1. - progress)))
                .opacity(if is_dragged {
                    0.4
                } else {
                    0.5 + 0.5 * progress
                })
                .on_click(cx.listener(move |this, _, window, cx| this.click(id, window, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.open_context_menu(id, event.position, window, cx);
                    }),
                )
                .when(can_move, |card| {
                    card.on_drag(dragged, |dragged, _, _, cx| {
                        let dragged = dragged.clone();
                        cx.new(|_| DragPreview(dragged))
                    })
                }),
        )
    }

    fn drag_over(&mut self, ix: usize, event: &DragMoveEvent<DraggedTask>, cx: &mut Context<Self>) {
        self.dragging = Some(event.drag(cx).id);
        let pointer = event.event.position;
        let column = &self.columns[ix];
        let spot = if event.bounds.contains(&pointer) {
            let area = column.scroll.viewport_bounds();
            if pointer.y < area.top() + EDGE {
                column.scroll.scroll_by(-SCROLL_STEP);
            } else if pointer.y > area.bottom() - EDGE {
                column.scroll.scroll_by(SCROLL_STEP);
            }
            Some(DropSpot {
                group: column.group,
                slot: column.slot_at(pointer.y),
            })
        } else if self
            .drop_spot
            .is_some_and(|spot| spot.group == column.group)
        {
            None
        } else {
            return;
        };
        if self.drop_spot != spot {
            self.drop_spot = spot;
            cx.notify();
        }
    }

    fn scroll_sideways(&mut self, event: &DragMoveEvent<DraggedTask>, cx: &mut Context<Self>) {
        let x = event.event.position.x;
        let step = if x < event.bounds.left() + EDGE {
            SCROLL_STEP
        } else if x > event.bounds.right() - EDGE {
            -SCROLL_STEP
        } else {
            return;
        };
        let furthest = -self.board_scroll.max_offset().x;
        let offset = self.board_scroll.offset();
        let next = (offset.x + step).clamp(furthest.min(px(0.)), px(0.));
        if next != offset.x {
            self.board_scroll.set_offset(point(next, offset.y));
            cx.notify();
        }
    }

    fn drop_card(
        &mut self,
        id: TaskId,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.drop_spot.take();
        self.dragging = None;
        if self.selected != Some(id) {
            self.selected = Some(id);
            cx.emit(TasksEvent::Selected(id));
        }
        cx.notify();
        let Some(column) = self.columns.get(column) else {
            return;
        };
        let slot = target.map_or(column.tasks.len(), |target| target.slot);
        let current = column.position(id);
        if current.is_some_and(|ix| slot == ix || slot == ix + 1) {
            return;
        }
        let (group, to) = (column.group, column.placement(slot));
        self.land(id);
        self.place(id, group, to, window, cx);
        self.reveal_card(id);
    }

    /// Other sort orders decide the position themselves, so only the property
    /// of the group changes and the arrangement by hand is left alone. Without
    /// a visible card to go by, the card goes first in its new column.
    fn place(
        &mut self,
        id: TaskId,
        group: Group,
        to: Option<Placement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        if let Group::Owner(owner) = group
            && data.is_private_task(id)
            && data.task(id).is_some_and(|task| task.owner != owner)
        {
            // This explains why nobody else can have it.
            cx.emit(TasksEvent::Act(id, TaskAction::Helpers));
            return;
        }
        if let Group::Owner(owner) = group
            && !data.can_work_on(id, owner)
            && let Some(name) = data.member(owner).map(|it| SharedString::from(&it.name))
        {
            let sorry = notice(move || text_with("project.not_seen_by", "name", &name));
            window.push_notification(sorry.autohide(true), cx);
            return;
        }
        let tags = data.task(id).map_or_default(|task| data.tags_on(task));
        let by_hand = self.is_arranged_by_hand();
        let (scope, grouping) = (self.scope, self.grouping());
        self.update_task(cx, |data| {
            if !by_hand {
                return data.put_in_group(id, group);
            }
            let to = to.unwrap_or_else(|| {
                let project = data.task(id).map(|task| task.project);
                let mut others = select(data, scope, &Filter::default(), Sort::Manual);
                others.retain(|task| Some(task.project) == project);
                let mut columns = grouped(data, &others, scope, grouping).into_iter();
                let column = columns.find(|(other, _)| *other == group);
                let first = column.and_then(|(_, tasks)| tasks.first().copied());
                first.map_or(Placement::Last, Placement::Before)
            });
            data.move_task(id, group, to)
        });
        if matches!(group, Group::Tag(_)) {
            self.offer_tags(id, tags, window, cx);
        }
        self.arrange(cx);
    }

    /// A drop that took tags off can be taken back.
    fn offer_tags(
        &self,
        id: TaskId,
        before: Vec<TagId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let Some(task) = data.task(id) else {
            return;
        };
        let now = data.tags_on(task);
        let lost = before.iter().copied().filter(|tag| !now.contains(tag));
        let lost: Vec<_> = lost.collect();
        if lost.is_empty() {
            return;
        }
        let words = text_with_all(
            "tag.taken_off",
            &[("names", &tag_names(&lost, data)), ("key", &task.key)],
        );
        let workspace = self.workspace.clone();
        let undo = notice(move || words.clone())
            .id1::<Untagged>(("untagged", id.0))
            .action(undo_button("undo-untag", move |window, cx| {
                if refuse_archived(&workspace, &[id], window, cx) {
                    return;
                }
                menus::edit(&workspace, cx, |data| data.undo_tagging(id, &before, &now));
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    pub(crate) fn cancel_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.stop_active_drag(window) {
            self.drop_spot = None;
            self.dragging = None;
            self.month.end_drag();
            self.timeline.end_drag();
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    /// Moves the selected card one place down or up, or a week where the days
    /// are drawn.
    pub(crate) fn nudge(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.layout() {
            Layout::Calendar => return self.postpone(if forward { 7 } else { -7 }, cx),
            Layout::Timeline => return self.move_bar(if forward { 7 } else { -7 }, cx),
            _ => {}
        }
        if !self.is_arranged_by_hand() {
            return;
        }
        let Some((column, ix)) = self.board_selection() else {
            return;
        };
        let Column { group, tasks, .. } = &self.columns[column];
        let (id, group) = (tasks[ix], *group);
        let to = if forward {
            tasks.get(ix + 1).copied().map(Placement::After)
        } else {
            let previous = ix.checked_sub(1).map(|ix| tasks[ix]);
            previous.map(Placement::Before)
        };
        if to.is_none() {
            return;
        }
        self.place(id, group, to, window, cx);
        self.select(id, cx);
    }

    /// Moves the selected card to the next or previous column, at the top, or a
    /// day where the days are drawn.
    pub(crate) fn shift(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.layout() {
            Layout::Calendar => return self.postpone(if forward { 1 } else { -1 }, cx),
            Layout::Timeline => return self.move_bar(if forward { 1 } else { -1 }, cx),
            _ => {}
        }
        let Some((column, ix)) = self.board_selection() else {
            return;
        };
        let next = if forward {
            column + 1
        } else {
            column.wrapping_sub(1)
        };
        let Some(target) = self.columns.get(next) else {
            return;
        };
        let id = self.columns[column].tasks[ix];
        let (group, to) = (target.group, target.placement(0));
        self.place(id, group, to, window, cx);
        self.select(id, cx);
    }

    /// Brings a card into view, and again once the cards around it have been
    /// measured.
    pub(crate) fn reveal_card(&mut self, id: TaskId) {
        self.to_reveal = Some(id);
        self.scroll_to_card(id);
    }

    /// Whether a drawn board still has to correct its scroll positions.
    fn is_unsettled(&self) -> bool {
        let mut columns = self.columns.iter();
        self.to_reveal.is_some() || columns.any(|column| column.is_drawn() && !column.is_estimated)
    }

    fn settle_scroll(&mut self, cx: &mut Context<Self>) {
        for column in &mut self.columns {
            column.estimate();
        }
        if let Some(id) = self.to_reveal.take() {
            self.scroll_to_card(id);
        }
        cx.notify();
    }

    fn scroll_to_card(&self, id: TaskId) {
        let found = self
            .columns
            .iter()
            .enumerate()
            .find_map(|(ix, column)| Some((ix, column.position(id)?)));
        if let Some((column, slot)) = found {
            self.board_scroll.scroll_to_item(column);
            self.columns[column].reveal(slot);
        }
    }
}

/// Asks for one more frame when drawing the board has revealed real heights
/// that the scroll positions did not take into account.
fn settle_after_drawing(view: WeakEntity<TasksView>) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            // An error means the page closed.
            if view
                .read_with(cx, |view, _| view.is_unsettled())
                .unwrap_or(false)
            {
                window.on_next_frame(move |_, cx| {
                    _ = view.update(cx, TasksView::settle_scroll);
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0()
}

/// What a card looks like, at rest and while dragged.
fn card(task: &Task, workspace: &Workspace, cx: &App) -> gpui_kit::Div {
    let theme = cx.theme();
    let is_done = task.status == TaskStatus::Done;
    v_flex()
        .relative()
        .p_4()
        .gap_3()
        .rounded(rems(1.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .type_meta()
                        .tabular()
                        .text_color(theme.muted_foreground)
                        .child(SharedString::from(&task.key)),
                )
                .children(parts::family(task, workspace, cx))
                .children(parts::blocked(task, workspace, true, cx))
                .children(parts::repeats(task, cx))
                .child(div().flex_1())
                .children(parts::priority_mark(task.priority, cx)),
        )
        .child(
            div()
                .type_row()
                .font_weight(FontWeight::MEDIUM)
                .line_clamp(3)
                .text_ellipsis()
                .when(is_done, |title| title.text_color(theme.muted_foreground))
                .child(SharedString::from(&task.title)),
        )
        .children(tag_pills(&workspace.tags_on(task), 3, workspace, cx).map(Styled::flex_wrap))
        .children(parts::field_lines(task, workspace, cx))
        .child(
            h_flex()
                .min_h(rems(1.75))
                .gap_3()
                .child(parts::due(task, workspace.now(), cx))
                .children(parts::progress(task, cx))
                .child(div().flex_1())
                .children(workspace.member(task.owner).map(|owner| {
                    let face = PersonToken::new(owner).size(TokenSize::Medium);
                    person_link(("card-face", task.id.0), owner, Reach::Pointer, face, cx)
                }))
                .children(parts::team(task, workspace, 3, theme.popover)),
        )
}
