//! The statuses of a project.

use gpui_kit::{
    AnyElement, App, Axis, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    base::{Radio, RadioGroup},
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Stage, StageId, TaskStatus};
use inupm_ui::{
    StatusGlyph, TypeScale, app_tokens, choose, focus_ring, soft_input, stage_label, status_label,
    status_tint, text, text_count, text_with,
};

use super::{Editing, Item, ProjectSetup, problem_note, scrolling};
use crate::{MoveEarlier, MoveLater};

/// How many pastels there are.
const COLORS: u64 = 6;

impl ProjectSetup {
    pub(super) fn listen_for_moves<E: InteractiveElement>(page: E, cx: &Context<Self>) -> E {
        page.on_action(cx.listener(|this, _: &MoveEarlier, window, cx| {
            this.move_resting(false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &MoveLater, window, cx| {
            this.move_resting(true, window, cx);
        }))
    }

    /// Moves the status that has the keyboard.
    fn move_resting(&mut self, is_later: bool, _: &mut Window, cx: &mut Context<Self>) {
        let open = self.editing.as_ref().map(|editing| editing.item);
        match open.or(self.resting) {
            Some(Item::Stage(id)) => self.move_stage(id, is_later, cx),
            _ => cx.propagate(),
        }
    }

    fn move_stage(&mut self, id: StageId, is_later: bool, cx: &mut Context<Self>) {
        self.workspace.update(cx, |data, cx| {
            if data.move_stage(id, is_later) {
                cx.notify();
            }
        });
    }

    pub(super) fn add_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.adding.name.read(cx).value();
        let (project, kind) = (self.project, self.adding.stage);
        let label = |kind| status_label(kind).to_string();
        let checked = self
            .workspace
            .read(cx)
            .check_stage_name(project, &typed, None, label);
        self.adding.is_missing = checked.is_err();
        if let Ok(name) = checked {
            let added = self.workspace.update(cx, |data, cx| {
                cx.notify();
                data.add_stage(project, &name, kind)
            });
            if let Ok(id) = added {
                self.reveal(Item::Stage(id), cx);
                self.adding
                    .name
                    .update(cx, |field, cx| field.set_value("", window, cx));
            }
        }
        let field = self.adding.name.clone();
        field.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    fn recolor(&mut self, color: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Item::Stage(id)) = self.editing.as_ref().map(|editing| editing.item) else {
            return;
        };
        let Some(change) = self.change(cx, |data| data.recolor_stage(id, color)) else {
            return;
        };
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.colors.push(change);
        let words = text_with("stage.recolored", "name", &editing.name);
        let colors = editing.colors.clone();
        self.offer_undo(words, colors, window, cx);
    }

    pub(super) fn render_stages(&self, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let stages: Vec<_> = data.stages(self.project).collect();
        let last = stages.len().saturating_sub(1);
        let rows: Vec<_> = stages
            .iter()
            .enumerate()
            .map(|(ix, stage)| {
                let uses = data.stage_uses(stage.id);
                let count = text_count("tag.one_uses", "tag.count_uses", uses as u64);
                let name = stage_label(stage);
                // What a status of its own counts as.
                let meta = match stage.name {
                    Some(_) => format!("{} · {count}", status_label(stage.kind)).into(),
                    None => count,
                };
                self.render_row(
                    (Item::Stage(stage.id), stage.id.0),
                    StatusGlyph::stage(stage).into_any_element(),
                    name,
                    meta,
                    |editing| self.render_open_stage(stage, (ix == 0, ix == last), editing, cx),
                    cx,
                )
            })
            .collect();
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .id("setup-rows")
                    .max_h(rems(20.))
                    .map(|rows| scrolling(rows, &self.rows))
                    .gap_1()
                    .children(rows),
            )
            .child(self.render_new_stage(cx))
            .into_any_element()
    }

    fn render_open_stage(
        &self,
        stage: &Stage,
        (is_first, is_last): (bool, bool),
        editing: &Editing,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let id = stage.id;
        let place = |button: &'static str, icon, name: &str, is_later| {
            Button::new(button)
                .ghost()
                .icon(icon)
                .label(text(name))
                .on_click(cx.listener(move |this, _, _, cx| this.move_stage(id, is_later, cx)))
        };
        div()
            .child(self.render_name(editing, cx))
            .child(Self::render_colors(stage, cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .ml(rems(-0.5))
                    .gap_1()
                    .child(
                        place(
                            "stage-earlier",
                            AppIcon::ArrowUp,
                            "stage.move_earlier",
                            false,
                        )
                        .disabled(is_first),
                    )
                    .child(
                        place("stage-later", AppIcon::ArrowDown, "stage.move_later", true)
                            .disabled(is_last),
                    )
                    .children(self.render_delete_stage(id, cx)),
            )
    }

    /// Asks where the tasks go, if there are any.
    fn render_delete_stage(&self, id: StageId, cx: &Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        if !data.can_delete_stage(id) {
            return None;
        }
        let others = data.stages(self.project).filter(|stage| stage.id != id);
        let others: Vec<_> = others
            .map(|stage| (stage.id, stage_label(stage), stage.kind))
            .collect();
        let button = Button::new("delete-stage").ghost().icon(AppIcon::Trash);
        if data.stage_uses(id) == 0 {
            let kind = data.stage(id)?.kind;
            let like = others.iter().find(|(_, _, other)| *other == kind);
            let into = like.or_else(|| others.first())?.0;
            let button = button.label(text("stage.delete"));
            return Some(
                button
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.delete_stage(id, into, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        let page = cx.weak_entity();
        Some(
            button
                .label(text("stage.delete_into"))
                .dropdown_menu(move |menu, _, _| {
                    let menu = menu.max_h(px(288.)).scrollable(true);
                    others.iter().fold(menu, |menu, (into, name, _)| {
                        let (page, into) = (page.clone(), *into);
                        menu.item(PopupMenuItem::new(name.clone()).on_click(
                            move |_, window, cx| {
                                delete_after_menu(&page, (id, into), window, cx);
                            },
                        ))
                    })
                })
                .into_any_element(),
        )
    }

    fn delete_stage(
        &mut self,
        id: StageId,
        into: StageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete(Item::Stage(id), window, cx, |data| {
            data.delete_stage(id, into)
        });
    }

    fn render_colors(stage: &Stage, cx: &Context<Self>) -> impl IntoElement + use<> {
        let chosen = stage.color.map(|color| color % COLORS);
        let page = cx.weak_entity();
        let colors = [None].into_iter().chain((0..COLORS).map(Some));
        let options = colors.map(|color| {
            let (tint, label) = match color {
                Some(color) => (
                    app_tokens(cx).pastel(color),
                    text(&format!("tag.color_{color}")),
                ),
                None => (status_tint(stage.kind, cx), text("stage.color_kind")),
            };
            let page = page.clone();
            Radio::new(("stage-color", color.map_or(0, |color| color + 1)))
                .accessibility_label(label)
                .checked(color == chosen)
                .on_change(move |_, _, window, cx| {
                    // An error means the page closed.
                    _ = page.update(cx, |this, cx| this.recolor(color, window, cx));
                })
                .flex()
                .items_center()
                .justify_center()
                .size(rems(2.))
                .rounded_full()
                .bg(tint.fill)
                .text_color(tint.ink)
                .cursor_pointer()
                .focus_visible(|style| focus_ring(style, cx))
                .when(color == chosen, |swatch| {
                    swatch.child(Icon::new(IconName::Check).small())
                })
        });
        RadioGroup::new("stage-colors")
            .aria_label(text("tag.color"))
            .axis(Axis::Horizontal)
            .flex()
            .flex_wrap()
            .gap_3()
            .children(options)
    }

    /// The name of a new status, and what it counts as.
    fn render_new_stage(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let typed = self.adding.name.read(cx).value();
        let label = |kind| status_label(kind).to_string();
        let data = self.workspace.read(cx);
        let checked = data.check_stage_name(self.project, &typed, None, label);
        let current = self.adding.stage;
        let kinds = TaskStatus::ALL.map(|kind| (kind, status_label(kind)));
        let page = cx.weak_entity();
        let kind = Self::kind_button("new-stage-kind", "stage.kind", &status_label(current), cx);
        let kind = kind.dropdown_menu(move |menu, _, _| {
            let page = page.clone();
            choose(menu, &kinds, current, move |kind, _, cx| {
                // An error means the page closed.
                _ = page.update(cx, |this, cx| {
                    this.adding.stage = kind;
                    cx.notify();
                });
            })
        });
        v_flex()
            .gap_1p5()
            .child(self.render_adding(kind.into_any_element(), "stage.add", cx))
            .children(problem_note(checked.err(), self.adding.is_missing, cx))
    }

    pub(super) fn kind_button(
        id: &'static str,
        name: &str,
        value: &SharedString,
        cx: &Context<Self>,
    ) -> Button {
        let muted = cx.theme().muted_foreground;
        Button::new(id)
            .ghost()
            .accessibility_label(format!("{}: {value}", text(name)))
            .tooltip(text(name))
            .child(
                h_flex()
                    .gap_2()
                    .type_row()
                    .child(value.clone())
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
    }

    /// A field for a name, its kind, and the button that adds it.
    pub(super) fn render_adding(
        &self,
        kind: AnyElement,
        add: &str,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        h_flex()
            .gap_2()
            .child(
                div()
                    .id("setup-name")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(soft_input(&self.adding.name, cx).aria_label(text(add))),
            )
            .child(kind)
            .child(
                Button::new("add-to-setup")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("project.add"))
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            )
    }
}

/// The menu first gives the keyboard back to its button, which is then gone.
fn delete_after_menu(
    page: &WeakEntity<ProjectSetup>,
    (id, into): (StageId, StageId),
    window: &mut Window,
    cx: &mut App,
) {
    // An error means the page closed.
    _ = page.update(cx, |_, cx| {
        cx.defer_in(window, move |_, window, cx| {
            cx.defer_in(window, move |this, window, cx| {
                this.delete_stage(id, into, window, cx);
            });
        });
    });
}
