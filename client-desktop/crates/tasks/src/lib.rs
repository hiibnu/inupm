//! Tasks as a list, a board, a calendar, and a timeline, and the form that
//! creates one.

mod actions;
mod agenda;
mod archived;
mod board;
mod calendar;
mod labels;
mod lanes;
mod list;
pub mod menus;
mod month;
mod name_form;
mod new_project;
mod new_task;
mod overview;
mod parts;
mod past;
pub mod project_setup;
mod report;
mod sentence;
mod tag_manager;
mod tags;
mod timeline;
mod undo;
mod view;
mod weekdays;

use gpui_kit::{App, KeyBinding, actions};
use inupm_ui::cmd;

use calendar::{CALENDAR_CONTEXT, DAYS_CONTEXT};
use tags::TAGS_CONTEXT;

pub use actions::TaskAction;
pub use archived::archived_bar;
pub use calendar::{Calendar, DateField, time_from};
pub use inupm_domain::{Layout, Scope};
pub use inupm_ui::decimal_mark;
pub use labels::{
    field_icon, field_kind_label, field_mark, field_value_label, repeat_label, weekday_names,
};
pub use name_form::{NameWords, ask_name};
pub use new_project::NewProject;
pub use new_task::{NewTask, title_from};
pub use parts::{helpers_named, priority_mark, team};
pub use past::past_sentence;
pub use report::{LastUpdate, project_report};
pub use sentence::{change_sentence, first_name};
pub use tag_manager::{TagManager, open_tag_manager};
pub use tags::{TagPicker, tag_names, tag_pills};
pub use timeline::Zoom;
pub use undo::{offer_setup_undo, refuse_archived, why_fixed};
pub use view::{ProjectTab, Spot, TasksEvent, TasksView, note_bounds};
pub use weekdays::WeekdayPicker;

actions!(
    tasks,
    [
        SelectNext,
        SelectPrevious,
        SelectLeft,
        SelectRight,
        MoveDown,
        MoveUp,
        MoveLeft,
        MoveRight,
        OpenTask,
        PeekTask,
        ChangeStatus,
        ChangeOwner,
        ChangePriority,
        ChangeDue,
        ChangeRepeat,
        ChooseView,
        ChangeTags,
        EditDescription,
        MoveTask,
        ChooseHelpers,
        RelateTask,
        ToggleWhole,
        DuplicateTask,
        DuplicateWithParts,
        ShareTask,
        AskApproval,
        DeleteTask,
        CreateTask,
        Find,
        CancelDrag,
        NextDay,
        PreviousDay,
        NextWeek,
        PreviousWeek,
        NextMonth,
        PreviousMonth,
        ToggleWeek,
        LookCloser,
        LookWider,
        EarlierStart,
        LaterStart,
        EarlierDue,
        LaterDue,
        ChooseDay,
        CloseCalendar,
        NextTag,
        PreviousTag,
        ToggleTag,
        CloseTags,
        CloseTag,
        MoveEarlier,
        MoveLater,
    ]
);

/// Around the tasks only, so typing in the search field is not read as a
/// command.
const CONTEXT: &str = "TaskList";
/// Around the details of one task. The application puts it on its panel.
pub const DETAILS_CONTEXT: &str = "TaskDetails";

/// Registers the shortcuts. Call once at startup.
pub fn init(cx: &mut App) {
    let tasks = Some(CONTEXT);
    // "Writing" is around a message or description, with its buttons.
    let details = format!(
        "{DETAILS_CONTEXT} && !Input && !PopupMenu && !{CALENDAR_CONTEXT} && !{TAGS_CONTEXT} && !Writing"
    );
    let details = Some(details.as_str());
    let (calendar, days) = (Some(CALENDAR_CONTEXT), Some(DAYS_CONTEXT));
    // More specific than the bindings of the field itself.
    let tags = format!("{TAGS_CONTEXT} > Input");
    let tags = Some(tags.as_str());
    // On the heap: as an array it is too large for the stack of Windows.
    cx.bind_keys(vec![
        KeyBinding::new("down", SelectNext, tasks),
        KeyBinding::new("up", SelectPrevious, tasks),
        KeyBinding::new("left", SelectLeft, tasks),
        KeyBinding::new("right", SelectRight, tasks),
        KeyBinding::new("shift-down", MoveDown, tasks),
        KeyBinding::new("shift-up", MoveUp, tasks),
        KeyBinding::new("shift-left", MoveLeft, tasks),
        KeyBinding::new("shift-right", MoveRight, tasks),
        KeyBinding::new("pagedown", NextMonth, tasks),
        KeyBinding::new("pageup", PreviousMonth, tasks),
        KeyBinding::new("w", ToggleWeek, tasks),
        KeyBinding::new("+", LookCloser, tasks),
        KeyBinding::new("=", LookCloser, tasks),
        KeyBinding::new("-", LookWider, tasks),
        KeyBinding::new("alt-left", EarlierDue, tasks),
        KeyBinding::new("alt-right", LaterDue, tasks),
        KeyBinding::new("alt-shift-left", EarlierStart, tasks),
        KeyBinding::new("alt-shift-right", LaterStart, tasks),
        KeyBinding::new("enter", OpenTask, tasks),
        KeyBinding::new("space", PeekTask, tasks),
        KeyBinding::new("s", ChangeStatus, tasks),
        KeyBinding::new("a", ChangeOwner, tasks),
        KeyBinding::new("p", ChangePriority, tasks),
        KeyBinding::new("d", ChangeDue, tasks),
        KeyBinding::new("shift-d", ChangeRepeat, tasks),
        KeyBinding::new("v", ChooseView, tasks),
        KeyBinding::new("t", ChangeTags, tasks),
        KeyBinding::new("m", MoveTask, tasks),
        KeyBinding::new("h", ChooseHelpers, tasks),
        KeyBinding::new("r", RelateTask, tasks),
        KeyBinding::new("i", ToggleWhole, tasks),
        KeyBinding::new(cmd!("d"), DuplicateTask, tasks),
        KeyBinding::new(cmd!("shift-d"), DuplicateWithParts, tasks),
        KeyBinding::new("f", ShareTask, tasks),
        KeyBinding::new("y", AskApproval, tasks),
        KeyBinding::new("backspace", DeleteTask, tasks),
        KeyBinding::new("delete", DeleteTask, tasks),
        KeyBinding::new("c", CreateTask, tasks),
        KeyBinding::new("escape", CancelDrag, tasks),
        KeyBinding::new("s", ChangeStatus, details),
        KeyBinding::new("a", ChangeOwner, details),
        KeyBinding::new("p", ChangePriority, details),
        KeyBinding::new("d", ChangeDue, details),
        KeyBinding::new("shift-d", ChangeRepeat, details),
        KeyBinding::new("t", ChangeTags, details),
        KeyBinding::new("m", MoveTask, details),
        KeyBinding::new("h", ChooseHelpers, details),
        KeyBinding::new("r", RelateTask, details),
        KeyBinding::new("i", ToggleWhole, details),
        KeyBinding::new(cmd!("d"), DuplicateTask, details),
        KeyBinding::new(cmd!("shift-d"), DuplicateWithParts, details),
        KeyBinding::new("e", EditDescription, details),
        KeyBinding::new("f", ShareTask, details),
        KeyBinding::new("y", AskApproval, details),
        KeyBinding::new("backspace", DeleteTask, details),
        KeyBinding::new("delete", DeleteTask, details),
        KeyBinding::new("c", CreateTask, details),
        KeyBinding::new(cmd!("f"), Find, Some("Tasks")),
        KeyBinding::new("right", NextDay, days),
        KeyBinding::new("left", PreviousDay, days),
        KeyBinding::new("down", NextWeek, days),
        KeyBinding::new("up", PreviousWeek, days),
        KeyBinding::new("enter", ChooseDay, days),
        KeyBinding::new("space", ChooseDay, days),
        KeyBinding::new("pagedown", NextMonth, calendar),
        KeyBinding::new("pageup", PreviousMonth, calendar),
        KeyBinding::new("escape", CloseCalendar, calendar),
        KeyBinding::new("escape", CloseCalendar, Some("DueCalendar > Input")),
        KeyBinding::new("down", NextTag, tags),
        KeyBinding::new("up", PreviousTag, tags),
        KeyBinding::new("enter", ToggleTag, tags),
        KeyBinding::new("escape", CloseTags, tags),
        KeyBinding::new("alt-up", MoveEarlier, Some("ProjectSetup && !PopupMenu")),
        KeyBinding::new("alt-down", MoveLater, Some("ProjectSetup && !PopupMenu")),
        KeyBinding::new("escape", CloseTag, Some("TagManager && !PopupMenu")),
        KeyBinding::new("escape", CloseTag, Some("TagManager > Input")),
    ]);
}
