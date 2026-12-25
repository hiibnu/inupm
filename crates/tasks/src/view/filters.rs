//! The menu that narrows a page down, and what is chosen in it.

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{
    DueFilter, Field, FieldId, FieldKind, FieldTest, FieldValue, Filter, Priority, Scope,
    StatusFilter, TagId, TaskStatus, Workspace,
};
use inupm_ui::{TypeScale, days_label, priority_label, text, text_with};

use super::{TasksView, Width};
use crate::{
    labels::{due_filter_label, field_test_label, status_filter_label},
    menus::{self, Choices, midday},
};

/// One thing that can be narrowed down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Facet {
    Status,
    Priority,
    Due,
    Owner,
    Tag,
    /// Only once the overview asked for it.
    Finished,
    Field(FieldId),
}

/// A choice for a facet: what it does to the filter, and its name.
type Choice = (Filter, SharedString);

impl TasksView {
    pub(super) fn tag_choices(&self, cx: &App) -> Choices<Option<TagId>> {
        let data = self.workspace.read(cx);
        let mut choices: Choices<Option<TagId>> = vec![(None, text("tag.all"))];
        choices.extend(self.tags.iter().filter_map(|id| {
            let tag = data.tag(*id)?;
            Some((Some(tag.id), SharedString::from(&tag.name)))
        }));
        // The last task with it may have lost it since.
        let current = self.setup.filter.tag;
        if let Some(tag) = current.and_then(|id| data.tag(id))
            && !self.tags.contains(&tag.id)
        {
            choices.push((current, (&tag.name).into()));
        }
        choices
    }

    /// Whether a person and a tag have buttons of their own.
    fn has_quick_filters(&self) -> bool {
        self.width >= Width::Wide && self.scope != Scope::Mine
    }

    /// What the menu offers here, in its order.
    fn facets(&self, data: &Workspace) -> Vec<Facet> {
        let mut facets = vec![Facet::Status, Facet::Priority, Facet::Due];
        if !self.has_quick_filters() {
            let is_shared = match self.scope {
                Scope::Mine => false,
                Scope::Project(id) => !data.is_private(id),
                Scope::Channel(_) => true,
            };
            facets.extend(is_shared.then_some(Facet::Owner));
            let has_tags = !self.tags.is_empty() || self.setup.filter.tag.is_some();
            facets.extend(has_tags.then_some(Facet::Tag));
        }
        facets.extend(self.setup.filter.finished.map(|_| Facet::Finished));
        if let Scope::Project(project) = self.scope {
            facets.extend(data.fields(project).map(|field| Facet::Field(field.id)));
        }
        facets
    }

    /// The name of a facet with what is chosen for it, if anything.
    fn chosen(&self, facet: Facet, data: &Workspace) -> (SharedString, Option<SharedString>) {
        let filter = &self.setup.filter;
        match facet {
            Facet::Status => (
                text("task.status"),
                filter.status.map(|it| status_filter_label(it, data)),
            ),
            Facet::Priority => (text("task.priority"), filter.priority.map(priority_label)),
            Facet::Due => (text("task.due"), filter.due.map(due_filter_label)),
            Facet::Owner => {
                let owner = filter.owner.and_then(|id| data.member(id));
                (text("task.owner"), owner.map(|owner| (&owner.name).into()))
            }
            Facet::Tag => {
                let tag = filter.tag.and_then(|id| data.tag(id));
                (text("tag.title"), tag.map(|tag| (&tag.name).into()))
            }
            Facet::Finished => {
                let week = filter.finished.map(week_label);
                (text("status.done"), week)
            }
            Facet::Field(id) => match data.field(id) {
                Some(field) => (
                    (&field.name).into(),
                    filter
                        .field(id)
                        .map(|test| field_test_label(field, test, data)),
                ),
                None => (SharedString::default(), None),
            },
        }
    }

    /// Every choice for a facet, the one that lets everything through first.
    fn options(&self, facet: Facet, data: &Workspace, cx: &App) -> Vec<Choice> {
        let with = |change: &dyn Fn(&mut Filter)| {
            let mut filter = self.setup.filter.clone();
            change(&mut filter);
            filter
        };
        match facet {
            Facet::Status => {
                let stages = match self.scope {
                    Scope::Mine | Scope::Channel(_) => {
                        TaskStatus::ALL.map(StatusFilter::Kind).to_vec()
                    }
                    Scope::Project(project) => {
                        let stages = data.stages(project);
                        stages.map(|it| StatusFilter::Stage(it.id)).collect()
                    }
                };
                let choices = [None, Some(StatusFilter::Open)].into_iter();
                // Only the overview leads there, so it is offered only there.
                let unblocked = Some(StatusFilter::Unblocked);
                let is_unblocked = self.setup.filter.status == unblocked;
                let choices = choices
                    .chain(is_unblocked.then_some(unblocked))
                    .chain(stages.into_iter().map(Some));
                choices
                    .map(|status| {
                        let name = status.map(|it| status_filter_label(it, data));
                        let name = name.unwrap_or_else(|| text("filter.any_status"));
                        (with(&|filter| filter.status = status), name)
                    })
                    .collect()
            }
            Facet::Priority => {
                let choices = [None].into_iter().chain(Priority::ALL.map(Some));
                choices
                    .map(|priority| {
                        let name = priority.map(priority_label);
                        let name = name.unwrap_or_else(|| text("filter.any_priority"));
                        (with(&|filter| filter.priority = priority), name)
                    })
                    .collect()
            }
            Facet::Due => {
                let choices = [None].into_iter().chain(DueFilter::ALL.map(Some));
                choices
                    .map(|due| {
                        let name = due.map(due_filter_label);
                        let name = name.unwrap_or_else(|| text("filter.any_due"));
                        (with(&|filter| filter.due = due), name)
                    })
                    .collect()
            }
            Facet::Owner => {
                let everyone = [(None, text("task.everyone"))].into_iter();
                let people = menus::people(data).into_iter();
                let people = people.map(|(id, name)| (Some(id), name));
                everyone
                    .chain(people)
                    .map(|(owner, name)| (with(&|filter| filter.owner = owner), name))
                    .collect()
            }
            Facet::Tag => {
                let tags = self.tag_choices(cx).into_iter();
                tags.map(|(tag, name)| (with(&|filter| filter.tag = tag), name))
                    .collect()
            }
            Facet::Finished => [None, self.setup.filter.finished]
                .into_iter()
                .map(|week| {
                    let name = week.map_or_else(|| text("filter.any"), week_label);
                    (with(&|filter| filter.finished = week), name)
                })
                .collect(),
            Facet::Field(id) => {
                let Some(field) = data.field(id) else {
                    return Vec::new();
                };
                let tests = field_tests(field, data).into_iter().map(Some);
                [None]
                    .into_iter()
                    .chain(tests)
                    .map(|test| {
                        let name = match &test {
                            Some(test) => field_test_label(field, test, data),
                            None => text("filter.any"),
                        };
                        (with(&|filter| filter.set_field(id, test.clone())), name)
                    })
                    .collect()
            }
        }
    }

    pub(super) fn render_filter(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let facets = self.facets(data);
        let count = facets
            .iter()
            .filter(|facet| self.chosen(**facet, data).1.is_some())
            .count();
        let label = if count == 0 {
            text("filter.title")
        } else {
            text_with("filter.chosen", "count", &count.to_string())
        };
        let muted = cx.theme().muted_foreground;
        let has_words = !self.is_compact();
        let view = cx.entity().downgrade();
        Button::new("task-filter")
            .ghost()
            .large()
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(
                h_flex()
                    .gap_2()
                    .type_row()
                    .child(Icon::new(AppIcon::ListFilter).small().text_color(muted))
                    .when(has_words, |button| button.child(text("filter.title")))
                    .when(count > 0, |button| button.child(count_mark(count, cx)))
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .dropdown_menu(move |menu, window, cx| {
                // An error means the page closed.
                let entries = view.read_with(cx, |view, cx| {
                    let data = view.workspace.read(cx);
                    let facets = view.facets(data).into_iter();
                    let entries = facets.map(|facet| {
                        let (name, value) = view.chosen(facet, data);
                        (facet, name, value, view.options(facet, data, cx))
                    });
                    (entries.collect::<Vec<_>>(), view.setup.filter.clone())
                });
                let Ok((entries, current)) = entries else {
                    return menu;
                };
                let mut menu = menu;
                let mut has_fields = false;
                for (facet, name, value, options) in entries {
                    if matches!(facet, Facet::Field(_)) && !has_fields {
                        has_fields = true;
                        menu = menu.separator();
                    }
                    let label = value
                        .map_or_else(|| name.clone(), |value| format!("{name}: {value}").into());
                    let (view, current) = (view.clone(), current.clone());
                    menu = menu.submenu(label, window, cx, move |menu, _, _| {
                        offer(menu, &options, &current, &view)
                    });
                }
                menu
            })
    }

    /// What is chosen in the menu, each with a way to drop it. Nothing while
    /// everything is let through.
    pub(super) fn render_chips(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        let chips: Vec<AnyElement> = self
            .facets(data)
            .into_iter()
            .zip(0_usize..)
            .filter_map(|(facet, ix)| {
                let (name, value) = self.chosen(facet, data);
                Some(Self::render_filter_chip(ix, facet, &name, &value?, cx))
            })
            .collect();
        if chips.is_empty() {
            return None;
        }
        Some(
            h_flex()
                .id("filter-chips")
                .test_support()
                .flex_none()
                .flex_wrap()
                .px_6()
                .pb_4()
                .gap_2()
                .children(chips)
                .child(
                    Button::new("clear-filters")
                        .ghost()
                        .h(rems(2.))
                        .text_color(cx.theme().muted_foreground)
                        .label(text("filter.clear"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_filter(window, cx);
                            this.focus.focus(window, cx);
                        })),
                ),
        )
    }

    fn render_filter_chip(
        ix: usize,
        facet: Facet,
        name: &SharedString,
        value: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let label = text_with("filter.remove", "name", &format!("{name}: {value}"));
        Button::new(("filter-chip", ix))
            .ghost()
            .h(rems(2.))
            .px_3()
            .rounded(px(16.))
            .bg(theme.muted)
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(
                h_flex()
                    .gap_1p5()
                    .type_meta()
                    .child(
                        div()
                            .max_w(rems(8.))
                            .truncate()
                            .text_color(muted)
                            .child(name.clone()),
                    )
                    .child(div().max_w(rems(10.)).truncate().child(value.clone()))
                    .child(Icon::new(IconName::Close).xsmall().text_color(muted)),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let filter = &mut this.setup.filter;
                match facet {
                    Facet::Status => filter.status = None,
                    Facet::Priority => filter.priority = None,
                    Facet::Due => filter.due = None,
                    Facet::Owner => filter.owner = None,
                    Facet::Tag => filter.tag = None,
                    Facet::Finished => filter.finished = None,
                    Facet::Field(id) => filter.set_field(id, None),
                }
                // The button is gone, so the keyboard goes on from the tasks.
                this.focus.focus(window, cx);
                this.arrange(cx);
            }))
            .into_any_element()
    }
}

/// The days from a Monday to the Sunday after it.
fn week_label(monday: u32) -> SharedString {
    days_label(midday(monday), midday(monday + 6), true)
}

/// What a field can be asked for.
fn field_tests(field: &Field, data: &Workspace) -> Vec<FieldTest> {
    let is = |value| FieldTest::Is(value);
    match field.kind {
        FieldKind::Checkbox => vec![is(FieldValue::Checked), FieldTest::Empty],
        FieldKind::Choice => {
            let options = field.options().map(|it| is(FieldValue::Choice(it.id)));
            options.chain([FieldTest::Empty]).collect()
        }
        FieldKind::Person => {
            let people = data.members().iter();
            let people = people.map(|member| is(FieldValue::Person(member.id)));
            people.chain([FieldTest::Empty]).collect()
        }
        FieldKind::Text | FieldKind::Number | FieldKind::Date => {
            vec![FieldTest::Filled, FieldTest::Empty]
        }
    }
}

fn offer(
    menu: PopupMenu,
    options: &[Choice],
    current: &Filter,
    view: &WeakEntity<TasksView>,
) -> PopupMenu {
    let menu = menu.max_h(px(320.)).scrollable(true);
    options.iter().fold(menu, |menu, (filter, name)| {
        let (view, filter) = (view.clone(), filter.clone());
        menu.item(
            PopupMenuItem::new(name.clone())
                .checked(filter == *current)
                .on_click(move |_, _: &mut Window, cx: &mut App| {
                    let filter = filter.clone();
                    // An error means the page closed.
                    _ = view.update(cx, |view, cx| {
                        view.setup.filter = filter;
                        view.arrange(cx);
                    });
                }),
        )
    })
}

/// How many filters are chosen, for whoever does not see them all.
fn count_mark(count: usize, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .justify_center()
        .min_w(rems(1.25))
        .h(rems(1.25))
        .px_1()
        .rounded_full()
        .bg(theme.list_active)
        .type_meta()
        .tabular()
        .child(count.to_string())
}
