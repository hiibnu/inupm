//! Everything about one task, in the right panel.

mod actions;
mod approvals;
mod archived;
mod comments;
mod fields;
mod files;
mod handoff;
mod history;
mod passages;
mod properties;
mod relations;
mod repeat;
mod step_details;
mod step_moves;
mod steps;
mod subtasks;
mod talk;

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext, Context, DragMoveEvent, ElementId, Entity, FocusHandle, Focusable,
    FontWeight, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    WeakEntity, Window, actions,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputState, Textarea, TextareaState},
        menu::{DropdownMenu, PopupMenu},
        v_flex,
    },
    div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_chat::{Composer, ComposerEvent, MessageText, mentionable};
use inupm_domain::{
    Capability, CommentId, DraftPlace, Member, StepId, StepMove, TalkPlace, Task, TaskId, Workspace,
};
use inupm_tasks::{
    Calendar, ChangeDue, ChangeOwner, ChangePriority, ChangeRepeat, ChangeStatus, ChangeTags,
    CreateTask, DETAILS_CONTEXT, DateField, EditDescription, MoveTask, Spot, TagPicker, TaskAction,
    menus::{self, Floating, Property, close_on_scroll},
};
use inupm_ui::{Returns, Sight, Tools, TypeScale, files::drop_area, soft_input, text, typing_line};

use crate::Shell;
use fields::{FieldEditor, FieldPlace};
use history::Extent;
use passages::{Passage, PassageEditor};
pub(crate) use relations::relation_label;
use step_moves::{DraggedStep, Gap};
use steps::StepEditor;

actions!(
    task_panel,
    [
        CancelTitle,
        CancelStep,
        CancelField,
        CancelStepDrag,
        ToggleStep,
        MoveStepUp,
        MoveStepDown,
        ChooseStepOwner,
        ChooseStepDue,
        AnswerComment,
        StopAnswering,
        EditEntry,
        DeleteEntry
    ]
);

const TITLE_CONTEXT: &str = "TaskTitle";
/// Around one step or comment, active while the keyboard is on one of its
/// controls.
const STEP_CONTEXT: &str = "TaskEntry TaskStep";
const COMMENT_CONTEXT: &str = "TaskEntry TaskComment";

pub fn init(cx: &mut App) {
    // More specific than the bindings of the field itself.
    let title = Some("TaskTitle > Input");
    let entry = Some("TaskEntry && !PopupMenu");
    let step = Some("TaskStep && !PopupMenu");
    cx.bind_keys([
        KeyBinding::new("escape", CancelTitle, title),
        KeyBinding::new("escape", CancelStep, Some("StepEditor > Input")),
        KeyBinding::new("escape", CancelField, Some("FieldEditor > Input")),
        KeyBinding::new("space", ToggleStep, Some("StepFace")),
        KeyBinding::new("alt-up", MoveStepUp, step),
        KeyBinding::new("alt-down", MoveStepDown, step),
        KeyBinding::new("a", ChooseStepOwner, step),
        KeyBinding::new("d", ChooseStepDue, step),
        KeyBinding::new("escape", CancelStepDrag, step),
        KeyBinding::new(
            "r",
            AnswerComment,
            Some("TaskComment && !PopupMenu && !PopoverContent"),
        ),
        // Names that are offered close first.
        KeyBinding::new(
            "escape",
            StopAnswering,
            Some("Answering > (Input && !Mentioning && !EmojiPanel)"),
        ),
        KeyBinding::new("e", EditEntry, entry),
        KeyBinding::new("backspace", DeleteEntry, entry),
        KeyBinding::new("delete", DeleteEntry, entry),
    ]);
}

/// What the keys for one entry act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Step(StepId),
    Comment(CommentId),
}

/// Everything about one task, in the right panel.
pub struct TaskPanel {
    task: TaskId,
    workspace: Entity<Workspace>,
    shell: WeakEntity<Shell>,
    title: Entity<TextareaState>,
    /// The title that the field started from.
    known_title: Arc<str>,
    /// Fields that change a text where it stands. Several can be open, so
    /// nothing typed is lost by starting another.
    passages: HashMap<Passage, PassageEditor>,
    new_subtask: Entity<InputState>,
    new_step: Entity<InputState>,
    step_editor: Option<StepEditor>,
    /// Where a dragged step would land.
    gap: Option<Gap>,
    /// The last moves of one step, which go back together.
    latest_move: Option<StepMove>,
    /// The step or comment that has the keyboard through `entry_focus`, after
    /// a click on it or a change.
    resting: Option<Entry>,
    entry_focus: FocusHandle,
    /// Where the field of a step is, or the step that has the keyboard.
    entry_spot: Spot,
    comment: Entity<Composer>,
    /// The comment that the next one answers.
    answering: Option<CommentId>,
    /// Why files that were chosen for the task did not come along.
    file_problems: Vec<SharedString>,
    /// Where the button of each [`Property`] is, to open its menu from the
    /// keyboard.
    spots: [Spot; 5],
    menu: Option<Floating>,
    calendar: Option<Floating>,
    due_focus: FocusHandle,
    start_spot: Spot,
    start_focus: FocusHandle,
    repeat_spot: Spot,
    repeat_focus: FocusHandle,
    /// Where the value of each field of the project is.
    field_places: Vec<FieldPlace>,
    /// The text or number that is being changed.
    field_editor: Option<FieldEditor>,
    tags_spot: Spot,
    tags_focus: FocusHandle,
    tag_picker: Option<Floating>,
    /// The pointer went down while the list was open, so it is closing.
    closes_tags: bool,
    /// Its project was archived when the data changed last.
    was_fixed: bool,
    history: Extent,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: [Subscription; 5],
}

impl Focusable for TaskPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// For a task that has a window of its own.
impl Returns for TaskPanel {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let sight = Sight::of_part(0, &self.scroll);
        (sight.past > 0.).then_some(sight).into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        if let Some(sight) = sights.first() {
            sight.return_part(&self.scroll);
            cx.notify();
        }
    }
}

impl TaskPanel {
    pub fn new(
        task: TaskId,
        workspace: Entity<Workspace>,
        shell: WeakEntity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .submit_on_enter(true)
        });
        let new_step = cx.new(|cx| InputState::new(window, cx));
        let new_subtask = cx.new(|cx| InputState::new(window, cx));
        let comment = comment_field(task, &workspace, window, cx);
        let subscriptions = [
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow_task(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&title, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.save_title(window, cx);
                    this.focus.focus(window, cx);
                }
                InputEvent::Blur if window.is_window_active() => this.save_title(window, cx),
                // Only another application has the keyboard. The title is safe,
                // and the field stays as it is for whoever returns.
                InputEvent::Blur => {
                    let typed = this.title.read(cx).value();
                    this.edit(cx, |data, task| data.rename_task(task, &typed));
                }
                InputEvent::Focus => cx.notify(),
                InputEvent::Change => {}
            }),
            cx.subscribe_in(&new_step, window, |this, input, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let step = input.read(cx).value();
                    this.edit(cx, |data, task| data.add_step(task, &step));
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            }),
            cx.subscribe_in(&new_subtask, window, |this, input, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let title = input.read(cx).value();
                    this.edit(cx, |data, task| data.create_subtask(task, &title).is_some());
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            }),
            cx.subscribe_in(&comment, window, |this, _, event, window, cx| match event {
                ComposerEvent::Submitted(body, files) => {
                    let answers = this.answering.take();
                    this.edit(cx, |data, task| {
                        data.answer_comment_with(task, answers, body, files.clone())
                    });
                }
                ComposerEvent::EditLast => this.edit_last_comment(window, cx),
                // A comment has no time of its own.
                ComposerEvent::Cancelled
                | ComposerEvent::Later(_)
                | ComposerEvent::Run(_)
                | ComposerEvent::Writing(_) => {}
                ComposerEvent::ShowPicture(place, file) => {
                    this.show_picture(*place, *file, window, cx);
                }
            }),
        ];
        let mut this = Self {
            task,
            workspace,
            shell,
            title,
            known_title: "".into(),
            passages: HashMap::new(),
            new_subtask,
            new_step,
            step_editor: None,
            gap: None,
            latest_move: None,
            resting: None,
            entry_focus: cx.focus_handle(),
            entry_spot: Spot::default(),
            comment,
            answering: None,
            file_problems: Vec::new(),
            spots: std::array::from_fn(|_| Spot::default()),
            menu: None,
            calendar: None,
            due_focus: cx.focus_handle().tab_stop(true),
            start_spot: Spot::default(),
            start_focus: cx.focus_handle().tab_stop(true),
            repeat_spot: Spot::default(),
            repeat_focus: cx.focus_handle().tab_stop(true),
            field_places: Vec::new(),
            field_editor: None,
            tags_spot: Spot::default(),
            tags_focus: cx.focus_handle().tab_stop(true),
            tag_picker: None,
            closes_tags: false,
            was_fixed: false,
            history: Extent::default(),
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.follow_task(window, cx);
        this.refresh_text(window, cx);
        this
    }

    pub fn task(&self) -> TaskId {
        self.task
    }

    pub fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Whether closing this panel would lose something typed. A new comment is
    /// safe in the workspace.
    pub fn has_unsent_text(&self, cx: &App) -> bool {
        let fields = [&self.new_step, &self.new_subtask];
        let mut fields = fields.into_iter().map(|field| field.read(cx).value());
        let is_changing = |editor: &PassageEditor| editor.composer.read(cx).is_changed(cx);
        self.passages.values().any(is_changing) || fields.any(|it| !it.trim().is_empty())
    }

    /// Takes over what changed elsewhere, but never over something typed here.
    fn follow_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.workspace.read(cx).task(self.task) else {
            return;
        };
        let title = task.title.clone();
        if title != self.known_title {
            let is_typed = *self.title.read(cx).value() != *self.known_title;
            self.known_title = title;
            if !is_typed {
                self.reset_title(window, cx);
            }
        }
        self.follow_archived(window, cx);
        self.follow_passages(window, cx);
        self.follow_steps(window, cx);
        self.follow_answer(cx);
        self.follow_people(cx);
        self.follow_fields(cx);
    }

    /// The task may have become private, or no longer be.
    fn follow_people(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if self.comment.read(cx).can_mention() == data.is_private_task(self.task) {
            let people = people_to_mention(self.task, data);
            self.comment.update(cx, |field, cx| {
                field.set_people(people);
                cx.notify();
            });
        }
    }

    fn reset_title(&self, window: &mut Window, cx: &mut Context<Self>) {
        let title = SharedString::from(&self.known_title);
        self.title
            // `set_value` leaves the caret at the start, `insert` after the text.
            .update(cx, |field, cx| {
                field.set_value("", window, cx);
                field.insert(title, window, cx);
            });
        cx.notify();
    }

    /// Keeps what was typed in the fields that need no button.
    pub fn save_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_title(window, cx);
        self.save_step(cx);
        self.save_field(cx);
    }

    /// Keeps the title that was typed. A blank one returns to what it was.
    fn save_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.title.read(cx).value();
        if *typed == *self.known_title {
            cx.notify();
            return;
        }
        self.edit(cx, |data, task| data.rename_task(task, &typed));
        if let Some(task) = self.workspace.read(cx).task(self.task) {
            self.known_title = task.title.clone();
        }
        if typed == *self.known_title {
            cx.notify();
        } else {
            self.reset_title(window, cx);
        }
    }

    /// Gives the keyboard to a step or comment, so the next key can act on it.
    fn rest_on(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        if self.resting != Some(entry) {
            self.latest_move = None;
        }
        self.resting = Some(entry);
        self.entry_focus.focus(window, cx);
        cx.notify();
    }

    /// Scrolls until the step at `entry_spot` is visible. Its place is known
    /// only after the next frame is drawn.
    fn reveal_entry(window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, window, cx| {
                if let Some(bounds) = this.entry_spot.get() {
                    let rem = window.rem_size();
                    this.scroll_to(bounds.top() - rem, bounds.bottom() + rem, cx);
                }
            });
        });
    }

    /// Scrolls no further than needed to show what lies between two heights
    /// in the window.
    fn scroll_to(&self, top: Pixels, bottom: Pixels, cx: &mut Context<Self>) {
        let view = self.scroll.bounds();
        let by = if bottom > view.bottom() {
            view.bottom() - bottom
        } else if top < view.top() {
            view.top() - top
        } else {
            return;
        };
        self.scroll
            .set_offset(self.scroll.offset() + point(px(0.), by));
        cx.notify();
    }

    fn act(&self, action: TaskAction, window: &mut Window, cx: &mut Context<Self>) {
        let (shell, task) = (self.shell.clone(), self.task);
        // The shell reads this panel, so this update ends first.
        window.defer(cx, move |window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| shell.act_on_task(task, action, window, cx));
        });
    }

    fn unrelate(&self, other: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let (shell, task) = (self.shell.clone(), self.task);
        // The shell reads this panel, so this update ends first.
        window.defer(cx, move |window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| shell.unrelate(task, other, window, cx));
        });
    }

    /// Shows another task in place of this one.
    fn visit(shell: &WeakEntity<Shell>, task: TaskId, window: &mut Window, cx: &mut App) {
        let shell = shell.clone();
        // The shell reads this panel, so this update ends first.
        window.defer(cx, move |window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| shell.visit_task(task, window, cx));
        });
    }

    fn open_tags(&mut self, home: FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_archived(window, cx)
            || !self.workspace.read(cx).offers(Capability::TaskDetails)
        {
            return;
        }
        let (Some(button), Some(task)) = (
            self.tags_spot.get(),
            self.workspace.read(cx).task(self.task),
        ) else {
            return;
        };
        let (id, chosen) = (task.id, self.workspace.read(cx).tags_on(task));
        let workspace = self.workspace.clone();
        self.tag_picker = Some(TagPicker::open(
            button.bottom_left() + point(px(0.), px(4.)),
            self.workspace.clone(),
            chosen,
            home,
            window,
            cx,
            (
                |this: &mut Self| this.tag_picker = None,
                move |tag, is_tagged, _: &mut Window, cx: &mut App| {
                    menus::edit(&workspace, cx, |data| data.set_tagged(id, tag, is_tagged));
                },
            ),
        ));
        cx.notify();
    }

    fn choose(&mut self, property: Property, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.workspace.read(cx).task(self.task).cloned() else {
            return;
        };
        if self.refuse_archived(window, cx) {
            return;
        }
        if property == Property::Owner && self.workspace.read(cx).is_private_task(self.task) {
            // This explains why there is nobody to choose.
            self.act(TaskAction::Helpers, window, cx);
            return;
        }
        let Some(button) = self.spots[property as usize].get() else {
            return;
        };
        let workspace = self.workspace.clone();
        let ask = Self::answer(cx.weak_entity(), self.focus.clone());
        let menu = PopupMenu::build(window, cx, |menu, _, cx| {
            menus::property(menu, property, &task, &workspace, ask, cx)
        });
        let at = button.bottom_left() + point(px(0.), px(4.));
        let home = self.focus.clone();
        let menu = Floating::open(at, menu, window, cx, home, |this: &mut Self| {
            this.menu = None;
        });
        self.menu = Some(menu);
        cx.notify();
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_passages(window, cx);
        for (field, hint) in [
            (&self.new_step, "task.add_step"),
            (&self.new_subtask, "task.add_subtask"),
        ] {
            field.update(cx, |field, cx| {
                field.set_placeholder(text(hint), window, cx);
            });
        }
        self.comment.update(cx, |composer, cx| {
            composer.set_placeholder(text("task.write_comment"), window, cx);
        });
    }

    fn edit(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Workspace, TaskId) -> bool) {
        let id = self.task;
        menus::edit(&self.workspace, cx, |data| edit(data, id));
    }

    fn open_calendar(
        &mut self,
        field: DateField,
        home: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let dates = data.task(self.task).map_or_default(Task::dates);
        // Below its own button, once there is one.
        let spot = if field == DateField::Start && dates.start.is_some() {
            &self.start_spot
        } else {
            &self.spots[Property::Due as usize]
        };
        let Some(button) = spot.get() else {
            return;
        };
        let days = (data.now(), dates, field);
        let (id, workspace) = (self.task, self.workspace.clone());
        self.calendar = Some(Calendar::open(
            button.bottom_left() + point(px(0.), px(4.)),
            days,
            home,
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                menus::edit(&workspace, cx, |data| data.set_task_dates(id, dates));
            },
        ));
        cx.notify();
    }

    fn render_title(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if self.is_fixed(cx) {
            let title = SharedString::from(&self.known_title);
            return div().py_2().type_title().child(title).into_any_element();
        }
        let is_edited = self.title.focus_handle(cx).is_focused(window);
        div()
            .id("task-title")
            .test_support()
            .key_context(TITLE_CONTEXT)
            .on_action(cx.listener(|this, _: &CancelTitle, window, cx| {
                this.reset_title(window, cx);
                this.focus.focus(window, cx);
            }))
            // Lines the text up with everything below it.
            .mx(rems(-0.75))
            .rounded(rems(0.75))
            .border_1()
            .border_color(if is_edited {
                theme.ring
            } else {
                theme.transparent
            })
            .when(!is_edited, |title| {
                title.hover(|title| title.bg(theme.list_hover))
            })
            .child(
                Textarea::new(&self.title)
                    .appearance(false)
                    .bordered(false)
                    .type_title()
                    .aria_label(text("task.title")),
            )
            .into_any_element()
    }

    fn render_description(
        &self,
        task: &Task,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let is_fixed = self.is_fixed(cx);
        if is_fixed && task.description.is_empty() {
            return None;
        }
        let start = cx.listener(|this, _, window, cx| this.write(Passage::Description, window, cx));
        let section = v_flex().id("task-description").test_support().gap_2();
        let editor = self.passages.get(&Passage::Description);
        if let Some(editor) = editor.filter(|_| !is_fixed) {
            let section = section.child(heading(text("task.description")));
            return Some(section.child(editor.composer.clone()));
        }
        if task.description.is_empty() {
            return Some(
                section.child(
                    h_flex().child(
                        Button::new("add-description")
                            .ghost()
                            .ml(rems(-0.625))
                            .px(rems(0.625))
                            .text_color(cx.theme().muted_foreground)
                            .icon(AppIcon::Pencil)
                            .label(text("task.add_description"))
                            .on_click(start),
                    ),
                ),
            );
        }
        let section = section
            .child(
                h_flex()
                    .justify_between()
                    .child(heading(text("task.description")))
                    .children((!is_fixed).then(|| {
                        Button::new("edit-description")
                            .ghost()
                            .small()
                            .icon(AppIcon::Pencil)
                            .accessibility_label(text("task.edit_description"))
                            .tooltip(text("task.edit_description"))
                            .on_click(start)
                    })),
            )
            .child(MessageText::new(&task.description, self.workspace.read(cx)).on_card());
        Some(section)
    }

    /// Nothing for a task that is itself a part, because there is one level.
    fn render_subtasks(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let is_fixed = self.is_fixed(cx);
        if data.parent_of(task.id).is_some() || is_fixed && data.subtasks(task.id).next().is_none()
        {
            return None;
        }
        let shell = self.shell.clone();
        let open = move |id, window: &mut Window, cx: &mut App| {
            Self::visit(&shell, id, window, cx);
        };
        let field = div()
            .id("new-subtask")
            .test_support()
            .child(soft_input(&self.new_subtask, cx).aria_label(text("task.add_subtask")));
        Some(
            subtasks::render(task, data, open, cx)
                .id("task-subtasks")
                .test_support()
                .children((!is_fixed).then_some(field)),
        )
    }

    fn render_history(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let panel = cx.entity().downgrade();
        let set = move |extent, cx: &mut App| {
            // An error means the panel closed.
            _ = panel.update(cx, |panel, cx| {
                panel.history = extent;
                cx.notify();
            });
        };
        history::render(task, self.history, data, set, cx)
    }

    fn listen_for_changes<E: InteractiveElement>(root: E, cx: &Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &ChangeStatus, window, cx| {
            this.choose(Property::Status, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeOwner, window, cx| {
            this.choose(Property::Owner, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangePriority, window, cx| {
            this.choose(Property::Priority, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeDue, window, cx| {
            this.choose(Property::Due, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeRepeat, window, cx| {
            this.open_repeat(this.focus.clone(), window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeTags, window, cx| {
            this.open_tags(this.focus.clone(), window, cx);
        }))
        .on_action(cx.listener(|this, _: &EditDescription, window, cx| {
            this.write(Passage::Description, window, cx);
        }))
        .on_action(cx.listener(|this, _: &MoveTask, window, cx| {
            if this.workspace.read(cx).offers(Capability::TaskDetails) {
                this.choose(Property::Project, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &CreateTask, window, cx| {
            let data = this.workspace.read(cx);
            let project = data.task(this.task).map(|task| task.project);
            // An error means the window closed.
            _ = this
                .shell
                .update(cx, |shell, cx| shell.new_task_in(project, window, cx));
        }))
    }
}

impl Render for TaskPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.workspace.read(cx);
        let root = v_flex()
            .id("task-panel")
            .test_support()
            .size_full()
            .track_focus(&self.focus)
            .key_context(DETAILS_CONTEXT)
            .map(|root| Self::listen_for_changes(root, cx))
            .map(|root| Self::listen_for_acts(root, cx))
            .children(self.menu.as_ref().map(Floating::render))
            .children(self.calendar.as_ref().map(Floating::render))
            .children(self.tag_picker.as_ref().map(Floating::render));
        let Some(task) = data.task(self.task) else {
            return root;
        };
        let has_details = data.offers(Capability::TaskDetails);
        // Direct children of the scrolling area, so it can scroll to one.
        let details = v_flex()
            .id("task-details")
            .test_support()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(close_on_scroll)
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<DraggedStep>, _, cx| {
                    this.drag_near_edge(event, cx);
                }),
            )
            .px_6()
            .pb_6()
            .gap_6()
            .child(self.render_title(window, cx))
            .child(self.render_properties(task, data, cx))
            .children(self.render_description(task, cx))
            .when(data.offers(Capability::Files), |details| {
                details.children(self.render_files(task, data, cx))
            })
            .when(has_details, |details| {
                details
                    .children(self.render_subtasks(task, data, cx))
                    .children(relations::render(task, data, cx))
            })
            .children(approvals::render(task, data, &self.shell, cx))
            .when(has_details, |details| {
                details.children(self.render_steps(task, data, cx))
            })
            .when(data.offers(Capability::TaskHistory), |details| {
                details
                    .child(handoff::render(task, data, cx))
                    .child(self.render_history(task, data, cx))
            })
            .children(talk::render(task.id, &self.workspace, &self.shell, cx))
            .when(has_details, |details| {
                details.child(self.render_comments(task, data, cx))
            })
            .child(actions::render(task, data, cx));
        if self.is_fixed(cx) {
            let bar = self.render_archived(task, data, cx);
            return root.child(details).child(bar);
        }
        if !has_details {
            return root.child(details);
        }
        let write = self.comment.clone();
        let drop = move |paths: Vec<PathBuf>, window: &mut Window, cx: &mut App| {
            write.update(cx, |composer, cx| composer.attach_paths(paths, window, cx));
        };
        let words = text("files.drop_comment");
        let root = root.relative().child(details).child(
            div()
                .flex_none()
                .when(self.answering.is_some(), |write| {
                    write.key_context("Answering")
                })
                .on_action(cx.listener(|this, _: &StopAnswering, _, cx| {
                    this.set_answering(None, cx);
                }))
                .px_4()
                .pt_2()
                .pb_4()
                .children(typing_line(data, TalkPlace::Task(task.id), cx))
                .children(self.render_answering(task, data, cx))
                .child(self.comment.clone()),
        );
        drop_area(root, words, drop, cx)
    }
}

fn heading(label: SharedString) -> impl IntoElement {
    div()
        .type_row()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

/// A heading with how much of what follows is finished, if there is anything.
fn counted_heading(
    label: SharedString,
    count: Option<(usize, usize)>,
    cx: &App,
) -> impl IntoElement + use<> {
    h_flex()
        .gap_2()
        .child(heading(label))
        .children(count.map(|(done, all)| {
            div()
                .type_meta()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(format!("{done}/{all}"))
        }))
}

/// Where a comment on a task is written.
fn comment_field(
    task: TaskId,
    workspace: &Entity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Composer> {
    let people = people_to_mention(task, workspace.read(cx));
    cx.new(|cx| {
        let mut composer = Composer::new(workspace.clone(), window, cx).compact();
        composer.set_people(people);
        composer.write_to(DraftPlace::Task(task), window, cx);
        composer
    })
}

/// Nobody else sees a private task.
fn people_to_mention(task: TaskId, data: &Workspace) -> Vec<Member> {
    if data.is_private_task(task) {
        Vec::new()
    } else {
        mentionable(data)
    }
}

/// The menu of a step or comment, which appears under the pointer or with the
/// keyboard.
fn entry_tools(
    id: impl Into<ElementId>,
    group: SharedString,
    label: SharedString,
    before: Option<AnyElement>,
    menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    let button = Button::new(id)
        .ghost()
        .small()
        .size(rems(1.75))
        .icon(IconName::Ellipsis)
        .accessibility_label(label)
        .tooltip(text("chat.more"))
        .dropdown_menu(menu);
    Tools::new(
        "tools",
        group,
        h_flex().gap_1().children(before).child(button),
    )
}
