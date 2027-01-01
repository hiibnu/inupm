//! Planned meetings: the form, the panel, and the rows that lead to them.

mod form;
mod panel;
mod rows;

use gpui_kit::SharedString;
use inupm_domain::{MeetingPlan, Moment, RoomId, Workspace};
use inupm_ui::{moment_label, plan_title, text};

pub use form::MeetingForm;
pub use panel::render;
pub use rows::ahead;

/// Such as "Besok 09.00–09.45".
pub fn meeting_time(plan: &MeetingPlan, now: Moment) -> SharedString {
    format!("{}–{}", plan_title(plan.at, now), moment_label(plan.end())).into()
}

/// The name of its room, or that it has none.
fn room_name(room: Option<RoomId>, data: &Workspace) -> SharedString {
    let mut rooms = data.bookable_rooms().into_iter();
    let room = room.and_then(|id| rooms.find(|(room, _)| *room == id));
    room.map_or_else(|| text("meeting.no_room"), |(_, name)| (&*name).into())
}
