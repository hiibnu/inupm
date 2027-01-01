//! Services that post into a channel. On this computer alone all of them are
//! examples and nothing reaches the network. `server.rs` has the real ones.

mod form;
mod page;
mod server;

use gpui_kit::SharedString;
use inupm_domain::Service;
use inupm_ui::text;

pub use form::{AppForm, SampleForm};
pub use page::{AppsEvent, AppsView};

/// Its name, what it would bring, and a message like the ones it would send.
fn words(service: Service) -> [SharedString; 3] {
    let keys = match service {
        Service::Calendar => ["app.calendar", "app.calendar_hint", "app.calendar_sample"],
        Service::Drive => ["app.drive", "app.drive_hint", "app.drive_sample"],
        Service::Code => ["app.code", "app.code_hint", "app.code_sample"],
        Service::Webhook => ["app.webhook", "app.webhook_hint", "app.webhook_sample"],
    };
    keys.map(text)
}
