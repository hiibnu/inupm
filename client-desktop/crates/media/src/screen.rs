//! The screen or window that the person chooses in the picker of macOS. Nothing is
//! captured before that, and the picker itself needs no permission.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, RecvTimeoutError},
};

use livekit::webrtc::desktop_capturer::{
    CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions,
};
use objc2::rc::autoreleasepool;

use crate::{
    capture::{Sink, every},
    pixels,
};

const MOST: (u32, u32) = (1920, 1080);

/// Ends when it is told to, when nobody chose, or when sharing was ended in the
/// menu bar.
pub(crate) fn run(sink: &Arc<Sink>, stopped: &Receiver<()>) {
    // `Generic` is the only one that waits for the picker: the others begin with
    // the first screen. It is not there before macOS 14.
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Generic);
    options.set_sck_system_picker(true);
    options.set_include_cursor(true);
    let Some(mut capturer) = DesktopCapturer::new(options) else {
        return;
    };
    let is_over = Arc::new(AtomicBool::new(false));
    let (feed, over) = (Arc::clone(sink), Arc::clone(&is_over));
    capturer.start_capture(None, move |captured| match captured {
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
    while !is_over.load(Ordering::Relaxed)
        && stopped.recv_timeout(every(sink.tile().kind)) == Err(RecvTimeoutError::Timeout)
    {
        autoreleasepool(|_| capturer.capture_frame());
    }
}
