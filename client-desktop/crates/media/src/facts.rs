//! What a call tells the application.

use inupm_protocol::CallSeat;
use tokio::sync::mpsc;

use crate::{Text, Tile};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    /// How this device is connected. [`Line::Ended`] is the last fact.
    Line(Line),
    /// Everyone who is connected, this device first, whenever any of it changed.
    /// Who is in the call at all says the server.
    People(Vec<Person>),
    /// Who is heard now, the loudest first. Also this device.
    Speaking(Vec<CallSeat>),
    /// Someone reacted, also this device. Goes away after a few seconds, which
    /// is up to whoever shows it.
    Reacted { seat: CallSeat, reaction: Reaction },
    /// There is or is no more something to see. Frames of a new tile can be
    /// asked for from now on.
    Tiles(Vec<Tile>),
    /// Something was plugged in or out, or another one is used.
    Devices(Devices),
    /// The call goes on without something.
    Trouble(Trouble),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Connecting,
    Connected,
    /// LiveKit tries again by itself, for up to about a minute.
    Reconnecting,
    Ended(End),
}

/// Why the stay of this device is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The session was let go of.
    Left,
    /// The server took this device out: the call is over, someone joined with
    /// another device, or lost the conversation. The record says which.
    Removed,
    /// Nothing could be reached any more, or never. Joining again needs a new
    /// answer of the server.
    Lost,
}

#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Person {
    pub seat: CallSeat,
    /// Also while nothing of their microphone has come yet.
    pub is_muted: bool,
    pub has_camera: bool,
    pub has_hand_up: bool,
    pub is_sharing: bool,
    pub quality: Quality,
}

/// How well someone is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    #[default]
    Unknown,
    Good,
    Poor,
    /// They may come back.
    Lost,
}

/// The reactions that are drawn. One that this version does not know is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaction {
    Agree,
    Love,
    Done,
    Seen,
    Celebrate,
    Funny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The system does not allow it. The person can change that in its settings.
    MicrophoneRefused,
    CameraRefused,
    ScreenRefused,
    /// The screen or window that the person chose was closed or unplugged before it
    /// was shared. Nothing else is shared in its place.
    ScreenGone,
    /// This system cannot share a screen: on Linux a library is missing, or the
    /// session does not say that it is one of Wayland.
    NoSharing,
    NoMicrophone,
    NoSpeaker,
    NoCamera,
    /// It is there and allowed, but LiveKit did not take it.
    MicrophoneFailed,
    CameraFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Stays the same after a restart, so it can be remembered.
    pub id: Text,
    pub name: Text,
}

/// A screen or window that can be shared, see [`Media::sources`](crate::Media::sources).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub kind: SourceKind,
    /// Empty for a screen without a name, as all of them are on Windows.
    pub title: String,
    /// Only good for as long as the screen or window is there.
    pub(crate) id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Screen,
    Window,
}

/// Everything that can be chosen, with the usual one of the system first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Devices {
    pub microphones: Vec<Device>,
    pub speakers: Vec<Device>,
    pub cameras: Vec<Device>,
}

/// IDs of devices. Without one it is the usual one of the system.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceChoice {
    pub microphone: Option<Text>,
    pub speaker: Option<Text>,
    pub camera: Option<Text>,
}

/// What happens in one call, in order.
pub struct Facts(pub(crate) mpsc::UnboundedReceiver<Fact>);

impl Facts {
    /// The next one, or `None` after [`Line::Ended`]. Can be dropped while it
    /// waits without losing any.
    pub async fn next(&mut self) -> Option<Fact> {
        self.0.recv().await
    }
}
