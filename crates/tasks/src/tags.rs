//! Tags as they look on a task, and the list that puts them there.

use std::rc::Rc;

use gpui_kit::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::{FocusTrapElement, input::InputEvent},
    component::{
        ActiveTheme, Icon, IconName, Sizable, h_flex, input::InputState, live_region::LiveRegion,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{NameProblem, Permission, Query, Tag, TagId, Workspace, check_tag_name};
use inupm_ui::{Elevation, TypeScale, app_tokens, soft_input, text, text_with};

use crate::{
    CloseTags, NextTag, PreviousTag, ToggleTag, menus::Floating, tag_manager::open_tag_manager,
};

pub(crate) const TAGS_CONTEXT: &str = "TagPicker";

/// The name on a pastel. The colour only tells tags apart at a glance.
pub fn tag_pill(tag: &Tag, cx: &App) -> impl IntoElement + use<> {
    pastel_pill((&tag.name).into(), tag.color, cx)
}

pub(crate) fn pastel_pill(name: SharedString, color: u64, cx: &App) -> impl IntoElement + use<> {
    let tint = app_tokens(cx).pastel(color);
    div()
        .min_w_0()
        .max_w(rems(9.))
        .px_2()
        .py(rems(0.125))
        .rounded_full()
        .bg(tint.fill)
        .text_color(tint.ink)
        .type_meta()
        .truncate()
        .child(name)
}

/// The first tags of a task, and how many more there are.
pub fn tag_pills(ids: &[TagId], limit: usize, data: &Workspace, cx: &App) -> Option<gpui_kit::Div> {
    let more = ids.len().saturating_sub(limit);
    let shown = ids.iter().take(limit).filter_map(|id| data.tag(*id));
    (!ids.is_empty()).then(|| {
        h_flex()
            .min_w_0()
            .gap_1()
            .children(shown.map(|tag| tag_pill(tag, cx)))
            .when(more > 0, |tags| {
                tags.child(
                    div()
                        .flex_none()
                        .type_meta()
                        .tabular()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("+{more}")),
                )
            })
    })
}

/// The names of tags, for labels that are read aloud.
pub fn tag_names(ids: &[TagId], data: &Workspace) -> String {
    let names = ids.iter().filter_map(|id| data.tag(*id));
    names.map(|tag| &*tag.name).collect::<Vec<_>>().join(", ")
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Tag(TagId),
    /// What was typed is not a tag yet.
    New(SharedString),
    /// Leads to the manager.
    Manage,
}

type Pick = Rc<dyn Fn(TagId, bool, &mut Window, &mut App)>;

/// Puts any number of tags on a task and takes them off, and makes new ones.
/// It stays open until someone leaves it.
pub struct TagPicker {
    workspace: Entity<Workspace>,
    chosen: Vec<TagId>,
    pick: Pick,
    field: Entity<InputState>,
    rows: Vec<Row>,
    active: usize,
    is_too_long: bool,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for TagPicker {}

impl Focusable for TagPicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TagPicker {
    /// Opens the list below a point. `pick` hears of every tag that is put on
    /// or taken off.
    pub fn open<V: 'static>(
        at: Point<Pixels>,
        workspace: Entity<Workspace>,
        chosen: Vec<TagId>,
        home: FocusHandle,
        window: &mut Window,
        cx: &mut Context<V>,
        (clear, pick): (
            fn(&mut V),
            impl Fn(TagId, bool, &mut Window, &mut App) + 'static,
        ),
    ) -> Floating {
        let picker = cx.new(|cx| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("tag.find")));
            let focus = cx.focus_handle();
            let subscriptions = [
                cx.subscribe(&field, |this: &mut Self, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.active = 0;
                        this.arrange(cx);
                        this.scroll.scroll_to_item(0);
                    }
                }),
                cx.on_focus_out(&focus, window, |_, _, window, cx| {
                    if window.is_window_active() {
                        cx.emit(DismissEvent);
                    }
                }),
            ];
            let mut this = Self {
                workspace,
                chosen,
                pick: Rc::new(pick),
                field,
                rows: Vec::new(),
                active: 0,
                is_too_long: false,
                scroll: ScrollHandle::new(),
                focus,
                _subscriptions: subscriptions,
            };
            this.arrange(cx);
            this
        });
        let field = picker.read(cx).field.clone();
        let floating = Floating::open(at, picker, window, cx, home, clear);
        field.update(cx, |field, cx| field.focus(window, cx));
        floating
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let typed = self.field.read(cx).value();
        let typed = typed.split_whitespace().collect::<Vec<_>>().join(" ");
        let query = Query::new(&typed);
        let data = self.workspace.read(cx);
        let mut tags = data.used_tags();
        // A tag that was just made or taken off stays in reach.
        for row in &self.rows {
            if let Row::Tag(id) = row {
                tags.extend(data.tag(*id));
            }
        }
        tags.extend(self.chosen.iter().filter_map(|id| data.tag(*id)));
        let key = typed.to_lowercase();
        // What was typed in full comes first, where Enter takes it.
        tags.sort_by_key(|tag| {
            let name = tag.name.to_lowercase();
            (name != key, name, tag.id)
        });
        tags.dedup_by_key(|tag| tag.id);
        let is_exact = |tag: &Tag| tag.name.to_lowercase() == key;
        let is_known = tags.first().is_some_and(|tag| is_exact(tag));
        // A name without letters has nothing to score.
        let found = tags
            .into_iter()
            .filter(|tag| typed.is_empty() || is_exact(tag) || query.score(&tag.name).is_some());
        let mut rows: Vec<_> = found.map(|tag| Row::Tag(tag.id)).collect();
        self.is_too_long = check_tag_name(&typed) == Err(NameProblem::TooLong);
        if !typed.is_empty() && !is_known && !self.is_too_long {
            rows.push(Row::New(typed.into()));
        }
        if key.is_empty() && !rows.is_empty() && data.may(Permission::SetUpProjects) {
            rows.push(Row::Manage);
        }
        self.rows = rows;
        self.active = self.active.min(self.rows.len().saturating_sub(1));
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        self.active = if forward {
            (self.active + 1).min(last)
        } else {
            self.active.saturating_sub(1)
        };
        self.scroll.scroll_to_item(self.active);
        cx.notify();
    }

    /// Puts the tag of a row on the task, or takes it off. The field is ready
    /// for the next one.
    fn toggle(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        if *row == Row::Manage {
            let workspace = self.workspace.clone();
            cx.emit(DismissEvent);
            // The dialog gives the keyboard back to what has it by then.
            window.defer(cx, |window, cx| {
                window.defer(cx, |window, cx| open_tag_manager(workspace, window, cx));
            });
            return;
        }
        let typed = self.field.read(cx).value();
        let id = self.workspace.update(cx, |workspace, _| match row {
            Row::New(name) => workspace.tag_named(name).ok(),
            // A forgotten tag that is typed again takes the new spelling.
            Row::Tag(id) if !self.chosen.contains(id) && is_named(*id, &typed, workspace) => {
                workspace.tag_named(&typed).ok()
            }
            Row::Tag(id) => Some(*id),
            Row::Manage => None,
        });
        let Some(id) = id else {
            return;
        };
        let is_chosen = !self.chosen.contains(&id);
        if is_chosen {
            self.chosen.push(id);
        } else {
            self.chosen.retain(|other| *other != id);
        }
        let pick = self.pick.clone();
        pick(id, is_chosen, window, cx);
        self.field.update(cx, |field, cx| {
            field.set_value("", window, cx);
            field.focus(window, cx);
        });
        self.arrange(cx);
        let place = self.rows.iter().position(|row| *row == Row::Tag(id));
        self.active = place.unwrap_or(0);
        self.scroll.scroll_to_item(self.active);
    }

    /// What a row says, also to someone who cannot see it.
    fn label(row: &Row, data: &Workspace) -> SharedString {
        match row {
            Row::Tag(id) => data
                .tag(*id)
                .map_or_default(|tag| SharedString::from(&tag.name)),
            Row::New(name) => text_with("tag.create", "name", name),
            Row::Manage => text("tag.manage"),
        }
    }

    /// The label with whether the tag is chosen.
    fn spoken(&self, row: &Row, data: &Workspace) -> SharedString {
        let label = Self::label(row, data);
        match row {
            Row::Tag(id) if self.chosen.contains(id) => text_with("tag.chosen", "name", &label),
            _ => label,
        }
    }

    fn render_row(&self, ix: usize, row: &Row, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let theme = cx.theme();
        let (hover, muted) = (theme.list_hover, theme.muted_foreground);
        let label = Self::label(row, data);
        let (id, is_chosen) = match row {
            Row::Tag(id) => (("tag", id.0), self.chosen.contains(id)),
            Row::New(_) => (("new-tag", 0), false),
            Row::Manage => (("manage-tags", 0), false),
        };
        h_flex()
            .id(id)
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(label.clone())
            .aria_selected(is_chosen)
            .flex_none()
            .w_full()
            .h(rems(2.25))
            .px_2()
            .gap_2()
            .rounded(rems(0.625))
            .cursor_pointer()
            .type_row()
            .map(|item| {
                if ix == self.active {
                    item.bg(theme.list_active)
                } else {
                    item.hover(move |style| style.bg(hover))
                }
            })
            // The field keeps the keyboard.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, window, cx| this.toggle(ix, window, cx)))
            .map(|item| match row {
                Row::Tag(id) => item.children(data.tag(*id).map(|tag| tag_pill(tag, cx))),
                Row::New(_) => item
                    .child(Icon::new(IconName::Plus).small().text_color(muted))
                    .child(div().min_w_0().truncate().child(label)),
                Row::Manage => item.child(div().text_color(muted).child(label)),
            })
            .child(div().flex_1())
            .when(is_chosen, |item| {
                item.child(Icon::new(IconName::Check).small().text_color(muted))
            })
    }
}

/// Whether a tag has the name that was typed, whatever the capitals.
fn is_named(id: TagId, typed: &str, data: &Workspace) -> bool {
    data.tag(id)
        .is_some_and(|tag| tag.name.to_lowercase() == typed.trim().to_lowercase())
}

impl Render for TagPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .map(|(ix, row)| self.render_row(ix, row, cx).into_any_element())
            .collect();
        // It stays in sight below the list.
        let manage = (self.rows.last() == Some(&Row::Manage)).then(|| rows.pop());
        let data = self.workspace.read(cx);
        let active = self
            .rows
            .get(self.active)
            .map_or_default(|row| self.spoken(row, data));
        let theme = cx.theme();
        let note = if self.is_too_long {
            Some((text("tag.too_long"), theme.danger))
        } else if rows.is_empty() {
            Some((text("tag.none"), theme.muted_foreground))
        } else {
            None
        };
        // The keyboard stays in the field, so this is all that is read aloud.
        let spoken = match &note {
            Some((note, _)) => note.clone(),
            None => active,
        };
        v_flex()
            .focus_trap("tag-picker", &self.focus)
            .test_support()
            .key_context(TAGS_CONTEXT)
            .role(Role::Dialog)
            .aria_label(text("tag.title"))
            .occlude()
            .on_action(cx.listener(|this, _: &NextTag, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousTag, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleTag, window, cx| {
                this.toggle(this.active, window, cx);
            }))
            .on_action(cx.listener(|_, _: &CloseTags, _, cx| cx.emit(DismissEvent)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
            .relative()
            .w(rems(17.))
            .p_2()
            .gap_2()
            .rounded(rems(1.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .floating(cx)
            .child(
                soft_input(&self.field, cx)
                    .aria_label(text("tag.find"))
                    .prefix(
                        Icon::new(AppIcon::Tag)
                            .small()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .child(
                LiveRegion::new("tag-choice", spoken)
                    .absolute()
                    .size_0()
                    .overflow_hidden(),
            )
            .children(note.map(|(note, color)| {
                div()
                    .px_2()
                    .py_1()
                    .type_meta()
                    .text_color(color)
                    .child(note)
            }))
            .when(!rows.is_empty(), |picker| {
                picker.child(
                    v_flex()
                        .id("tag-list")
                        .role(Role::ListBox)
                        .aria_label(text("tag.title"))
                        .max_h(rems(15.75))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .children(rows),
                )
            })
            .children(manage.flatten().map(|manage| {
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(manage)
            }))
    }
}
