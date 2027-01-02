//! The form that says who a project is for, what kind of work it is, when it
//! should be done, and how it goes.

use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{
    Capability, Dates, Due, GoalStatus, Moment, Project, ProjectFacts, ProjectId, Workspace,
};
use inupm_protocol::limits;
use inupm_tasks::{Calendar, DateField, Spot, menus::Floating, note_bounds};
use inupm_ui::{
    TypeScale, full_date_label, goal_status_icon, goal_status_label, switch_option, text,
};

use crate::goals::{end_at, full_note};

const CHOICES: [(&str, Option<GoalStatus>); 4] = [
    ("health-none", None),
    ("health-on-track", Some(GoalStatus::OnTrack)),
    ("health-at-risk", Some(GoalStatus::AtRisk)),
    ("health-behind", Some(GoalStatus::Behind)),
];

/// Categories to choose from at once. Typing leaves those that fit.
const SUGGESTIONS: usize = 8;

pub struct ProjectForm {
    workspace: Entity<Workspace>,
    project: ProjectId,
    /// What was known when the form opened.
    before: ProjectFacts,
    client: Entity<InputState>,
    category: Entity<InputState>,
    deadline: Option<u32>,
    health: Option<GoalStatus>,
    spot: Spot,
    day_focus: FocusHandle,
    calendar: Option<Floating>,
    _subscriptions: [Subscription; 3],
}

impl ProjectForm {
    pub fn new(
        workspace: Entity<Workspace>,
        project: &Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let before = project.facts.clone();
        let client = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("project.client_hint"))
                .default_value(before.client.to_string())
        });
        let category = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("project.category_hint"))
                .default_value(before.category.to_string())
        });
        let subscriptions = [
            // Whether it can still be saved.
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            end_at(&client, limits::PROJECT_CLIENT, window, cx),
            end_at(&category, limits::PROJECT_CATEGORY, window, cx),
        ];
        Self {
            workspace,
            project: project.id,
            client,
            category,
            deadline: before.deadline,
            health: before.health,
            before,
            spot: Spot::default(),
            day_focus: cx.focus_handle().tab_stop(true),
            calendar: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.client.update(cx, |it, cx| it.focus(window, cx));
    }

    /// Saves what this person changed. What others changed meanwhile stays.
    /// False if the project takes no changes any more, which the form says.
    pub fn save(&self, cx: &mut Context<Self>) -> bool {
        let typed = self.client.read(cx).value();
        let client = limits::clean_title(&typed);
        let typed = self.category.read(cx).value();
        let category = limits::clean_title(&typed);
        let data = self.workspace.read(cx);
        let Some(project) = data
            .project(self.project)
            .filter(|_| data.can_set_project_facts(self.project))
        else {
            cx.notify();
            return false;
        };
        let mut facts = project.facts.clone();
        if *client != *self.before.client {
            facts.client = client.into();
        }
        if *category != *self.before.category {
            facts.category = category.into();
        }
        if self.deadline != self.before.deadline {
            facts.deadline = self.deadline;
        }
        if self.health != self.before.health {
            facts.health = self.health;
        }
        let id = self.project;
        self.workspace.update(cx, |data, cx| {
            if data.set_project_facts(id, facts) {
                cx.notify();
            }
        });
        true
    }

    fn open_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = self.spot.get() else {
            return;
        };
        let dates = Dates {
            start: None,
            due: self.deadline.map(Due::on),
        };
        let form = cx.weak_entity();
        self.calendar = Some(Calendar::open(
            button.bottom_left() + point(px(0.), px(4.)),
            (self.workspace.read(cx).now(), dates, DateField::Day),
            self.day_focus.clone(),
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| {
                    form.deadline = dates.due.map(Due::day);
                    cx.notify();
                });
            },
        ));
        cx.notify();
    }

    /// The field, and below it what other projects say already.
    fn render_category(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let typed = self.category.read(cx).value();
        let key = limits::clean_title(&typed).to_lowercase();
        let known = self.workspace.read(cx).project_categories();
        let known: Vec<_> = known.iter().map(|it| (it.to_lowercase(), it)).collect();
        // Whoever chose one sees the others, to choose again.
        let is_chosen = known.iter().any(|(it, _)| *it == key);
        let others = known.iter().filter(|(it, _)| *it != key);
        let others = others.filter(|(it, _)| is_chosen || it.contains(&key));
        let others = others.take(SUGGESTIONS).map(|(_, name)| {
            let name = SharedString::from(*name);
            Button::new(SharedString::from(format!("category-{name}")))
                .outline()
                .small()
                .label(name.clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.category.update(cx, |field, cx| {
                        field.set_value(name.clone(), window, cx);
                        field.focus(window, cx);
                    });
                    cx.notify();
                }))
        });
        let others: Vec<_> = others.collect();
        v_flex()
            // Tells its note about the length from that of the client.
            .id("project-category")
            .gap_2()
            .child(caption("project.category", cx))
            .child(
                Input::new(&self.category)
                    .large()
                    .aria_label(text("project.category")),
            )
            .children(full_note(&typed, limits::PROJECT_CATEGORY, cx))
            .when(!others.is_empty(), |field| {
                field.child(
                    h_flex()
                        .id("project-categories")
                        .role(Role::Group)
                        .aria_label(text("project.categories_used"))
                        .flex_wrap()
                        .gap_2()
                        .children(others),
                )
            })
    }

    fn render_deadline(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let label = text("project.deadline");
        let value = match self.deadline {
            Some(day) => full_date_label(Moment::new(day, 12, 0)),
            None => text("project.no_deadline"),
        };
        let button = Button::new("project-deadline")
            .track_focus(&self.day_focus)
            .ghost()
            .accessibility_label(format!("{label}: {value}"))
            .child(
                h_flex()
                    .gap_2()
                    .when(self.deadline.is_none(), |words| words.text_color(muted))
                    .child(value)
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_calendar(window, cx)));
        h_flex()
            .min_h(rems(2.75))
            .gap_3()
            .type_row()
            .child(Icon::new(AppIcon::Calendar).small().text_color(muted))
            .child(div().flex_none().w(rems(6.)).text_color(muted).child(label))
            .child(
                h_flex()
                    .relative()
                    .child(note_bounds(&self.spot))
                    .child(button),
            )
    }

    fn render_health(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let options = CHOICES.map(|(id, health)| {
            switch_option(
                id,
                goal_status_label(health),
                goal_status_icon(health),
                self.health == health,
                true,
                cx,
                cx.listener(move |this, _, _, cx| {
                    this.health = health;
                    cx.notify();
                }),
            )
        });
        v_flex().gap_2().child(caption("project.health", cx)).child(
            h_flex().child(
                h_flex()
                    .id("project-health")
                    .role(Role::TabList)
                    .aria_label(text("project.health"))
                    .flex_wrap()
                    .p(rems(0.1875))
                    .gap(rems(0.1875))
                    .rounded(rems(0.8125))
                    .bg(cx.theme().tab_bar_segmented)
                    .children(options),
            ),
        )
    }
}

fn caption(words: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .type_meta()
        .text_color(cx.theme().muted_foreground)
        .child(text(words))
}

impl Render for ProjectForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.workspace.read(cx);
        let is_closed = !data.can_set_project_facts(self.project);
        let has_categories = data.offers(Capability::ProjectCategories);
        let client = self.client.read(cx).value();
        v_flex()
            .id("project-form")
            .test_support()
            .pt_2()
            .gap_4()
            .when(is_closed, |form| {
                form.child(
                    div()
                        .id("project-problem")
                        .test_support()
                        .role(Role::Alert)
                        .type_meta()
                        .text_color(cx.theme().danger)
                        .child(text("project.facts_closed")),
                )
            })
            .child(
                v_flex()
                    .gap_2()
                    .child(caption("project.client", cx))
                    .child(
                        Input::new(&self.client)
                            .large()
                            .aria_label(text("project.client")),
                    )
                    .children(full_note(&client, limits::PROJECT_CLIENT, cx))
                    .child(caption("project.guests_note", cx)),
            )
            .when(has_categories, |form| form.child(self.render_category(cx)))
            .child(self.render_deadline(cx))
            .child(self.render_health(cx))
            .children(self.calendar.as_ref().map(Floating::render))
    }
}
