//! The settings page: who you are, how the application looks, and how it
//! behaves. Every change applies at once.

mod appearance;
mod controls;
mod notifications;
mod photo;
mod profile;
mod quiet;
mod shortcuts;
mod status;
mod system;
mod view;

pub use controls::{block, note, row, rows};
pub use photo::{PhotoChosen, PhotoPicker, remove_photo_button};
pub use profile::{random_look, shuffle_look};
pub use shortcuts::ShortcutGroup;
pub use status::Span;
pub use view::{About, Managers, Section, SettingsEvent, SettingsView};
