//! Microphone and speaker, by the sound part of WebRTC. It plays everyone who is
//! received by itself, and takes echo and noise out of the microphone.

#[cfg(windows)]
pub(crate) mod windows;

use std::time::{Duration, Instant};

use livekit::{
    prelude::{
        PlatformAudio, PlayoutDeviceId, PlayoutDeviceInfo, RecordingDeviceId, RecordingDeviceInfo,
    },
    rtc_engine::lk_runtime::LkRuntime,
    webrtc::peer_connection_factory::native::PeerConnectionFactoryExt as _,
};

use crate::{Device, DeviceChoice, Devices};

/// WebRTC says -1 if Windows does not tell how many there are, and LiveKit makes a
/// list without an end of that.
const MOST: usize = 64;
/// It looks far more often than this, unless the computer slept.
const SLEPT: Duration = Duration::from_secs(10);

/// Has the devices of this computer until it is dropped. Its functions wait for
/// the system, so they run where that is allowed.
pub(crate) struct Sound {
    audio: PlatformAudio,
    /// What is in use, by its [`mark`].
    microphone: Option<String>,
    speaker: Option<String>,
    /// The last speaker was switched off, and no other one could be started yet.
    is_cut_off: bool,
    looked: Instant,
}

/// One device as WebRTC lists it, by its place.
///
/// shortcut: WebRTC knows no lasting ID on macOS and Linux, so the name is the ID, and of two
/// devices with the same name only the first can be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed<Id> {
    id: Id,
    name: String,
    mark: String,
}

impl Sound {
    /// Opens neither the microphone nor the speaker: that comes with the first
    /// track that is sent or heard.
    pub fn new() -> Option<Self> {
        Some(Self {
            audio: PlatformAudio::new().ok()?,
            microphone: None,
            speaker: None,
            is_cut_off: false,
            looked: Instant::now(),
        })
    }

    /// Uses what was chosen, or what is there instead, and says what there is, but not
    /// of cameras. A device that is in use already goes on undisturbed.
    pub fn settle(&mut self, choice: &DeviceChoice, is_recording: bool) -> Devices {
        let microphones = self.microphones();
        let speakers = self.speakers();
        let microphone = pick(&microphones, choice.microphone.as_deref());
        let speaker = pick(&speakers, choice.speaker.as_deref());
        if cfg!(windows) {
            // WebRTC gives up on a device that stood still for half a second, and does
            // not say so.
            if self.looked.elapsed() > SLEPT {
                (self.microphone, self.speaker) = (None, None);
            }
            self.looked = Instant::now();
            // Windows takes the sound of the speaker out of that of the microphone,
            // and of the one that was there when the recording began. So another
            // speaker begins it anew.
            if self.use_speaker(speaker) {
                self.microphone = None;
            }
            self.use_microphone(microphone, is_recording);
        } else {
            self.use_microphone(microphone, is_recording);
            self.use_speaker(speaker);
        }
        Devices {
            microphones: shown(&microphones),
            speakers: shown(&speakers),
            ..Devices::default()
        }
    }

    fn use_microphone(&mut self, wanted: Option<&Listed<RecordingDeviceId>>, is_recording: bool) {
        let mark = wanted.map(|it| it.mark.clone());
        if mark == self.microphone {
            return;
        }
        let is_switched =
            wanted.is_none_or(|it| self.audio.switch_recording_device(&it.id).is_ok());
        // The old one may have gone while it recorded, and then it stopped.
        let is_on = !is_recording || wanted.is_none() || self.audio.start_recording().is_ok();
        // What did not work is tried again the next time.
        self.microphone = mark.filter(|_| is_switched && is_on);
    }

    /// Whether another one than before plays now.
    fn use_speaker(&mut self, wanted: Option<&Listed<PlayoutDeviceId>>) -> bool {
        let mark = wanted.map(|it| it.mark.clone());
        if mark == self.speaker {
            return false;
        }
        let Some(wanted) = wanted else {
            self.speaker = None;
            return true;
        };
        let runtime = LkRuntime::instance();
        let playout = runtime.pc_factory();
        let was_on = self.is_cut_off || playout.playout_is_initialized();
        // LiveKit starts the new one only if the old one was still on, which it is not
        // after a switch that failed.
        let is_switched = self.audio.switch_playout_device(&wanted.id).is_ok()
            && (!was_on
                || playout.playout_is_initialized()
                || (playout.init_playout() && playout.start_playout()));
        self.is_cut_off = was_on && !is_switched;
        self.speaker = mark.filter(|_| is_switched);
        is_switched
    }

    pub fn devices(&self) -> Devices {
        Devices {
            microphones: shown(&self.microphones()),
            speakers: shown(&self.speakers()),
            ..Devices::default()
        }
    }

    fn microphones(&self) -> Vec<Listed<RecordingDeviceId>> {
        let listed = |it: RecordingDeviceInfo| Listed {
            mark: mark(it.index, it.id.as_str(), &it.name),
            id: it.id,
            name: it.name,
        };
        let all = self.audio.recording_devices().take(MOST).map(listed);
        let all = all.filter(has_name).collect();
        #[cfg(windows)]
        let all = with_usual(all, windows::microphone().as_deref(), |id| id.as_str());
        all
    }

    fn speakers(&self) -> Vec<Listed<PlayoutDeviceId>> {
        let listed = |it: PlayoutDeviceInfo| Listed {
            mark: mark(it.index, it.id.as_str(), &it.name),
            id: it.id,
            name: it.name,
        };
        let all = self.audio.playout_devices().take(MOST).map(listed);
        let all = all.filter(has_name).collect();
        #[cfg(windows)]
        let all = with_usual(all, windows::speaker().as_deref(), |id| id.as_str());
        all
    }
}

/// Those that WebRTC only counts, and knows nothing about, have none.
fn has_name<Id>(listed: &Listed<Id>) -> bool {
    !listed.name.is_empty()
}

/// Windows lists only real devices, so the usual one is put in front once more.
#[cfg(any(windows, test))]
fn with_usual<Id: Clone>(
    mut listed: Vec<Listed<Id>>,
    usual: Option<&str>,
    text: impl Fn(&Id) -> &str,
) -> Vec<Listed<Id>> {
    let at = listed.iter().position(|it| Some(text(&it.id)) == usual);
    if let Some(it) = listed.get(at.unwrap_or(0)).cloned() {
        listed.insert(0, it);
    }
    listed
}

/// What tells whether a device is still the one in use. On Windows and Linux WebRTC
/// knows it by its place in the list the next time that it begins, and on Windows also
/// takes the sound of the speaker at that place out of the microphone. There two
/// devices can have the same name, and one can come back as another. macOS has always
/// gone by the name alone.
fn mark(place: usize, id: &str, name: &str) -> String {
    let name = real_name(name);
    if cfg!(target_os = "macos") {
        return name.into();
    }
    #[cfg(windows)]
    let id = format!("{id} {}", windows::changes(id));
    format!("{place} {id} {name}")
}

/// The first one of the list stands for whatever is the usual one now, and the
/// same device comes again further down.
fn pick<'a, Id>(listed: &'a [Listed<Id>], chosen: Option<&str>) -> Option<&'a Listed<Id>> {
    chosen
        .and_then(|chosen| listed.iter().skip(1).find(|it| it.name == chosen))
        .or(listed.first())
}

/// WebRTC calls the first one `default (Name)` on macOS and `default: Name` on Linux.
fn real_name(name: &str) -> &str {
    let name_on_mac = || name.strip_prefix("default (")?.strip_suffix(')');
    name.strip_prefix("default: ")
        .or_else(name_on_mac)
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
    use std::sync::Arc;

    use super::*;

    fn listed(names: &[&str]) -> Vec<Listed<usize>> {
        let listed = |(id, name): (usize, &&str)| Listed {
            id,
            name: (*name).into(),
            mark: String::new(),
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
        assert_eq!(real_name("default: Headset (left)"), "Headset (left)");
    }
    #[test]
    fn the_usual_one_of_windows_comes_first_and_again() {
        let real = |ids: &[&str]| -> Vec<Listed<String>> {
            let listed = |id: &&str| Listed {
                id: (*id).into(),
                name: format!("Speaker {id}"),
                mark: String::new(),
            };
            ids.iter().map(listed).collect()
        };
        let ids = |usual| -> Vec<String> {
            let all = with_usual(real(&["a", "b"]), usual, |id| id);
            all.into_iter().map(|it| it.id).collect()
        };
        assert_eq!(ids(Some("b")), ["b", "a", "b"]);
        // Windows did not say, or it went in between.
        assert_eq!(ids(None), ["a", "a", "b"]);
        assert_eq!(ids(Some("c")), ["a", "a", "b"]);
        assert_eq!(with_usual(real(&[]), Some("a"), |id| id), []);

        let all = with_usual(real(&["a", "b"]), Some("b"), |id| id);
        let names: Vec<_> = shown(&all).into_iter().map(|it| it.name).collect();
        assert_eq!(names, [Arc::from("Speaker b"), Arc::from("Speaker a")]);
    }

    #[test]
    fn a_device_that_moved_is_taken_again() {
        // On Windows the ID stays when another one before it is unplugged.
        for (before, after) in [("index:1", "index:0"), ("{a}", "{a}")] {
            let is_moved = mark(1, before, "Headset") != mark(0, after, "Headset");
            assert_eq!(is_moved, !cfg!(target_os = "macos"));
        }
        assert_eq!(mark(1, "{a}", "Headset"), mark(1, "{a}", "Headset"));
        assert_ne!(
            mark(0, "index:0", "default: Headset"),
            mark(0, "index:0", "default: Built-in")
        );
    }
}
