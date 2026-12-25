use gpui_kit::{
    AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt,
    component::{ActiveTheme, Icon, IconName, Sizable, h_flex, scroll::ScrollableElement},
    div,
    prelude::FluentBuilder,
    rems, uniform_list,
};
use inupm_domain::{
    Field, Group, Horizon, Priority, Row, Scope, Task, TaskId, TaskStatus, Workspace,
};
use inupm_ui::{
    PersonToken, Reach, StatusGlyph, TokenSize, TypeScale, due_label, exact_list, person_link,
    priority_label, task_status_label, text, text_with,
};

use crate::{
    TasksView, helpers_named,
    labels::{field_mark, field_value_label, group_face, group_key, group_label, repeat_label},
    parts,
    tags::{tag_names, tag_pills},
    view::note_bounds,
};

/// Every row has one height, so any number of them scrolls at the same cost.
const ROW: f32 = 3.375;
/// Below this width a row keeps only what decides the next step. In rem, like
/// the other widths here.
const NARROW: f32 = 46.;
/// From this width on there is room for one tag beside the title, and from
/// [`ROOMY`] on for two.
const TAGGED: f32 = 50.;
const ROOMY: f32 = 53.75;
/// The width of the project column with its gap.
const PROJECT: f32 = 9.75;
/// The width of the column with those who help.
const HELPERS: f32 = 3.25;
/// The width of the column of a field, and with its gap.
const FIELD: f32 = 7.;
const FIELD_ROOM: f32 = FIELD + 0.75;

impl TasksView {
    pub(crate) fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "task-rows",
            self.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
            }),
        )
        .size_full()
        .px_3()
        .pb_6();
        div()
            .size_full()
            .relative()
            .child(exact_list(list, &self.list_scroll))
            .vertical_scrollbar(&self.list_scroll)
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.rows.get(ix) {
            Some(&Row::Heading { group, count }) => {
                let heading = self.render_heading(group, count, cx);
                self.field_names(heading, cx).into_any_element()
            }
            Some(&Row::Task(id)) => self.render_task(id, cx),
            None => div().into_any_element(),
        }
    }

    pub(crate) fn render_heading(
        &self,
        group: Group,
        count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + Styled + ParentElement + FluentBuilder + use<> {
        let theme = cx.theme();
        let data = self.workspace.read(cx);
        let (key, label) = (group_key(group, data), group_label(group, data));
        // Every row already shows its status.
        let face = match group {
            Group::Status(_) | Group::Stage(_) => None,
            _ => group_face(group, data, cx),
        };
        let is_late = group == Group::Due(Horizon::Late);
        let is_folded = self.is_folded(group);
        let ring = theme.ring;
        h_flex()
            .id(("task-group", key))
            .test_support()
            .role(Role::Button)
            .aria_label(format!("{label}, {count}"))
            .aria_expanded(!is_folded)
            .focusable()
            .tab_index(0)
            .w_full()
            .h(rems(ROW))
            .px_3()
            .pt_2()
            .gap_2()
            .rounded(rems(0.75))
            .border_1()
            .border_color(theme.transparent)
            .focus_visible(|style| style.border_color(ring))
            .cursor_pointer()
            .type_row()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(group, cx)))
            .child(
                Icon::new(if is_folded {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                })
                .xsmall()
                .text_color(theme.muted_foreground),
            )
            .children(face)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(is_late, |label| label.text_color(theme.danger))
                    .child(label),
            )
            .child(
                div()
                    .type_meta()
                    .tabular()
                    .text_color(theme.muted_foreground)
                    .child(count.to_string()),
            )
    }

    /// The names of the fields above their columns.
    fn field_names<E: ParentElement + FluentBuilder>(&self, row: E, cx: &Context<Self>) -> E {
        let fields = self.field_columns(cx);
        if fields.is_empty() {
            return row;
        }
        let muted = cx.theme().muted_foreground;
        // As wide as the priority, the steps, the due date, and the people.
        let helpers = if self.has_helpers { HELPERS + 0.75 } else { 0. };
        let rest = 6. + 3.5 + 6.5 + 1.75 + 3. * 0.75 + helpers;
        row.child(div().flex_1())
            .child(
                h_flex()
                    .flex_none()
                    .gap_3()
                    .children(fields.into_iter().map(|field| {
                        div()
                            .flex_none()
                            .w(rems(FIELD))
                            .truncate()
                            .type_meta()
                            .text_color(muted)
                            .child(SharedString::from(&field.name))
                    })),
            )
            .child(div().flex_none().w(rems(rest)))
    }

    /// The fields that have a column here, as many as fit. Only the tasks of
    /// one project have the same ones.
    fn field_columns<'a>(&self, cx: &'a App) -> Vec<&'a Field> {
        let Scope::Project(project) = self.scope else {
            return Vec::new();
        };
        let size = self.list_scroll.0.borrow().last_item_size;
        let Some(width) = size.map(|size| size.item.width) else {
            return Vec::new();
        };
        let helpers = if self.has_helpers { HELPERS } else { 0. };
        let fields = self.workspace.read(cx).fields(project);
        fields
            .filter(|field| field.is_shown)
            .zip(1_u8..)
            .take_while(|(_, count)| {
                let needed = TAGGED + helpers + FIELD_ROOM * f32::from(*count);
                width >= rems(needed).to_pixels(cx.theme().font_size)
            })
            .map(|(field, _)| field)
            .collect()
    }

    /// Whether a row leaves out what is not essential, and how many tags fit.
    fn room(&self, cx: &App) -> (bool, usize) {
        let size = self.list_scroll.0.borrow().last_item_size;
        let is_below = |limit: f32| {
            let limit = rems(limit).to_pixels(cx.theme().font_size);
            size.is_some_and(|size| size.item.width < limit)
        };
        // Only this page names the project of each task, and only the others show
        // faces.
        let columns = if self.scope == Scope::Mine {
            PROJECT
        } else if self.has_helpers {
            HELPERS
        } else {
            0.
        };
        let fields = self.field_columns(cx);
        let columns = columns + fields.iter().map(|_| FIELD_ROOM).sum::<f32>();
        let tags = [TAGGED, ROOMY].into_iter();
        let tags = tags.filter(|width| !is_below(width + columns));
        (is_below(NARROW), tags.count())
    }

    fn render_task(&self, id: TaskId, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let Some(task) = data.task(id) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let is_selected = self.selected == Some(id);
        let label = spoken(task, data);
        let selection = theme.list_active;
        let hover = theme.list_hover;

        h_flex()
            .id(("task", id.0))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(is_selected)
            .relative()
            .w_full()
            .h(rems(ROW))
            .px_3()
            .gap_3()
            .rounded(rems(0.75))
            .cursor_pointer()
            .map(|row| {
                if is_selected {
                    row.bg(selection)
                        .aria_active_descendant()
                        .child(note_bounds(&self.selected_bounds))
                } else {
                    row.hover(|style| style.bg(hover))
                        .children(self.start_ring(id, rems(0.75)))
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
            .child(
                div()
                    .flex_none()
                    .w(rems(3.75))
                    .type_meta()
                    .tabular()
                    .text_color(theme.muted_foreground)
                    .child(SharedString::from(&task.key)),
            )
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
            .map(|row| self.columns(row, task, is_selected, cx))
            .into_any_element()
    }

    /// Everything a row shows after the title.
    fn columns<E: ParentElement + FluentBuilder>(
        &self,
        row: E,
        task: &Task,
        is_selected: bool,
        cx: &Context<Self>,
    ) -> E {
        let data = self.workspace.read(cx);
        let theme = cx.theme();
        let is_mine = self.scope == Scope::Mine;
        let (is_narrow, shown_tags) = self.room(cx);
        let owner = data.member(task.owner);
        let place = data.project(task.project).filter(|_| is_mine);
        let place = place.map(|project| SharedString::from(&project.name));

        row.children(parts::helping(task, data).map(|words| {
            div()
                .flex_none()
                .type_meta()
                .text_color(theme.muted_foreground)
                .child(words)
        }))
        .children(parts::blocked(task, data, shown_tags > 0, cx))
        .children(parts::repeats(task, cx))
        .when(is_narrow, |row| {
            row.children(parts::priority_mark(task.priority, cx))
        })
        .when(!is_narrow, |row| {
            row.children(parts::family(task, data, cx))
                .when(shown_tags > 0, |row| {
                    row.children(tag_pills(&data.tags_on(task), shown_tags, data, cx))
                })
                .children(self.field_columns(cx).into_iter().map(|field| {
                    let value = data.field_value(task, field.id);
                    let mark = value.map(|value| field_mark(field, value, data, cx));
                    // A pill is as wide as its name.
                    cell(FIELD, mark.map(|mark| h_flex().min_w_0().child(mark)))
                }))
                .child(cell(6., parts::priority_mark(task.priority, cx)))
                .child(cell(3.5, parts::progress(task, cx)))
                .children(place.map(|place| {
                    div()
                        .flex_none()
                        .w(rems(9.))
                        .truncate()
                        .type_meta()
                        .text_color(theme.muted_foreground)
                        .child(place)
                }))
        })
        .child(
            h_flex()
                .flex_none()
                // Without room to spare the title matters more than a column.
                .when(!is_narrow, |due| due.w(rems(6.5)))
                .justify_end()
                .child(parts::due(task, data.now(), cx)),
        )
        .when(!is_mine, |row| {
            row.children(owner.map(|owner| {
                let face = PersonToken::new(owner).size(TokenSize::Medium);
                person_link(("owner-face", task.id.0), owner, Reach::Pointer, face, cx)
            }))
            .when(self.has_helpers && !is_narrow, |row| {
                let surface = if is_selected {
                    theme.list_active
                } else {
                    theme.background
                };
                row.child(cell(HELPERS, parts::team(task, data, 2, surface)))
            })
        })
    }
}

/// A fixed column, so values line up from row to row.
fn cell(width: f32, content: Option<impl IntoElement>) -> impl IntoElement {
    div().flex_none().w(rems(width)).children(content)
}

/// Everything a row shows, in the order it is read.
pub(crate) fn spoken(task: &Task, data: &Workspace) -> String {
    let priority =
        (task.priority != Priority::Normal).then(|| priority_label(task.priority).to_string());
    let part = data.parent_of(task.id);
    let tags = data.tags_on(task);
    let parts = data.subtask_progress(task.id);
    let fields = data.shown_fields(task).into_iter();
    let fields = fields
        .map(|(field, value)| format!("{}: {}", field.name, field_value_label(field, value, data)));
    [
        Some(format!("{} {}", task.key, task.title)),
        Some(task_status_label(task, data).to_string()),
        priority,
        due_label(task, data.now()).map(|due| due.to_string()),
        task.repeat().map(|repeat| repeat_label(repeat).to_string()),
        data.member(task.owner).map(|owner| owner.name.to_string()),
        helpers_named(task, data)
            .map(|names| text_with("helper.with", "names", &names).to_string()),
        parts::waits_for(task, data).map(|words| words.to_string()),
        part.map(|whole| text_with("task.part_of", "key", &whole.key).to_string()),
        parts.map(|(done, all)| format!("{} {done}/{all}", text("task.subtasks"))),
        (!tags.is_empty()).then(|| tag_names(&tags, data)),
    ]
    .into_iter()
    .flatten()
    .chain(fields)
    .collect::<Vec<_>>()
    .join(", ")
}
