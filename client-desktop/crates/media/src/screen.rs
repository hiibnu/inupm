//! The screen or window that the person chooses. macOS and Wayland have a picker of
//! their own: nothing is captured before that, and it needs no permission. On
//! Windows and X11 the application asks, with [`sources`].

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use livekit::webrtc::desktop_capturer::{
    CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions,
};

use crate::{
    Source, SourceKind,
    capture::{Sink, every},
    pixels,
    publish::Failure,
};

const MOST: (u32, u32) = (1920, 1080);
/// How often it is asked whether a shared screen is still plugged in.
const LOOK: Duration = Duration::from_secs(1);

/// Where a library is missing on X11 it is `false` too: then [`run`] says so, in
/// place of an empty list.
pub(crate) fn picks_source() -> bool {
    #[cfg(target_os = "linux")]
    {
        let variable = |name| std::env::var_os(name);
        let (session, display) = (variable("XDG_SESSION_TYPE"), variable("WAYLAND_DISPLAY"));
        is_x11(session.as_deref(), display.as_deref()) && linux::is_ready()
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(windows)
    }
}

/// Neither GPUI nor WebRTC takes this session for one of Wayland. GPUI looks at
/// `WAYLAND_DISPLAY` alone. WebRTC wants both, and takes an empty display too. Where
/// only GPUI does, nothing can be shared: a list of X11 would be wrong there.
#[cfg(any(target_os = "linux", test))]
fn is_x11(session: Option<&std::ffi::OsStr>, display: Option<&std::ffi::OsStr>) -> bool {
    let is_wayland = |it: &std::ffi::OsStr| it.as_encoded_bytes().starts_with(b"wayland");
    display.is_none_or(|it| it.is_empty() && !session.is_some_and(is_wayland))
}

/// Everything that can be shared. Waits for the system. Empty where that asks by
/// itself.
pub(crate) fn sources() -> Vec<Source> {
    if !picks_source() {
        return Vec::new();
    }
    #[cfg(windows)]
    let _com = windows::Com::new();
    let all = |kind| {
        let capturer = DesktopCapturer::new(DesktopCapturerOptions::new(type_of(kind)));
        let found = capturer.map_or_else(Vec::new, |it| it.get_source_list());
        found.into_iter().map(move |it| Source {
            kind,
            title: it.title(),
            id: it.id(),
        })
    };
    let screens = all(SourceKind::Screen);
    screens.chain(all(SourceKind::Window)).collect()
}

fn type_of(kind: SourceKind) -> DesktopCaptureSourceType {
    match kind {
        SourceKind::Screen => DesktopCaptureSourceType::Screen,
        SourceKind::Window => DesktopCaptureSourceType::Window,
    }
}

/// `Generic` is the only one that waits for the picker: the others begin with the
/// first screen. It is not there before macOS 14, and never on Windows and X11.
fn capturer(source: Option<&Source>) -> Option<DesktopCapturer> {
    #[cfg(target_os = "linux")]
    if !linux::is_ready() {
        return None;
    }
    let of = match source {
        Some(source) => type_of(source.kind),
        #[cfg(not(windows))]
        None => DesktopCaptureSourceType::Generic,
        #[cfg(windows)]
        None => return None,
    };
    let mut options = DesktopCapturerOptions::new(of);
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(true);
    options.set_include_cursor(true);
    DesktopCapturer::new(options)
}

/// Whether the chosen window or screen has not gone. WebRTC says so by itself only
/// for some, and for an unplugged screen it may take the whole desktop.
fn is_there(source: &Source, capturer: &DesktopCapturer, last: &mut Instant) -> bool {
    if source.kind == SourceKind::Window {
        // X11 tells WebRTC.
        #[cfg(windows)]
        return windows::is_open(source.id);
        #[cfg(not(windows))]
        return true;
    }
    if last.elapsed() < LOOK {
        return true;
    }
    *last = Instant::now();
    // An empty list is one that did not come. Windows may give none while it asks
    // for a password.
    let all = capturer.get_source_list();
    all.is_empty() || all.iter().any(|it| it.id() == source.id)
}

/// Shares `source`, or what the person chooses in the picker of the system. Ends
/// when it is told to, when nobody chose, when the source is gone, or when sharing
/// was ended in the menu bar or panel of the system.
///
/// shortcut: a portal of Wayland that answers and then sends nothing is waited for until the
/// person stops sharing, as WebRTC does not tell it from a picker that is still open.
pub(crate) fn run(
    source: Option<&Source>,
    sink: &Arc<Sink>,
    stopped: &Receiver<()>,
) -> Result<(), Failure> {
    // Before the capturer, so that it goes after it.
    #[cfg(windows)]
    let _com = windows::Com::new();
    #[cfg(windows)]
    let screens = source
        .filter(|it| it.kind == SourceKind::Screen && !windows::stays_on_screen())
        .map(|_| windows::Screens::new());
    let Some(mut capturer) = capturer(source) else {
        // An older macOS has always been quiet about it.
        return if cfg!(target_os = "macos") {
            Ok(())
        } else {
            Err(Failure::Impossible)
        };
    };
    // WebRTC says nothing about an ID that it does not know, and shares the whole
    // desktop. So only what is there right now gets through.
    let chosen = source.map(|source| {
        let mut there = capturer.get_source_list().into_iter();
        there.find(|it| it.id() == source.id).ok_or(Failure::Gone)
    });
    let chosen = chosen.transpose()?;
    let is_over = Arc::new(AtomicBool::new(false));
    let (feed, over) = (Arc::clone(sink), Arc::clone(&is_over));
    capturer.start_capture(chosen, move |captured| match captured {
        Ok(picture) => {
            let size = (picture.width(), picture.height());
            if let (Ok(width), Ok(height)) = (u32::try_from(size.0), u32::try_from(size.1))
                && let Some(frame) =
                    pixels::from_screen(picture.data(), picture.stride(), (width, height), MOST)
            {
                feed.take(frame);
            }
        }
        // Nothing yet: the picker is still open.
        Err(CaptureError::Temporary) => {}
        Err(CaptureError::Permanent) => over.store(true, Ordering::Relaxed),
    });
    let mut last = Instant::now();
    while !is_over.load(Ordering::Relaxed)
        && stopped.recv_timeout(every(sink.tile().kind)) == Err(RecvTimeoutError::Timeout)
    {
        #[cfg(windows)]
        windows::hear();
        if source.is_some_and(|it| !is_there(it, &capturer, &mut last)) {
            return Err(Failure::Gone);
        }
        #[cfg(windows)]
        if screens.as_ref().is_some_and(windows::Screens::has_changed) {
            return Err(Failure::Gone);
        }
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| capturer.capture_frame());
        #[cfg(not(target_os = "macos"))]
        capturer.capture_frame();
    }
    // Only told if it comes before the first picture: later sharing ends quietly.
    if source.is_some() && is_over.load(Ordering::Relaxed) {
        return Err(Failure::Gone);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_application_asks_only_on_x11() {
        let asks = |session: Option<&str>, display: Option<&str>| {
            is_x11(session.map(AsRef::as_ref), display.map(AsRef::as_ref))
        };
        assert!(asks(Some("x11"), None));
        assert!(asks(None, None));
        assert!(asks(None, Some("")));
        // What a terminal of Wayland leaves over in a session without its display.
        assert!(asks(Some("wayland"), None));
        assert!(!asks(Some("wayland"), Some("wayland-0")));
        assert!(!asks(Some("wayland"), Some("")));
        // GPUI runs on Wayland here, and WebRTC would only see the windows of X11.
        assert!(!asks(None, Some("wayland-0")));
        assert!(!asks(Some("x11"), Some("wayland-0")));
    }
}
