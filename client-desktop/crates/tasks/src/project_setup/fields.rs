//! The fields that a project adds to its tasks.

use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::DropdownMenu,
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Field, FieldId, FieldKind, FieldOption, OptionId};
use inupm_ui::{TypeScale, app_tokens, choose, soft_input, text, text_with};

use super::{Editing, Item, ProjectSetup, problem_note, scrolling};
use crate::labels::{field_icon, field_kind_label};

impl ProjectSetup {
    pub(super) fn add_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.adding.name.read(cx).value();
        let (project, kind) = (self.project, self.adding.field);
        let added = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.add_field(project, &typed, kind)
        });
        self.adding.is_missing = added.is_err();
        let mut next = self.adding.name.clone();
        if let Ok(id) = added {
            next.update(cx, |field, cx| field.set_value("", window, cx));
            self.reveal(Item::Field(id), cx);
            // Choices are what such a field needs next.
            if kind == FieldKind::Choice {
                self.toggle(Item::Field(id), window, cx);
                next = self.choosing.name.clone();
            }
        }
        // The line for choices is there only after the next frame.
        cx.defer_in(window, move |_, window, cx| {
            next.update(cx, |field, cx| field.focus(window, cx));
        });
        cx.notify();
    }

    fn open_field(&self) -> Option<FieldId> {
        match self.editing.as_ref()?.item {
            Item::Field(id) => Some(id),
            _ => None,
        }
    }

    /// Adds the choice that was typed, or gives the one being renamed its name.
    pub(super) fn save_option(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.open_field() else {
            return;
        };
        let typed = self.choosing.name.read(cx).value();
        let renamed = self.choosing.renamed;
        let saved = self.workspace.update(cx, |data, cx| {
            cx.notify();
            match renamed {
                Some(option) => data.rename_option(field, option, &typed),
                None => data.add_option(field, &typed).map(|_| None),
            }
        });
        if let Ok(change) = saved {
            self.stop_renaming_option(window, cx);
            let words = text_with("project.renamed", "name", typed.trim());
            self.offer_undo(words, change.into_iter().collect(), window, cx);
        }
    }

    pub(super) fn stop_renaming_option(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing.renamed = None;
        self.choosing
            .name
            .update(cx, |field, cx| field.set_value("", window, cx));
        cx.notify();
    }

    fn rename_option(&mut self, option: &FieldOption, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing.renamed = Some(option.id);
        let name = SharedString::from(&option.name);
        self.choosing.name.update(cx, |field, cx| {
            field.set_value(name, window, cx);
            field.select_all(window, cx);
            field.focus(window, cx);
        });
        cx.notify();
    }

    fn delete_option(
        &mut self,
        field: FieldId,
        option: OptionId,
        name: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.choosing.renamed == Some(option) {
            self.stop_renaming_option(window, cx);
        }
        if let Some(change) = self.change(cx, |data| data.delete_option(field, option)) {
            // The button is gone.
            let next = self.choosing.name.clone();
            next.update(cx, |field, cx| field.focus(window, cx));
            let words = text_with("project.deleted", "name", name);
            self.offer_undo(words, vec![change], window, cx);
        }
    }

    pub(super) fn render_fields(&self, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let muted = cx.theme().muted_foreground;
        let rows: Vec<_> = data
            .fields(self.project)
            .map(|field| {
                let icon = Icon::new(field_icon(field.kind)).small().text_color(muted);
                let kind = field_kind_label(field.kind);
                let meta = if field.is_shown {
                    format!("{kind} · {}", text("field.is_shown")).into()
                } else {
                    kind
                };
                self.render_row(
                    (Item::Field(field.id), field.id.0),
                    icon.into_any_element(),
                    (&field.name).into(),
                    meta,
                    |editing| self.render_open_field(field, editing, cx),
                    cx,
                )
            })
            .collect();
        v_flex()
            .gap_3()
            .when(rows.is_empty(), |page| {
                page.child(div().type_row().child(text("field.none_yet")))
            })
            .child(
                v_flex()
                    .id("setup-rows")
                    .max_h(rems(20.))
                    .map(|rows| scrolling(rows, &self.rows))
                    .gap_1()
                    .children(rows),
            )
            .child(self.render_new_field(cx))
            .into_any_element()
    }

    fn render_open_field(
        &self,
        field: &Field,
        editing: &Editing,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let id = field.id;
        let page = cx.weak_entity();
        div()
            .child(self.render_name(editing, cx))
            .when(field.kind == FieldKind::Choice, |open| {
                open.child(self.render_options(field, cx))
            })
            .child(
                h_flex()
                    .gap_3()
                    .type_row()
                    .child(
                        Switch::new("show-field")
                            .checked(field.is_shown)
                            .accessibility_label(text("field.show"))
                            .on_click(move |is_on, _, cx| {
                                let is_on = *is_on;
                                // An error means the page closed.
                                _ = page.update(cx, |this, cx| {
                                    this.workspace.update(cx, |data, cx| {
                                        if data.show_field(id, is_on) {
                                            cx.notify();
                                        }
                                    });
                                });
                            }),
                    )
                    .child(text("field.show")),
            )
            .child(
                h_flex().ml(rems(-0.5)).child(
                    Button::new("delete-field")
                        .ghost()
                        .icon(AppIcon::Trash)
                        .label(text("field.delete"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete(Item::Field(id), window, cx, |data| data.delete_field(id));
                        })),
                ),
            )
    }

    /// The choices of a field. A click renames one.
    fn render_options(&self, field: &Field, cx: &Context<Self>) -> impl IntoElement + use<> {
        let id = field.id;
        let typed = self.choosing.name.read(cx).value();
        let data = self.workspace.read(cx);
        let problem = data
            .check_option_name(id, &typed, self.choosing.renamed)
            .err();
        let options = field.options().map(|option| {
            let tint = app_tokens(cx).pastel(option.color);
            let name = SharedString::from(&option.name);
            let is_renamed = self.choosing.renamed == Some(option.id);
            let (picked, gone) = (option.clone(), option.id);
            let ring = cx.theme().ring;
            h_flex()
                .id(("field-option", option.id.0))
                .test_support()
                .rounded(px(16.))
                .border_1()
                .border_color(if is_renamed {
                    ring
                } else {
                    cx.theme().transparent
                })
                .bg(tint.fill)
                .text_color(tint.ink)
                .child(
                    Button::new(("rename-option", option.id.0))
                        .ghost()
                        .small()
                        .pl_3()
                        .pr_1()
                        .rounded(px(16.))
                        .text_color(tint.ink)
                        .label(name.clone())
                        .accessibility_label(text_with("field.rename_option", "name", &name))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.rename_option(&picked, window, cx);
                        })),
                )
                .child(
                    Button::new(("delete-option", option.id.0))
                        .ghost()
                        .small()
                        .rounded(px(16.))
                        .text_color(tint.ink)
                        .icon(IconName::Close)
                        .accessibility_label(text_with("field.delete_option", "name", &name))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_option(id, gone, &name, window, cx);
                        })),
                )
        });
        let options: Vec<_> = options.collect();
        let label = if self.choosing.renamed.is_some() {
            "field.option_name"
        } else {
            "field.option_hint"
        };
        v_flex()
            .gap_2()
            .when(!options.is_empty(), |list| {
                list.child(h_flex().flex_wrap().gap_2().children(options))
            })
            .child(
                soft_input(&self.choosing.name, cx)
                    .bg(cx.theme().background)
                    .aria_label(text(label)),
            )
            .children(problem_note(problem, false, cx))
    }

    fn render_new_field(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let typed = self.adding.name.read(cx).value();
        let data = self.workspace.read(cx);
        let checked = data.check_field_name(self.project, &typed, None);
        let current = self.adding.field;
        let kinds = FieldKind::ALL.map(|kind| (kind, field_kind_label(kind)));
        let page = cx.weak_entity();
        let label = field_kind_label(current);
        let kind = Self::kind_button("new-field-kind", "field.kind", &label, cx);
        let kind = kind.dropdown_menu(move |menu, _, _| {
            let page = page.clone();
            choose(menu, &kinds, current, move |kind, _, cx| {
                // An error means the page closed.
                _ = page.update(cx, |this, cx| {
                    this.adding.field = kind;
                    cx.notify();
                });
            })
        });
        v_flex()
            .gap_1p5()
            .child(self.render_adding(kind.into_any_element(), "field.add", cx))
            .children(problem_note(checked.err(), self.adding.is_missing, cx))
    }
}
