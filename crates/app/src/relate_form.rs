//! Ties a task to another one.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, WeakEntity,
    Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, WindowExt, h_flex, v_flex},
    div, rems,
};
use inupm_chat::TaskFinder;
use inupm_domain::{Relation, TaskId, Workspace};
use inupm_ui::{TypeScale, switch_option, text};

use crate::{Shell, task_panel::relation_label};

/// First says how the two belong together, then finds the other task. Picking
/// a row is the whole answer, because it can be undone.
pub struct RelateForm {
    kind: Rc<Cell<Relation>>,
    finder: Entity<TaskFinder>,
    /// Why the last pick was refused.
    problem: Option<SharedString>,
    _finder: Subscription,
}

impl RelateForm {
    pub fn new(
        task: TaskId,
        workspace: Entity<Workspace>,
        shell: WeakEntity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let kind = Rc::new(Cell::new(Relation::Related));
        let form = cx.weak_entity();
        let finder = cx.new(|cx| {
            let wanted = kind.clone();
            let find = move |data: &Workspace, query: &_| {
                data.possible_relations(task, wanted.get(), query)
            };
            let wanted = kind.clone();
            let pick = move |other, window: &mut Window, cx: &mut App| {
                // An error means the window closed.
                let problem = shell.update(cx, |shell, cx| {
                    shell.relate(task, other, wanted.get(), window, cx)
                });
                match problem {
                    Ok(Some(problem)) => {
                        // An error means the dialog closed.
                        _ = form.update(cx, |form, cx| {
                            form.problem = Some(problem);
                            cx.notify();
                        });
                    }
                    Ok(None) | Err(_) => window.close_dialog(cx),
                }
            };
            TaskFinder::new(workspace, find, pick, window, cx)
        });
        let subscription = cx.observe(&finder, |this, _, cx| {
            this.problem = None;
            cx.notify();
        });
        Self {
            kind,
            finder,
            problem: None,
            _finder: subscription,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.finder
            .update(cx, |finder, cx| finder.focus(window, cx));
    }

    fn set_kind(&mut self, kind: Relation, window: &mut Window, cx: &mut Context<Self>) {
        self.kind.set(kind);
        self.finder.update(cx, TaskFinder::start_over);
        self.focus(window, cx);
    }
}

impl Render for RelateForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kinds = [
            ("relate-as-related", Relation::Related, AppIcon::Link2),
            ("relate-as-blocked", Relation::BlockedBy, AppIcon::Hourglass),
            ("relate-as-blocking", Relation::Blocks, AppIcon::Hand),
        ]
        .map(|(id, kind, icon)| {
            let choose = cx.listener(move |this: &mut Self, _, window, cx| {
                this.set_kind(kind, window, cx);
            });
            let is_chosen = self.kind.get() == kind;
            switch_option(id, relation_label(kind), icon, is_chosen, true, cx, choose)
        });
        v_flex()
            .gap_4()
            .child(
                h_flex().child(
                    h_flex()
                        .id("relation-kinds")
                        .role(Role::TabList)
                        .aria_label(text("relation.kind"))
                        .p(rems(0.1875))
                        .gap(rems(0.1875))
                        .rounded(rems(0.8125))
                        .bg(cx.theme().tab_bar_segmented)
                        .children(kinds),
                ),
            )
            .children(self.problem.clone().map(|problem| {
                div()
                    .id("relation-problem")
                    .test_support()
                    .role(Role::Alert)
                    .aria_label(problem.clone())
                    .type_row()
                    .text_color(cx.theme().danger)
                    .child(problem)
            }))
            .child(self.finder.clone())
    }
}
