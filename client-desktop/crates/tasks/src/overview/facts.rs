//! Who the project is for, what kind of work it is, when it should be done, and
//! how people say it goes.

use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement, ParentElement, SharedString, Styled,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, button::Button, h_flex},
    div, rems,
};
use inupm_domain::{Moment, ProjectFacts, ProjectId, Scope};
use inupm_ui::{
    StartRing, TypeScale, date_label, goal_status_label, goal_status_mark, text, text_with,
};

use super::pressable;
use crate::{TasksEvent, TasksView};

impl TasksView {
    /// Whether the line is there and can be pressed.
    pub(super) fn can_describe(&self, cx: &App) -> bool {
        let Scope::Project(id) = self.scope else {
            return false;
        };
        let data = self.workspace.read(cx);
        let project = data.project(id);
        project.is_some_and(|it| it.facts != ProjectFacts::default())
            && data.can_set_project_facts(id)
    }

    /// One line above everything else. Nothing if nobody said anything.
    pub(super) fn render_facts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Scope::Project(id) = self.scope else {
            return None;
        };
        let data = self.workspace.read(cx);
        let project = data.project(id)?;
        let facts = project.facts.clone();
        if facts == ProjectFacts::default() {
            return None;
        }
        let now = data.now();
        let is_finished = self.overview.total > 0 && self.overview.done == self.overview.total;
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let client = (!facts.client.is_empty()).then(|| SharedString::from(&facts.client));
        let category = (!facts.category.is_empty()).then(|| SharedString::from(&facts.category));
        let deadline = facts.deadline.map(|day| {
            let when = date_label(Moment::new(day, 12, 0), now);
            let is_overdue = day < now.day() && !is_finished && !project.is_archived;
            if is_overdue {
                (text_with("project.overdue_since", "date", &when), danger)
            } else {
                (text_with("project.until", "date", &when), muted)
            }
        });
        let label = [
            client.clone(),
            category.clone(),
            deadline.as_ref().map(|(words, _)| words.clone()),
            facts.health.map(|it| goal_status_label(Some(it))),
        ];
        let label: Vec<_> = label.into_iter().flatten().collect();
        let label = format!("{}: {}", text("project.facts"), label.join(", "));
        let line = h_flex()
            .min_h(rems(2.25))
            .flex_wrap()
            .gap_x_5()
            .gap_y_1()
            .type_row()
            .children(client.map(|client| fact(AppIcon::Building2, client, muted)))
            .children(category.map(|category| fact(AppIcon::Tag, category, muted)))
            .children(deadline.map(|(words, ink)| {
                h_flex()
                    .gap_2()
                    .text_color(ink)
                    .child(Icon::new(AppIcon::Calendar).small())
                    .child(words)
            }))
            .children(facts.health.map(|it| goal_status_mark(Some(it), cx)));
        if !self.can_describe(cx) {
            return Some(div().pb_6().child(line).into_any_element());
        }
        let row = pressable(
            "overview-facts",
            label.into(),
            cx,
            cx.listener(move |_, _, _, cx| cx.emit(TasksEvent::Describe(id))),
        );
        // The keyboard goes on from here.
        let start = div().absolute().top_0().bottom_0().left(rems(-0.75));
        let start = start
            .right(rems(-0.75))
            .child(StartRing::new(&self.focus, rems(0.75)));
        let row = div().relative().child(row.child(line)).child(start);
        Some(div().pb_6().child(row).into_any_element())
    }

    /// Leads to what people said about how the project goes, and copies a report.
    pub(super) fn render_ways(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let Scope::Project(id) = self.scope else {
            return None;
        };
        let way = |name, icon, label, event: fn(ProjectId) -> TasksEvent| {
            Button::new(name)
                .outline()
                .border_color(cx.theme().border)
                .icon(icon)
                .label(text(label))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(event(id))))
        };
        let has_updates = self.workspace.read(cx).sees_project_updates(id);
        let updates = has_updates.then(|| {
            way(
                "overview-updates",
                AppIcon::NotebookText,
                "project_update.title",
                TasksEvent::ReadUpdates,
            )
        });
        let can_choose = self.workspace.read(cx).can_set_project_members(id);
        let people = can_choose.then(|| {
            way(
                "overview-people",
                AppIcon::Users,
                "project.people",
                TasksEvent::ChoosePeople,
            )
        });
        let report = way(
            "overview-report",
            AppIcon::Copy,
            "project_report.copy",
            TasksEvent::CopyReport,
        );
        let ways = h_flex().flex_wrap().gap_2().pb_6();
        Some(
            ways.children(updates)
                .children(people)
                .child(report)
                .into_any_element(),
        )
    }
}

fn fact(icon: AppIcon, words: SharedString, ink: Hsla) -> impl IntoElement {
    h_flex()
        .min_w_0()
        .gap_2()
        .child(Icon::new(icon).small().text_color(ink))
        .child(div().min_w_0().truncate().child(words))
}
