//! What belongs to one project alone: its statuses, its fields, and its
//! templates. The application shows it in a dialog.

mod fields;
mod stages;
mod templates;

pub use templates::template_words;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{ActiveTheme, Icon, IconName, Sizable, h_flex, input::InputState, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Capability, FieldId, FieldKind, NameProblem, OptionId, ProjectId, SetupChange, StageId,
    TaskStatus, TemplateId, Workspace,
};
use inupm_ui::{TypeScale, soft_input, stage_label, status_label, switch_option, text, text_with};

use crate::{CloseTag, tag_manager::MANAGER_CONTEXT, undo::offer_setup_undo};

/// Around the whole page, next to the context that Escape listens to.
pub(crate) const SETUP_CONTEXT: &str = "ProjectSetup";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Stages,
    Fields,
    Templates,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupEvent {
    /// Make tasks from a template.
    Use(TemplateId),
}

/// One row, whatever section it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Stage(StageId),
    Field(FieldId),
    Template(TemplateId),
}

/// The row that is unfolded.
struct Editing {
    item: Item,
    /// The name as the workspace has it.
    name: SharedString,
    field: Entity<InputState>,
    /// Someone tried to go on without a name.
    is_missing: bool,
    /// Colours tried since the row opened. They go back at once.
    colors: Vec<SetupChange>,
    _subscription: Subscription,
}

/// The line at the end that adds something.
struct Adding {
    name: Entity<InputState>,
    is_missing: bool,
    stage: TaskStatus,
    field: FieldKind,
}

/// The line that adds a choice to a field, or renames one.
struct Choosing {
    name: Entity<InputState>,
    renamed: Option<OptionId>,
}

pub struct ProjectSetup {
    workspace: Entity<Workspace>,
    project: ProjectId,
    section: Section,
    editing: Option<Editing>,
    adding: Adding,
    choosing: Choosing,
    /// The row that has the keyboard.
    resting: Option<Item>,
    row_focus: FocusHandle,
    rows: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<SetupEvent> for ProjectSetup {}

impl Focusable for ProjectSetup {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ProjectSetup {
    pub fn new(
        workspace: Entity<Workspace>,
        project: ProjectId,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let option =
            cx.new(|cx| InputState::new(window, cx).placeholder(text("field.option_hint")));
        let subscriptions = [
            cx.observe_in(&workspace, window, Self::follow),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add(window, cx),
                InputEvent::Change => {
                    this.adding.is_missing = false;
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe_in(&option, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save_option(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
        ];
        let mut this = Self {
            workspace,
            project,
            section,
            editing: None,
            adding: Adding {
                name,
                is_missing: false,
                stage: TaskStatus::InProgress,
                field: FieldKind::Text,
            },
            choosing: Choosing {
                name: option,
                renamed: None,
            },
            resting: None,
            row_focus: cx.focus_handle(),
            rows: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.show(section, window, cx);
        this
    }

    fn show(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.save_name(window, cx);
        self.section = section;
        self.editing = None;
        self.resting = None;
        self.adding.is_missing = false;
        let hint = match section {
            Section::Stages => "stage.new_hint",
            Section::Fields | Section::Templates => "field.new_hint",
        };
        self.adding.name.update(cx, |name, cx| {
            name.set_value("", window, cx);
            name.set_placeholder(text(hint), window, cx);
        });
        cx.notify();
    }

    fn name_of(item: Item, data: &Workspace) -> Option<SharedString> {
        match item {
            Item::Stage(id) => {
                let stage = data.stage(id).filter(|_| data.is_stage_live(id));
                stage.map(stage_label)
            }
            Item::Field(id) => {
                let field = data.field(id).filter(|_| data.is_field_live(id));
                field.map(|field| (&field.name).into())
            }
            Item::Template(id) => data.template(id).map(|it| (&it.name).into()),
        }
    }

    fn check_name(&self, item: Item, typed: &str, data: &Workspace) -> Result<String, NameProblem> {
        match item {
            Item::Stage(id) => {
                let label = |kind| status_label(kind).to_string();
                data.check_stage_name(self.project, typed, Some(id), label)
            }
            Item::Field(id) => data.check_field_name(self.project, typed, Some(id)),
            Item::Template(id) => data.check_template_name(self.project, typed, Some(id)),
        }
    }

    /// Keeps the open row in step with changes from elsewhere, such as an undo.
    fn follow(&mut self, _: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(item) = self.editing.as_ref().map(|editing| editing.item) else {
            return;
        };
        let name = Self::name_of(item, self.workspace.read(cx));
        let Some(name) = name else {
            self.editing = None;
            return;
        };
        if let Some(editing) = &mut self.editing
            && editing.name != name
        {
            editing.name = name.clone();
            let field = editing.field.clone();
            field.update(cx, |field, cx| field.set_value(name, window, cx));
        }
    }

    fn toggle(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let mut open = self.editing.iter();
        let was_open = open.any(|editing| editing.item == item);
        self.save_name(window, cx);
        self.editing = None;
        self.stop_renaming_option(window, cx);
        self.rest_on(item, window, cx);
        if was_open {
            return;
        }
        let Some(name) = Self::name_of(item, self.workspace.read(cx)) else {
            return;
        };
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("name.label"))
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
            item,
            name,
            field,
            is_missing: false,
            colors: Vec::new(),
            _subscription: subscription,
        });
        self.reveal(item, cx);
        cx.notify();
    }

    /// Scrolls to a row that opened or is new.
    fn reveal(&self, item: Item, cx: &App) {
        let items = self.items(self.workspace.read(cx));
        if let Some(ix) = items.iter().position(|other| *other == item) {
            self.rows.scroll_to_item(ix);
        }
    }

    fn rest_on(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        self.resting = Some(item);
        window.focus(&self.row_focus, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.choosing.renamed.is_some() {
            self.stop_renaming_option(window, cx);
            return;
        }
        // What was typed is dropped, so leaving the field must not save it.
        self.restore_name(window, cx);
        match self.editing.take() {
            Some(editing) => self.rest_on(editing.item, window, cx),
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

    /// Whether the typed name is now the name of the row.
    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(editing) = &self.editing else {
            return true;
        };
        let (item, typed) = (editing.item, editing.field.read(cx).value());
        // A status that was never renamed keeps following the language.
        if typed.trim() == &*editing.name {
            return true;
        }
        let Ok(name) = self.check_name(item, &typed, self.workspace.read(cx)) else {
            return false;
        };
        let renamed = self.workspace.update(cx, |data, cx| {
            cx.notify();
            match item {
                Item::Stage(id) => data.rename_stage(id, &name),
                Item::Field(id) => data.rename_field(id, &name),
                Item::Template(id) => data.rename_template(id, &name),
            }
        });
        let Ok(change) = renamed else {
            return false;
        };
        let words = text_with("project.renamed", "name", &name);
        self.offer_undo(words, change.into_iter().collect(), window, cx);
        true
    }

    fn change(
        &self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace) -> Option<SetupChange>,
    ) -> Option<SetupChange> {
        self.workspace.update(cx, |workspace, cx| {
            let change = change(workspace)?;
            cx.notify();
            Some(change)
        })
    }

    /// Deletes a row and goes on from the one next to it.
    fn delete(
        &mut self,
        item: Item,
        window: &mut Window,
        cx: &mut Context<Self>,
        delete: impl FnOnce(&mut Workspace) -> Option<SetupChange>,
    ) {
        let data = self.workspace.read(cx);
        let Some(name) = Self::name_of(item, data) else {
            return;
        };
        let items = self.items(data);
        let near = items
            .iter()
            .position(|other| *other == item)
            .and_then(|ix| {
                let next = items.get(ix + 1);
                next.or_else(|| items.get(ix.checked_sub(1)?)).copied()
            });
        // Leaving the field must not rename what is about to go.
        self.restore_name(window, cx);
        self.editing = None;
        if let Some(change) = self.change(cx, delete) {
            match near {
                Some(near) => self.rest_on(near, window, cx),
                None => window.focus(&self.focus, cx),
            }
            let words = text_with("project.deleted", "name", &name);
            self.offer_undo(words, vec![change], window, cx);
        }
    }

    fn offer_undo(
        &self,
        words: SharedString,
        changes: Vec<SetupChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        // This page listens to the workspace, so its own update ends first.
        window.defer(cx, move |window, cx| {
            offer_setup_undo(&workspace, words, changes, window, cx);
        });
    }

    /// The rows of the section, in display order.
    fn items(&self, data: &Workspace) -> Vec<Item> {
        match self.section {
            Section::Stages => {
                let stages = data.stages(self.project);
                stages.map(|stage| Item::Stage(stage.id)).collect()
            }
            Section::Fields => {
                let fields = data.fields(self.project);
                fields.map(|field| Item::Field(field.id)).collect()
            }
            Section::Templates => {
                let templates = data.templates(self.project);
                templates.map(|it| Item::Template(it.id)).collect()
            }
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.section {
            Section::Stages => self.add_stage(window, cx),
            Section::Fields => self.add_field(window, cx),
            Section::Templates => {}
        }
    }

    // Drawing

    fn render_sections(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let sections = [
            (
                "setup-stages",
                "stage.title",
                AppIcon::CircleDot,
                Section::Stages,
            ),
            (
                "setup-fields",
                "field.title",
                AppIcon::TextCursorInput,
                Section::Fields,
            ),
            (
                "setup-templates",
                "template.many",
                AppIcon::LayoutTemplate,
                Section::Templates,
            ),
        ];
        let has_templates = self.workspace.read(cx).offers(Capability::Templates);
        let sections = sections.into_iter();
        let sections = sections.filter(|it| it.3 != Section::Templates || has_templates);
        let options = sections.map(|(id, label, icon, section)| {
            switch_option(
                id,
                text(label),
                icon,
                self.section == section,
                true,
                cx,
                cx.listener(move |this, _, window, cx| this.show(section, window, cx)),
            )
            .into_any_element()
        });
        h_flex().child(
            h_flex()
                .id("setup-sections")
                .role(Role::TabList)
                .p(rems(0.1875))
                .gap(rems(0.1875))
                .rounded(rems(0.8125))
                .bg(cx.theme().tab_bar_segmented)
                .children(options),
        )
    }

    /// A row that unfolds, with what is inside while it is open.
    fn render_row(
        &self,
        (item, id): (Item, u64),
        face: AnyElement,
        name: SharedString,
        meta: SharedString,
        open: impl FnOnce(&Editing) -> Div,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
        let editing = self.editing.as_ref().filter(|it| it.item == item);
        let chevron = if editing.is_some() {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };
        let header = h_flex()
            .id(("setup-row", id))
            .test_support()
            .role(Role::Button)
            .aria_label(format!("{name}, {meta}"))
            .aria_expanded(editing.is_some())
            .map(|row| {
                if self.resting == Some(item) {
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
            .on_click(cx.listener(move |this, _, window, cx| this.toggle(item, window, cx)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(rems(1.25))
                    .child(face),
            )
            .child(div().flex_1().min_w_0().truncate().type_row().child(name))
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(meta),
            )
            .child(Icon::new(chevron).xsmall().text_color(muted));
        v_flex()
            .rounded(rems(0.75))
            .when(editing.is_some(), |row| row.bg(theme.muted))
            .child(header)
            .children(
                editing.map(|editing| open(editing).px_3().pt_1().pb_3().flex().flex_col().gap_3()),
            )
            .into_any_element()
    }

    /// The name of the open row, with what is wrong about it.
    fn render_name(&self, editing: &Editing, cx: &Context<Self>) -> impl IntoElement + use<> {
        let typed = editing.field.read(cx).value();
        let checked = self.check_name(editing.item, &typed, self.workspace.read(cx));
        v_flex()
            .gap_1p5()
            .child(
                soft_input(&editing.field, cx)
                    .bg(cx.theme().background)
                    .aria_label(text("name.label")),
            )
            .children(problem_note(checked.err(), editing.is_missing, cx))
    }
}

/// Rows scroll once there are many.
fn scrolling<E: StatefulInteractiveElement>(rows: E, scroll: &ScrollHandle) -> E {
    rows.overflow_y_scroll().track_scroll(scroll)
}

/// What is wrong about a name. An empty one counts only once someone tried to
/// go on with it.
fn problem_note(
    problem: Option<NameProblem>,
    is_missing: bool,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let words = match problem? {
        NameProblem::Taken => "name.taken",
        NameProblem::TooLong => "name.too_long",
        NameProblem::NotAllowed => "name.not_allowed",
        NameProblem::Missing if is_missing => "name.missing",
        NameProblem::Missing => return None,
    };
    Some(
        div()
            .type_meta()
            .text_color(cx.theme().danger)
            .child(text(words)),
    )
}

impl Render for ProjectSetup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (hint, body) = match self.section {
            Section::Stages => ("stage.hint", self.render_stages(cx)),
            Section::Fields => ("field.hint", self.render_fields(cx)),
            Section::Templates => ("template.hint", self.render_templates(cx)),
        };
        v_flex()
            .id("project-setup")
            .test_support()
            .key_context(format!("{SETUP_CONTEXT} {MANAGER_CONTEXT}").as_str())
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseTag, window, cx| this.close(window, cx)))
            .map(|page| Self::listen_for_moves(page, cx))
            // The dialog keeps its size from one section to the next.
            .min_h(rems(23.))
            .pt_2()
            .gap_5()
            .child(self.render_sections(cx))
            .child(
                div()
                    .type_row()
                    .text_color(cx.theme().muted_foreground)
                    .child(text(hint)),
            )
            .child(body)
    }
}
