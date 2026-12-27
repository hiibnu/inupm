//! The templates of a project.

use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::Template;
use inupm_ui::{TypeScale, text, text_count};

use super::{Editing, Item, ProjectSetup, SetupEvent, scrolling};
use crate::name_form::{NameWords, ask_name};

impl ProjectSetup {
    /// Asks for a name, over this page.
    fn save_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (project, workspace) = (self.project, self.workspace.clone());
        ask_name(
            &self.workspace,
            template_words(
                text("template.project_title"),
                Some(text("template.project_hint")),
            ),
            SharedString::default(),
            window,
            cx,
            move |data, typed| data.check_template_name(project, typed, None),
            move |name, _, cx| {
                workspace.update(cx, |data, cx| {
                    // The dialog accepts only names that are free.
                    if data.save_project_as_template(project, name).is_ok() {
                        cx.notify();
                    }
                });
            },
        );
    }

    pub(super) fn render_templates(&self, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let muted = cx.theme().muted_foreground;
        let rows: Vec<_> = data
            .templates(self.project)
            .map(|template| {
                let icon = Icon::new(if template.is_single() {
                    AppIcon::LayoutTemplate
                } else {
                    AppIcon::ListChecks
                });
                self.render_row(
                    (Item::Template(template.id), template.id.0),
                    icon.small().text_color(muted).into_any_element(),
                    (&template.name).into(),
                    contents(template),
                    |editing| self.render_open_template(template, editing, cx),
                    cx,
                )
            })
            .collect();
        let has_tasks = !data.open_tasks(self.project).is_empty();
        v_flex()
            .gap_3()
            .when(rows.is_empty(), |page| {
                page.child(div().type_row().child(text("template.none_yet")))
            })
            .child(
                v_flex()
                    .id("setup-rows")
                    .max_h(rems(20.))
                    .map(|rows| scrolling(rows, &self.rows))
                    .gap_1()
                    .children(rows),
            )
            .when(has_tasks, |page| {
                page.child(
                    h_flex().child(
                        Button::new("save-project-template")
                            .outline()
                            .border_color(cx.theme().border)
                            .label(text("template.save_project"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_project(window, cx);
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_open_template(
        &self,
        template: &Template,
        editing: &Editing,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let id = template.id;
        let icon = AppIcon::SquarePen;
        div().child(self.render_name(editing, cx)).child(
            h_flex()
                .ml(rems(-0.5))
                .gap_1()
                .child(
                    Button::new("use-template")
                        .ghost()
                        .icon(icon)
                        .label(text("template.use"))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(SetupEvent::Use(id)))),
                )
                .child(
                    Button::new("delete-template")
                        .ghost()
                        .icon(AppIcon::Trash)
                        .label(text("template.delete"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let item = Item::Template(id);
                            this.delete(item, window, cx, |data| data.delete_template(id));
                        })),
                ),
        )
    }
}

/// How many tasks or steps a template makes.
fn contents(template: &Template) -> SharedString {
    let count = |count: usize, one, many| (count > 0).then(|| text_count(one, many, count as u64));
    let tasks = template.tasks();
    let words = [
        count(tasks, "tag.one_uses", "tag.count_uses"),
        count(template.parts(), "template.one_part", "template.parts"),
        count(template.steps(), "template.one_step", "template.steps"),
    ];
    let words: Vec<_> = words.into_iter().flatten().collect();
    words.join(" · ").into()
}

/// The words of a dialog that asks for the name of a template.
pub fn template_words(title: SharedString, hint: Option<SharedString>) -> NameWords {
    NameWords {
        title,
        hint,
        placeholder: "template.placeholder",
        confirm: "template.save",
        taken: "template.taken",
        too_long: "template.too_long",
    }
}
