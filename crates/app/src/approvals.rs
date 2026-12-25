//! Asking people to approve something, and answering them.

mod form;
mod page;
mod panel;

pub use form::{ApprovalForm, Origin};
pub use page::{ApprovalsEvent, ApprovalsView};
pub use panel::ApprovalPanel;
