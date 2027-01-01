//! Rules without code: when something happens, something follows.

mod form;
mod form_parts;
mod page;
pub mod panel;
mod recipes;
mod rehearsal;
mod words;

pub use form::RuleForm;
pub use form::channels;
pub use page::{RulesEvent, RulesView};
pub use words::{chat_name, leads_somewhere};
