//! The top of a page of tasks: its name, its layouts, and its filters.

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Rems, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Filter, Grouping, Layout, MemberId, Permission, ProjectId, Scope, Sort, TaskStatus, select,
};
use inupm_ui::{
    IconTile, TypeScale, app_tokens, filter_button, side_tab, side_tabs, soft_input, switch_option,
    text, text_count, text_with,
};

use super::{ProjectTab, TasksEvent, TasksView, Width};
use crate::{
    labels::{grouping_label, sort_label},
    menus,
};

/// The width of the value of a choice.
const VALUE: Rems = rems(8.);
/// The same on a snug page.
const SHORT_VALUE: Rems = rems(7.);

/// The id, name, and icon of a layout.
type LayoutChoice = (&'static str, &'static str, AppIcon, Layout);

const LAYOUTS: [LayoutChoice; 5] = [
    (
        "layout-overview",
        "overview.title",
        AppIcon::LayoutDashboard,
        Layout::Overview,
    ),
    ("layout-list", "task.list", AppIcon::Rows3, Layout::List),
    (
        "layout-board",
        "task.board",
        AppIcon::Columns3,
        Layout::Board,
    ),
    (
        "layout-calendar",
        "task.calendar",
        AppIcon::CalendarDays,
        Layout::Calendar,
    ),
    (
        "layout-timeline",
        "task.timeline",
        AppIcon::ChartGantt,
        Layout::Timeline,
    ),
];

impl TasksView {
    pub(super) fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let is_private = matches!(self.scope, Scope::Project(project) if data.is_private(project));
        let is_restricted = matches!(self.scope, Scope::Project(id)
            if data.project(id).is_some_and(|project| project.is_restricted));
        let (title, icon, tint) = match self.scope {
            // The name of a channel stands above the page.
            Scope::Mine | Scope::Channel(_) => (
                text("nav.my_tasks"),
                AppIcon::ListTodo,
                app_tokens(cx).pastel(1),
            ),
            Scope::Project(id) => (
                data.project(id)
                    .map_or_default(|project| (&project.name).into()),
                if is_private || is_restricted {
                    AppIcon::Lock
                } else {
                    AppIcon::FolderKanban
                },
                app_tokens(cx).pastel(id.0 + 1),
            ),
        };
        let open = select(data, self.scope, &Filter::default(), Sort::Manual)
            .iter()
            .filter(|task| task.status != TaskStatus::Done)
            .count();
        let mut count = text_count("task.one_open", "task.open_count", open as u64);
        if is_private {
            count = format!("{count} · {}", text("private.page")).into();
        }
        if is_restricted {
            count = format!("{count} · {}", text("project.members_only")).into();
        }
        if !self.takes_tasks(cx) && self.archived(cx).is_none() {
            count = format!("{count} · {}", text("project.read_only")).into();
        }
        let is_overview = self.layout() == Layout::Overview;
        let below = self.view_below_title(cx).filter(|_| !is_overview);
        let below = below.unwrap_or(count);
        let has_tasks = self.page.is_none();
        let can_create = has_tasks && self.takes_tasks(cx);
        let views = (has_tasks && !is_overview).then(|| self.render_views(cx).into_any_element());
        let set_up = self.render_set_up(cx);
        let layouts = has_tasks.then(|| {
            if self.is_snug() {
                self.render_layout_menu(cx).into_any_element()
            } else {
                self.render_layouts(cx).into_any_element()
            }
        });
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        h_flex()
            .flex_none()
            .h(rems(4.75))
            .px_6()
            .gap_3()
            .child(IconTile::new(Icon::new(icon), tint, 2.75))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().min_w_0().type_heading().truncate().child(title))
                            .children(views),
                    )
                    .child(match self.scope {
                        Scope::Project(project) => {
                            self.render_sides(project, below, cx).into_any_element()
                        }
                        _ => div()
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(muted)
                            .child(below)
                            .into_any_element(),
                    }),
            )
            .children(layouts)
            .children(set_up)
            .when(can_create, |header| header.child(self.render_new_task(cx)))
    }

    fn render_new_task(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let is_compact = self.is_compact();
        Button::new("new-task-button")
            .primary()
            .large()
            .icon(IconName::Plus)
            .accessibility_label(text("task.new"))
            .map(|button| {
                if is_compact {
                    button.tooltip(text("task.new"))
                } else {
                    button.label(text("task.new"))
                }
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.create(None, cx);
            }))
    }

    /// The sides of a project, and after them what is open in it.
    fn render_sides(
        &self,
        project: ProjectId,
        below: SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let current = self.page.as_ref().map_or_default(|(tab, _)| *tab);
        let tabs = [
            ("tab-tasks", "tabs.tasks", ProjectTab::Tasks),
            ("tab-files", "tabs.files", ProjectTab::Files),
            ("tab-docs", "tabs.docs", ProjectTab::Docs),
        ];
        let data = self.workspace.read(cx);
        let tabs = tabs.into_iter().filter(|(_, _, tab)| tab.is_offered(data));
        let tabs = tabs.map(|(id, label, tab)| {
            side_tab(
                id,
                text(label),
                tab == current,
                cx,
                cx.listener(move |_, _, _, cx| cx.emit(TasksEvent::ShowTab(project, tab))),
            )
        });
        side_tabs(tabs.collect(), Some(below), cx)
    }

    /// Leads to the statuses, fields, and templates of a project.
    fn render_set_up(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let Scope::Project(project) = self.scope else {
            return None;
        };
        let data = self.workspace.read(cx);
        if !data.may(Permission::SetUpProjects) || !data.is_project_open(project) {
            return None;
        }
        Some(
            Button::new("project-settings")
                .ghost()
                .large()
                .icon(AppIcon::Settings2)
                .text_color(cx.theme().muted_foreground)
                .accessibility_label(text("project.settings"))
                .tooltip(text("project.settings"))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(TasksEvent::SetUp(project)))),
        )
    }

    /// The ways to look at this page, in their order.
    fn offered_layouts(&self) -> impl Iterator<Item = LayoutChoice> + use<> {
        let is_project = matches!(self.scope, Scope::Project(_));
        let layouts = LAYOUTS.into_iter();
        layouts.filter(move |(.., layout)| is_project || *layout != Layout::Overview)
    }

    /// All layouts behind the one on screen, where the switch would take the
    /// room of the project's name.
    fn render_layout_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let current = self.layout();
        let choices: Vec<_> = self.offered_layouts().collect();
        let shown = choices.iter().find(|(.., layout)| *layout == current);
        let (name, icon) = shown.map_or(("task.list", AppIcon::Rows3), |it| (it.1, it.2));
        let label = text_with("task.layout", "name", &text(name));
        let view = cx.entity().downgrade();
        Button::new("task-layouts")
            .ghost()
            .large()
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(
                h_flex()
                    .gap_1p5()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(icon).small())
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, &(_, name, icon, layout)| {
                    let view = view.clone();
                    menu.item(
                        PopupMenuItem::new(text(name))
                            .icon(Icon::new(icon))
                            .checked(layout == current)
                            .on_click(move |_, window, cx| {
                                // An error means the page closed.
                                _ = view.update(cx, |this, cx| {
                                    this.set_layout(layout, cx);
                                    this.focus.focus(window, cx);
                                });
                            }),
                    )
                })
            })
    }

    fn render_layouts(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // Where not every name fits, the one on screen still has its own.
        let is_roomy = self.width == Width::Roomy;
        let layout = |id, label, icon, layout: Layout, cx: &mut Context<Self>| {
            let is_shown = self.layout() == layout;
            switch_option(
                id,
                text(label),
                icon,
                is_shown,
                is_roomy || is_shown,
                cx,
                cx.listener(move |this, _, window, cx| {
                    this.set_layout(layout, cx);
                    this.focus.focus(window, cx);
                }),
            )
            .into_any_element()
        };
        let layouts: Vec<_> = self
            .offered_layouts()
            .map(|(id, label, icon, of)| layout(id, label, icon, of, cx))
            .collect();
        h_flex()
            .id("task-layout")
            .role(Role::TabList)
            .flex_none()
            .p(rems(0.1875))
            .gap(rems(0.1875))
            .rounded(rems(0.8125))
            .bg(cx.theme().tab_bar_segmented)
            .children(layouts)
    }

    pub(super) fn render_tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let is_project = self.scope != Scope::Mine;
        let data = self.workspace.read(cx);
        let is_private = matches!(self.scope, Scope::Project(project) if data.is_private(project));
        let is_wide = self.width >= Width::Wide;
        let has_order = self.layout().has_order();
        // The page of a channel has no line of its own above this one.
        let is_channel = matches!(self.scope, Scope::Channel(_));
        h_flex()
            .flex_none()
            .px_6()
            .when(is_channel, Styled::pt_4)
            .pb_4()
            .gap_2()
            .justify_between()
            .child(
                div()
                    .id("task-search")
                    .test_support()
                    .flex_1()
                    .min_w(rems(7.))
                    .max_w(rems(22.))
                    .child(
                        soft_input(&self.search, cx)
                            .large()
                            .cleanable(true)
                            .aria_label(text("task.search"))
                            .prefix(
                                Icon::new(IconName::Search)
                                    .small()
                                    .text_color(theme.muted_foreground),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .when(is_project && is_wide, |tools| {
                        tools
                            // One person is nothing to choose from.
                            .children((!is_private).then(|| self.render_owner_filter(cx)))
                            .children(self.render_tag_filter(cx))
                    })
                    .child(self.render_filter(cx))
                    .when(has_order, |tools| {
                        tools
                            .child(self.render_grouping(cx))
                            .child(self.render_sort(cx))
                    })
                    .when(is_channel, |tools| {
                        tools
                            .child(self.render_layout_menu(cx))
                            .child(self.render_new_task(cx))
                    }),
            )
    }

    fn render_owner_filter(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let current = self.setup.filter.owner;
        let everyone = text("task.everyone");
        let label: SharedString = current.and_then(|id| data.member(id)).map_or_else(
            || everyone.clone(),
            |owner| owner.first_name().to_owned().into(),
        );
        let mut choices: menus::Choices<Option<MemberId>> = vec![(None, everyone)];
        choices.extend(
            menus::people(data)
                .into_iter()
                .map(|(id, name)| (Some(id), name)),
        );
        let view = cx.entity().downgrade();
        filter_button(
            "task-owner-filter",
            AppIcon::UserRound,
            "task.owner",
            label,
            Some(VALUE),
            cx,
        )
        .dropdown_menu(move |menu, _, _| {
            let view = view.clone();
            menus::choose(menu, &choices, current, move |owner, _, cx| {
                // An error means the page closed.
                _ = view.update(cx, |this, cx| {
                    this.setup.filter.owner = owner;
                    this.arrange(cx);
                });
            })
        })
    }

    /// Nothing while no task on the page has a tag.
    fn render_tag_filter(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let current = self.setup.filter.tag;
        let choices = self.tag_choices(cx);
        if choices.len() == 1 {
            return None;
        }
        let label = choices.iter().find(|(tag, _)| *tag == current);
        let label = label.map_or_default(|(_, name)| name.clone());
        let view = cx.entity().downgrade();
        Some(
            filter_button(
                "task-tag-filter",
                AppIcon::Tag,
                "tag.title",
                label,
                Some(VALUE),
                cx,
            )
            .dropdown_menu(move |menu, _, _| {
                let view = view.clone();
                menus::choose(menu, &choices, current, move |tag, _, cx| {
                    // An error means the page closed.
                    _ = view.update(cx, |this, cx| {
                        this.setup.filter.tag = tag;
                        this.arrange(cx);
                    });
                })
            }),
        )
    }

    /// A compact page shows icons only.
    fn value_room(&self) -> Option<Rems> {
        let room = match self.scope {
            // Here the button for a new task stands in the same line.
            Scope::Channel(_) if self.is_snug() => rems(5.),
            _ if self.is_snug() => SHORT_VALUE,
            _ => VALUE,
        };
        (!self.is_compact()).then_some(room)
    }

    fn render_grouping(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let current = self.grouping();
        let data = self.workspace.read(cx);
        let is_private = matches!(self.scope, Scope::Project(project) if data.is_private(project));
        let layout = self.layout();
        let choices: menus::Choices<Grouping> = Grouping::ALL
            .into_iter()
            .filter(|grouping| grouping.on(layout) == *grouping)
            // One person is one group.
            .filter(|grouping| !(is_private && *grouping == Grouping::Owner))
            .map(|grouping| (grouping, grouping_label(grouping)))
            .collect();
        let view = cx.entity().downgrade();
        filter_button(
            "task-grouping",
            AppIcon::Layers,
            "task.group",
            grouping_label(current),
            self.value_room(),
            cx,
        )
        .dropdown_menu(move |menu, _, _| {
            let view = view.clone();
            menus::choose(menu, &choices, current, move |grouping, _, cx| {
                // An error means the page closed.
                _ = view.update(cx, |this, cx| this.set_grouping(grouping, cx));
            })
        })
    }

    fn render_sort(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let current = self.setup.sort;
        let choices: menus::Choices<Sort> = Sort::ALL.map(|sort| (sort, sort_label(sort))).to_vec();
        let view = cx.entity().downgrade();
        filter_button(
            "task-sort",
            AppIcon::ArrowUpDown,
            "task.sort",
            sort_label(current),
            self.value_room(),
            cx,
        )
        .dropdown_menu(move |menu, _, _| {
            let view = view.clone();
            menus::choose(menu, &choices, current, move |sort, _, cx| {
                // An error means the page closed.
                _ = view.update(cx, |this, cx| {
                    this.setup.sort = sort;
                    this.arrange(cx);
                });
            })
        })
    }
}
