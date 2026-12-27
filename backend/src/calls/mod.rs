//! Calls: who is in one. Sound and picture go through LiveKit, which lets in
//! whom this says and nobody else. Sections 71 to 79 of `docs/ARCHITECTURE.md`.

mod deeds;
mod hooks;
mod livekit;
mod records;
mod seats;
mod watch;

pub use deeds::{decline, join, leave, start};
pub use hooks::{heard, may_enter};
pub use livekit::LiveKit;
pub use records::live;
pub use seats::{end_lost, stop_ringing};
pub use watch::{Watch, signed_out, start as start_watching};
