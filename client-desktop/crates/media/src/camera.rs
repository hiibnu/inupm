//! The camera, and what the system allows this application. Each system has the
//! same three functions:
//!
//! - `all` lists every camera, the usual one first. It films with none, asks for
//!   nothing, and waits for the system.
//! - `is_allowed` says whether the system allows a [`Sense`]. macOS asks the person
//!   the first time, and then it waits for the answer.
//! - `run` films with the camera of an ID, or the usual one, until the other end of
//!   `stopped` is gone. Nobody ever sends anything there. It gives its pictures to
//!   the sink and has a thread of its own. It returns an error at once if there is
//!   no camera or another program does not let go of it. What ends it later is not
//!   told to anybody, so that may be `Ok` as well.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, target_os = "linux", test))]
mod offers;
#[cfg(any(target_os = "linux", test))]
mod raw;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) use linux::{all, is_allowed, run};
#[cfg(target_os = "macos")]
pub(crate) use macos::{all, is_allowed, run};
#[cfg(windows)]
pub(crate) use windows::{all, is_allowed, run};

/// What a system can ask people about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sense {
    Microphone,
    Camera,
}
