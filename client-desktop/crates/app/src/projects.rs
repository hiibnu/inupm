//! Every project that people share, and the form that says who one is for.

mod form;
mod members;
mod page;

use gpui_kit::SharedString;
use inupm_domain::Moment;
use inupm_ui::{date_label, text_with};

pub use form::ProjectForm;
pub use members::MembersForm;
pub use page::{ProjectsEvent, ProjectsView};

/// The day on which a project should be done, and whether that has passed.
fn deadline_label(day: u32, is_overdue: bool, now: Moment) -> SharedString {
    let date = date_label(Moment::new(day, 12, 0), now);
    if is_overdue {
        text_with("project.overdue_since", "date", &date)
    } else {
        date
    }
}
