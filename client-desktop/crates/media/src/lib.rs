//! Sound and picture of a call, and the [`Bell`] of a notice. Nobody else knows
//! LiveKit, tokio, or a device.
//!
//! - [`Media`] is one for the whole application. It has threads of its own, so
//!   nothing here ever waits: every call returns at once, and what comes of it is
//!   a [`Fact`].
//! - [`Media::join`] takes the answer of the server and gives a [`Session`] and
//!   its [`Facts`]. Letting go of the session leaves the call.
//! - The facts and frames are futures without a runtime, so any executor can wait
//!   for them. An idle call sends none.
//!
//! No device is opened and no permission is asked for before it is needed: the
//! microphone with [`Media::join`], the camera with [`Session::set_camera`], and
//! the screen with [`Session::set_sharing`].
//!
//! Section 77 of `backend/docs/ARCHITECTURE.md`.

#[cfg(target_os = "macos")]
mod awake;
mod bell;
#[cfg(target_os = "macos")]
mod camera;
#[cfg(target_os = "macos")]
mod capture;
mod facts;
mod frames;
#[cfg(target_os = "macos")]
mod made;
#[cfg(target_os = "macos")]
mod people;
#[cfg(target_os = "macos")]
mod pixels;
#[cfg(target_os = "macos")]
mod publish;
#[cfg_attr(not(target_os = "macos"), path = "nowhere.rs")]
mod room;
#[cfg(target_os = "macos")]
mod screen;
mod session;
#[cfg(target_os = "macos")]
mod sound;
#[cfg(all(test, target_os = "macos"))]
mod tests;

use std::sync::Arc;

use inupm_protocol::CallPass;
use tokio::runtime::{Builder, Runtime};

pub use bell::Bell;
pub use facts::{
    Device, DeviceChoice, Devices, End, Fact, Facts, Line, Person, Quality, Reaction, Trouble,
};
pub use frames::{Frame, Frames, Tile, TileKind};
pub use session::Session;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MediaError {
    #[error("the threads for calls could not start")]
    NoThreads,
}

/// The threads that calls run on.
pub struct Media {
    /// Only `None` while it is dropped.
    runtime: Option<Runtime>,
    /// See `made.rs`.
    is_made: bool,
}

impl Media {
    /// Whether calls are possible on this system. Elsewhere every session ends at
    /// once, so nothing may offer one.
    pub const CAN_CALL: bool = cfg!(target_os = "macos");

    /// Starts the threads, and nothing else. Meant for the first call and not for
    /// the start of the application.
    pub fn new() -> Result<Self, MediaError> {
        let threads = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("inupm-media")
            .enable_all()
            .build();
        Ok(Self {
            runtime: Some(threads.map_err(|_| MediaError::NoThreads)?),
            // A release build does not even read it.
            is_made: cfg!(debug_assertions)
                && std::env::var("INUPM_MEDIA").is_ok_and(|it| it == "made"),
        })
    }

    /// Never opens a device, whatever the variables say.
    #[cfg(test)]
    fn made() -> Result<Self, MediaError> {
        let mut media = Self::new()?;
        media.is_made = true;
        Ok(media)
    }

    /// What is plugged in now. During a call [`Fact::Devices`] tells of changes.
    /// It asks for no permission: macOS may hide names until it was given.
    /// A future without a runtime, as the system takes a second or two the first
    /// time.
    pub fn devices(&self) -> impl Future<Output = Devices> + Send + 'static {
        let is_made = self.is_made;
        let runtime = self.runtime.as_ref();
        let looking = runtime.map(|it| it.spawn_blocking(move || room::devices(is_made)));
        async {
            match looking {
                Some(looking) => looking.await.unwrap_or_default(),
                None => Devices::default(),
            }
        }
    }

    /// Connects with what the server answered. The microphone is on from the
    /// start and the camera is off. A device of `choice` that is not there is
    /// replaced by the usual one.
    pub fn join(&self, pass: &CallPass, choice: &DeviceChoice) -> (Session, Facts) {
        let runtime = self.runtime.as_ref().map(Runtime::handle);
        session::start(runtime, pass, choice, self.is_made)
    }
}

/// Never waits for a call that does not end: this runs on the main thread.
impl Drop for Media {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// A name of a device or a person that many hold.
type Text = Arc<str>;
