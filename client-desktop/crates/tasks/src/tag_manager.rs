//! Renames, recolours, merges, and deletes tags. The settings show it on a
//! page, and the tag picker opens it in a dialog.

use gpui_kit::{
    AnyElement, App, AppContext, Axis, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    base::{Radio, RadioGroup, input::InputEvent},
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{NameProblem, Tag, TagChange, TagId, Workspace};
use inupm_ui::{
    RoomyDialog, TypeScale, app_tokens, focus_ring, notice, soft_input, text, text_count,
    text_with, text_with_all, undo_button,
};

use crate::{CloseTag, tags::tag_pill};

pub(crate) const MANAGER_CONTEXT: &str = "TagManager";

/// Identifies the notification about a changed tag.
struct TagChanged;

/// How many pastels there are.
const COLORS: u64 = 6;

/// The tag that is being changed.
struct Editing {
    id: TagId,
    /// The name as the workspace has it.
    name: SharedString,
    field: Entity<InputState>,
    /// Someone tried to go on without a name.
    is_missing: bool,
    /// Colours tried since the row opened. They go back at once.
    colors: Vec<TagChange>,
    _subscription: Subscription,
}

pub struct TagManager {
    workspace: Entity<Workspace>,
    editing: Option<Editing>,
    /// The row that has the keyboard.
    resting: Option<TagId>,
    row_focus: FocusHandle,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl Focusable for TagManager {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Opens the manager in a dialog over whatever is there.
pub fn open_tag_manager(workspace: Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let manager = cx.new(|cx| TagManager::new(workspace, window, cx));
    let focus = manager.read(cx).focus.clone();
    let is_new = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if is_new.replace(false) {
            window.focus(&focus, cx);
        }
        dialog.w(px(488.)).roomy(
            text("tag.manage_title"),
            v_flex()
                .gap_4()
                .child(
                    div()
                        .type_row()
                        .text_color(cx.theme().muted_foreground)
                        .child(text("settings.page_tags_hint")),
                )
                .child(
                    div()
                        .id("tag-manager-list")
                        .max_h(rems(27.))
                        .overflow_y_scroll()
                        .child(manager.clone()),
                ),
        )
    });
}

impl TagManager {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe_in(&workspace, window, Self::follow);
        Self {
            workspace,
            editing: None,
            resting: None,
            row_focus: cx.focus_handle(),
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    /// Keeps the open row in step with changes from elsewhere, such as an undo.
    fn follow(&mut self, _: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(editing) = &mut self.editing else {
            return;
        };
        let data = self.workspace.read(cx);
        let mut used = data.tag_uses().into_iter().map(|(tag, _)| tag);
        let Some(tag) = used.find(|tag| tag.id == editing.id) else {
            self.editing = None;
            return;
        };
        if *tag.name != *editing.name {
            let name = SharedString::from(&tag.name);
            editing.name = name.clone();
            let field = editing.field.clone();
            field.update(cx, |field, cx| field.set_value(name, window, cx));
        }
    }

    fn toggle(&mut self, id: TagId, window: &mut Window, cx: &mut Context<Self>) {
        let was_open = self
            .editing
            .as_ref()
            .is_some_and(|editing| editing.id == id);
        self.save_name(window, cx);
        self.editing = None;
        self.rest_on(id, window, cx);
        if was_open {
            return;
        }
        let tag = self.workspace.read(cx).tag(id);
        let Some(name) = tag.map(|tag| SharedString::from(&tag.name)) else {
            return;
        };
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("tag.name"))
                .default_value(name.clone())
        });
        let subscription = cx.subscribe_in(&field, window, |this, _, event, window, cx| {
            match event {
                InputEvent::Change => {
                    if let Some(editing) = &mut this.editing {
                        editing.is_missing = false;
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    let is_saved = this.save_name(window, cx);
                    if let Some(editing) = &mut this.editing {
                        let typed = editing.field.read(cx).value();
                        editing.is_missing = !is_saved && typed.trim().is_empty();
                    }
                    cx.notify();
                }
                // Leaving the field with a name that cannot be used keeps the
                // old one.
                InputEvent::Blur => {
                    if !this.save_name(window, cx) {
                        this.restore_name(window, cx);
                    }
                }
                InputEvent::Focus => {}
            }
        });
        self.editing = Some(Editing {
            id,
            name,
            field,
            is_missing: false,
            colors: Vec::new(),
            _subscription: subscription,
        });
        cx.notify();
    }

    fn rest_on(&mut self, id: TagId, window: &mut Window, cx: &mut Context<Self>) {
        self.resting = Some(id);
        window.focus(&self.row_focus, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What was typed is dropped, so leaving the field must not save it.
        self.restore_name(window, cx);
        match self.editing.take() {
            Some(editing) => self.rest_on(editing.id, window, cx),
            None => cx.propagate(),
        }
    }

    fn restore_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editing) = &mut self.editing {
            editing.is_missing = false;
            let (field, name) = (editing.field.clone(), editing.name.clone());
            field.update(cx, |field, cx| field.set_value(name, window, cx));
            cx.notify();
        }
    }

    /// Whether the typed name is now the name of the tag.
    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(editing) = &mut self.editing else {
            return true;
        };
        let (id, typed) = (editing.id, editing.field.read(cx).value());
        let renamed = self.workspace.update(cx, |workspace, cx| {
            let renamed = workspace.rename_tag(id, &typed);
            if matches!(renamed, Ok(Some(_))) {
                cx.notify();
            }
            renamed
        });
        let Ok(change) = renamed else {
            return false;
        };
        if let Some(change) = change {
            let name = self.workspace.read(cx).tag(id);
            let name = name.map_or_default(|tag| SharedString::from(&tag.name));
            self.offer_undo(
                id,
                text_with("tag.renamed", "name", &name),
                vec![change],
                window,
                cx,
            );
        }
        true
    }

    fn recolor(&mut self, color: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing.as_ref().map(|editing| editing.id) else {
            return;
        };
        let Some(change) = self.change(cx, |data| data.recolor_tag(id, color)) else {
            return;
        };
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.colors.push(change);
        let (name, colors) = (editing.name.clone(), editing.colors.clone());
        let words = text_with("tag.recolored", "name", &name);
        self.offer_undo(id, words, colors, window, cx);
    }

    fn merge(&mut self, id: TagId, into: TagId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let (Some(from), Some(to)) = (data.tag(id), data.tag(into)) else {
            return;
        };
        let words = text_with_all("tag.merged", &[("name", &from.name), ("into", &to.name)]);
        self.editing = None;
        if let Some(change) = self.change(cx, |data| data.merge_tags(id, into)) {
            self.rest_on(into, window, cx);
            self.offer_undo(id, words, vec![change], window, cx);
        }
    }

    fn delete(&mut self, id: TagId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let used = data.used_tags();
        let Some(ix) = used.iter().position(|tag| tag.id == id) else {
            return;
        };
        let words = text_with("tag.deleted", "name", &used[ix].name);
        let near = used.get(ix + 1).or_else(|| used.get(ix.checked_sub(1)?));
        let near = near.map(|tag| tag.id);
        self.editing = None;
        if let Some(change) = self.change(cx, |data| data.delete_tag(id)) {
            match near {
                Some(near) => self.rest_on(near, window, cx),
                None => window.focus(&self.focus, cx),
            }
            self.offer_undo(id, words, vec![change], window, cx);
        }
    }

    fn change(
        &self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace) -> Option<TagChange>,
    ) -> Option<TagChange> {
        self.workspace.update(cx, |workspace, cx| {
            let change = change(workspace)?;
            cx.notify();
            Some(change)
        })
    }

    fn offer_undo(
        &self,
        id: TagId,
        words: SharedString,
        changes: Vec<TagChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (workspace, manager) = (self.workspace.clone(), cx.weak_entity());
        let undo = notice(move || words.clone())
            .id1::<TagChanged>(("tag-changed", id.0))
            .action(undo_button("undo-tag", move |window, cx| {
                // An error means the manager closed, which forgets them anyway.
                _ = manager.update(cx, |manager, _| {
                    if let Some(editing) = &mut manager.editing {
                        editing.colors.clear();
                    }
                });
                let is_back = workspace.update(cx, |workspace, cx| {
                    let mut is_back = true;
                    for change in changes.iter().rev() {
                        is_back &= workspace.undo_tag_change(*change);
                    }
                    cx.notify();
                    is_back
                });
                if !is_back {
                    let sorry = notice(|| text("tag.not_back")).autohide(true);
                    window.push_notification(sorry, cx);
                }
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    fn render_row(&self, tag: &Tag, uses: usize, cx: &Context<Self>) -> AnyElement {
        let id = tag.id;
        let theme = cx.theme();
        let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
        let editing = self.editing.as_ref().filter(|editing| editing.id == id);
        let count = text_count("tag.one_uses", "tag.count_uses", uses as u64);
        let chevron = if editing.is_some() {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };
        let header = h_flex()
            .id(("tag-row", id.0))
            .test_support()
            .role(Role::Button)
            .aria_label(format!("{}, {count}", tag.name))
            .aria_expanded(editing.is_some())
            .map(|row| {
                if self.resting == Some(id) {
                    row.track_focus(&self.row_focus)
                } else {
                    row.focusable()
                }
            })
            .tab_index(0)
            .h(rems(2.75))
            .px_3()
            .gap_3()
            .rounded(rems(0.75))
            .border_1()
            .border_color(theme.transparent)
            .focus_visible(move |row| row.border_color(ring))
            .cursor_pointer()
            .when(editing.is_none(), |row| row.hover(move |row| row.bg(hover)))
            .on_click(cx.listener(move |this, _, window, cx| this.toggle(id, window, cx)))
            .child(div().flex_1().min_w_0().flex().child(tag_pill(tag, cx)))
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(count),
            )
            .child(Icon::new(chevron).xsmall().text_color(muted));
        v_flex()
            .rounded(rems(0.75))
            .when(editing.is_some(), |row| row.bg(theme.muted))
            .child(header)
            .children(editing.map(|editing| self.render_editing(tag, editing, cx)))
            .into_any_element()
    }

    fn render_editing(
        &self,
        tag: &Tag,
        editing: &Editing,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = tag.id;
        let typed = editing.field.read(cx).value();
        let checked = self.workspace.read(cx).check_tag_rename(id, &typed);
        let problem = match checked {
            Err(NameProblem::Taken) => Some("tag.taken"),
            Err(NameProblem::TooLong) => Some("tag.too_long"),
            Err(NameProblem::NotAllowed) => Some("name.not_allowed"),
            Err(NameProblem::Missing) if editing.is_missing => Some("tag.missing"),
            _ => None,
        };
        v_flex()
            .px_3()
            .pt_1()
            .pb_3()
            .gap_3()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        soft_input(&editing.field, cx)
                            .bg(cx.theme().background)
                            .aria_label(text("tag.name")),
                    )
                    .children(problem.map(|problem| {
                        div()
                            .type_meta()
                            .text_color(cx.theme().danger)
                            .child(text(problem))
                    })),
            )
            .child(Self::render_colors(tag, cx))
            .child(self.render_actions(id, cx))
    }

    fn render_colors(tag: &Tag, cx: &Context<Self>) -> impl IntoElement + use<> {
        let chosen = tag.color % COLORS;
        let manager = cx.weak_entity();
        let options = (0..COLORS).map(|color| {
            let tint = app_tokens(cx).pastel(color);
            let manager = manager.clone();
            Radio::new(("tag-color", color))
                .accessibility_label(text(&format!("tag.color_{color}")))
                .checked(color == chosen)
                .on_change(move |_, _, window, cx| {
                    // An error means the manager closed.
                    _ = manager.update(cx, |this, cx| this.recolor(color, window, cx));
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
        RadioGroup::new("tag-colors")
            .aria_label(text("tag.color"))
            .axis(Axis::Horizontal)
            .flex()
            .flex_wrap()
            .gap_3()
            .children(options)
    }

    fn render_actions(&self, id: TagId, cx: &Context<Self>) -> impl IntoElement + use<> {
        let used = self.workspace.read(cx).used_tags().into_iter();
        let others: Vec<_> = used
            .filter(|tag| tag.id != id)
            .map(|tag| (tag.id, SharedString::from(&tag.name)))
            .collect();
        let manager = cx.weak_entity();
        h_flex()
            .flex_wrap()
            .ml(rems(-0.5))
            .gap_1()
            .when(!others.is_empty(), |actions| {
                actions.child(
                    Button::new("merge-tag")
                        .ghost()
                        .icon(AppIcon::Merge)
                        .label(text("tag.merge"))
                        .dropdown_menu(move |menu, _, _| {
                            let menu = menu.max_h(px(288.)).scrollable(true);
                            others.iter().fold(menu, |menu, (into, name)| {
                                let (manager, into) = (manager.clone(), *into);
                                menu.item(PopupMenuItem::new(name.clone()).on_click(
                                    move |_, window, cx| {
                                        merge_after_menu(&manager, (id, into), window, cx);
                                    },
                                ))
                            })
                        }),
                )
            })
            .child(
                Button::new("delete-tag")
                    .ghost()
                    .icon(AppIcon::Trash)
                    .label(text("tag.delete"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.delete(id, window, cx);
                    })),
            )
    }
}

/// The menu first gives the keyboard back to its button, which is then gone.
fn merge_after_menu(
    manager: &WeakEntity<TagManager>,
    (id, into): (TagId, TagId),
    window: &mut Window,
    cx: &mut App,
) {
    // An error means the manager closed.
    _ = manager.update(cx, |_, cx| {
        cx.defer_in(window, move |_, window, cx| {
            cx.defer_in(window, move |this, window, cx| {
                this.merge(id, into, window, cx);
            });
        });
    });
}

impl Render for TagManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let uses = self.workspace.read(cx).tag_uses();
        let is_empty = uses.is_empty();
        let rows: Vec<_> = uses
            .into_iter()
            .map(|(tag, uses)| self.render_row(tag, uses, cx))
            .collect();
        v_flex()
            .id("tag-manager")
            .test_support()
            .key_context(MANAGER_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseTag, window, cx| this.close(window, cx)))
            .gap_1()
            .children(rows)
            .when(is_empty, |list| {
                list.child(
                    div()
                        .px_3()
                        .type_row()
                        .text_color(cx.theme().muted_foreground)
                        .child(text("tag.none_yet")),
                )
            })
    }
}
