//! Microphone and speaker, by the sound part of WebRTC. It plays everyone who is
//! received by itself, and takes echo and noise out of the microphone.

use std::sync::Arc;

use livekit::prelude::{PlatformAudio, PlayoutDeviceInfo, RecordingDeviceInfo};

use crate::{Device, DeviceChoice, Devices, camera};

/// Has the devices of this computer until it is dropped. Its functions wait for
/// the system, so they run where that is allowed.
pub(crate) struct Sound {
    audio: PlatformAudio,
    microphone: Option<Arc<str>>,
    speaker: Option<Arc<str>>,
}

/// One device as WebRTC lists it, by its place.
///
/// shortcut: WebRTC knows no lasting ID on macOS, so the name is the ID, and of two
/// devices with the same name only the first can be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed<Id> {
    id: Id,
    name: String,
}

impl Sound {
    /// Opens neither the microphone nor the speaker: that comes with the first
    /// track that is sent or heard.
    pub fn new() -> Option<Self> {
        Some(Self {
            audio: PlatformAudio::new().ok()?,
            microphone: None,
            speaker: None,
        })
    }

    /// Uses what was chosen, or what is there instead, and says what there is. A
    /// device that is in use already goes on undisturbed.
    pub fn settle(&mut self, choice: &DeviceChoice, is_recording: bool) -> Devices {
        let microphones = self.microphones();
        let speakers = self.speakers();
        let wanted = pick(&microphones, choice.microphone.as_deref());
        let name = wanted.map(|it| Arc::from(real_name(&it.name)));
        if name != self.microphone {
            let is_switched =
                wanted.is_none_or(|it| self.audio.switch_recording_device(&it.id).is_ok());
            // The old one may have gone while it recorded, and then it stopped.
            let is_on = !is_recording || wanted.is_none() || self.audio.start_recording().is_ok();
            // What did not work is tried again the next time.
            self.microphone = name.filter(|_| is_switched && is_on);
        }
        let wanted = pick(&speakers, choice.speaker.as_deref());
        let name = wanted.map(|it| Arc::from(real_name(&it.name)));
        if name != self.speaker {
            let is_switched =
                wanted.is_none_or(|it| self.audio.switch_playout_device(&it.id).is_ok());
            self.speaker = name.filter(|_| is_switched);
        }
        Devices {
            microphones: shown(&microphones),
            speakers: shown(&speakers),
            cameras: camera::all(),
        }
    }

    pub fn devices(&self) -> Devices {
        Devices {
            microphones: shown(&self.microphones()),
            speakers: shown(&self.speakers()),
            cameras: camera::all(),
        }
    }

    fn microphones(&self) -> Vec<Listed<livekit::prelude::RecordingDeviceId>> {
        let listed = |it: RecordingDeviceInfo| Listed {
            id: it.id,
            name: it.name,
        };
        self.audio.recording_devices().map(listed).collect()
    }

    fn speakers(&self) -> Vec<Listed<livekit::prelude::PlayoutDeviceId>> {
        let listed = |it: PlayoutDeviceInfo| Listed {
            id: it.id,
            name: it.name,
        };
        self.audio.playout_devices().map(listed).collect()
    }
}

/// The first one of the list stands for whatever is the usual one now, and the
/// same device comes again further down.
fn pick<'a, Id>(listed: &'a [Listed<Id>], chosen: Option<&str>) -> Option<&'a Listed<Id>> {
    chosen
        .and_then(|chosen| listed.iter().skip(1).find(|it| it.name == chosen))
        .or(listed.first())
}

/// WebRTC calls the first one `default (Name)`.
fn real_name(name: &str) -> &str {
    name.strip_prefix("default (")
        .and_then(|it| it.strip_suffix(')'))
        .unwrap_or(name)
}

fn shown<Id>(listed: &[Listed<Id>]) -> Vec<Device> {
    let usual = listed.first().map(|it| real_name(&it.name));
    let mut names: Vec<&str> = Vec::new();
    for it in listed.iter().skip(1) {
        if !names.contains(&&*it.name) {
            names.push(&it.name);
        }
    }
    names.sort_by_key(|it| Some(*it) != usual);
    let device = |it: &str| Device {
        id: it.into(),
        name: it.into(),
    };
    names.into_iter().map(device).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(names: &[&str]) -> Vec<Listed<usize>> {
        let listed = |(id, name): (usize, &&str)| Listed {
            id,
            name: (*name).into(),
        };
        names.iter().enumerate().map(listed).collect()
    }

    #[test]
    fn a_device_that_is_gone_is_replaced_by_the_usual_one() {
        let all = listed(&["default (Headset (left))", "Built-in", "Headset (left)"]);
        let used = |chosen| pick(&all, chosen).map(|it| (it.id, real_name(&it.name)));
        assert_eq!(used(None), Some((0, "Headset (left)")));
        assert_eq!(used(Some("Built-in")), Some((1, "Built-in")));
        assert_eq!(used(Some("Unplugged")), Some((0, "Headset (left)")));
        assert_eq!(pick(&listed(&[]), Some("Built-in")), None);

        let names: Vec<_> = shown(&all).into_iter().map(|it| it.name).collect();
        assert_eq!(names, ["Headset (left)".into(), Arc::from("Built-in")]);
        assert_eq!(shown(&listed(&[])), []);
    }
}
