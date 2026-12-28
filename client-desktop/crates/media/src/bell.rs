//! The sound of a notice. It is the same on every system, and what the system has
//! for sounds plays it.

#[cfg(target_os = "macos")]
use objc2::{AnyThread, rc::Retained};
#[cfg(target_os = "macos")]
use objc2_app_kit::NSSound;
#[cfg(target_os = "macos")]
use objc2_foundation::NSData;

/// Two struck notes, made for this application.
const SOUND: &[u8] = include_bytes!("../assets/bell.wav");

/// Ringing never waits, and never fails: a notice without a sound is still a notice.
#[cfg(target_os = "macos")]
pub struct Bell(Option<Retained<NSSound>>);

#[cfg(target_os = "macos")]
impl Bell {
    #[expect(clippy::new_without_default, reason = "it takes hold of something")]
    pub fn new() -> Self {
        let sound = NSData::with_bytes(SOUND);
        Self(NSSound::initWithData(NSSound::alloc(), &sound))
    }

    pub fn ring(&self) {
        if let Some(sound) = &self.0 {
            // One that still plays would ignore the next.
            sound.stop();
            sound.play();
        }
    }
}

/// Ringing never waits, and never fails: a notice without a sound is still a notice.
#[cfg(windows)]
pub struct Bell;

#[cfg(windows)]
impl Bell {
    #[expect(clippy::new_without_default, reason = "as on the other systems")]
    pub fn new() -> Self {
        Self
    }

    pub fn ring(&self) {
        use windows_sys::Win32::Media::Audio::{
            PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYSTEM,
        };

        let how = SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM;
        // SAFETY: With `SND_MEMORY` this is the address of a whole WAV file and not a
        // name. It has to stay while the sound plays, and this one is never freed.
        #[expect(unsafe_code, reason = "the address of the sound is not checked")]
        unsafe {
            PlaySoundW(SOUND.as_ptr().cast(), std::ptr::null_mut(), how);
        }
    }
}

/// Ringing never waits, and never fails: a notice without a sound is still a notice.
#[cfg(not(any(target_os = "macos", windows)))]
pub struct Bell(Option<std::path::PathBuf>);

#[cfg(not(any(target_os = "macos", windows)))]
impl Bell {
    #[expect(clippy::new_without_default, reason = "it writes a file")]
    pub fn new() -> Self {
        // Only this person can write there, so nobody can put another file in its place.
        let folder = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
        let file = folder.map(|it| it.join("inupm-bell.wav"));
        Self(file.filter(|file| std::fs::write(file, SOUND).is_ok()))
    }

    pub fn ring(&self) {
        use std::process::{Command, Stdio};

        /// `PipeWire`, `PulseAudio`, ALSA. Hardly a desktop has none of them.
        const PLAYERS: [&str; 3] = ["pw-play", "paplay", "aplay"];

        let Some(file) = self.0.clone() else {
            return;
        };
        let play = move || {
            PLAYERS.iter().any(|player| {
                let mut player = Command::new(player);
                player.arg(&file).stdin(Stdio::null());
                player.stdout(Stdio::null()).stderr(Stdio::null());
                player.status().is_ok_and(|it| it.success())
            })
        };
        // An error means that there is no thread to wait for the player.
        _ = std::thread::Builder::new().name("bell".into()).spawn(play);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn the_system_reads_the_sound() {
        assert!(Bell::new().0.is_some());
    }
}
