//! Pictures of this device on their way to the encoder and the own tile. Each
//! camera and screen has a thread that ends as soon as its [`Capture`] is gone.

use std::{
    sync::{Arc, Mutex, OnceLock, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use livekit::webrtc::{
    prelude::{VideoFrame, VideoRotation},
    video_frame::native::NativeBuffer,
    video_source::native::NativeVideoSource,
};
use objc2_core_foundation::CFRetained;
use tokio::sync::oneshot;

use crate::{Frame, Tile, TileKind, camera, frames::Pictures, made, screen};

/// Where the thread of a camera or screen puts its pictures.
pub(crate) struct Sink {
    tile: Tile,
    pictures: Arc<Pictures>,
    /// There once it is known how large the pictures are.
    pub source: OnceLock<NativeVideoSource>,
    first: Mutex<Option<oneshot::Sender<(usize, usize)>>>,
    last: Mutex<Option<Instant>>,
}

impl Sink {
    pub fn tile(&self) -> Tile {
        self.tile
    }

    pub fn take(&self, frame: Frame) {
        // Some cameras are faster than asked for. A bit of leeway keeps every
        // picture of one that is only uneven.
        let too_soon = every(self.tile.kind) * 3 / 4;
        {
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            if last.is_some_and(|last| last.elapsed() < too_soon) {
                return;
            }
            *last = Some(Instant::now());
        }
        if let Some(source) = self.source.get() {
            let pixels = CFRetained::into_raw(frame.pixels()).as_ptr().cast();
            // SAFETY: A valid picture, and the reference that was just taken out
            // of `CFRetained` goes over to the buffer.
            #[expect(unsafe_code, reason = "hands a picture of the system over")]
            let buffer = unsafe { NativeBuffer::from_cv_pixel_buffer(pixels) };
            source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
        } else if let Some(first) = {
            let mut first = self.first.lock().unwrap_or_else(PoisonError::into_inner);
            first.take()
        } {
            // An error means that nobody wants it any more.
            _ = first.send(frame.size());
        }
        self.pictures.show(self.tile, frame);
    }
}

/// How long one picture stays.
pub(crate) const fn every(kind: TileKind) -> Duration {
    match kind {
        TileKind::Camera => Duration::from_millis(33),
        TileKind::Screen => Duration::from_millis(66),
    }
}

/// An open camera or screen. Dropping it closes it, without waiting for that.
pub(crate) struct Capture {
    _stop: mpsc::Sender<()>,
    pub sink: Arc<Sink>,
}

pub(crate) struct Opening {
    pub capture: Capture,
    /// Comes with the first picture.
    pub size: oneshot::Receiver<(usize, usize)>,
    /// Ends when the thread does.
    pub over: oneshot::Receiver<()>,
}

/// How many are open now, for the tests.
#[cfg(test)]
pub(crate) static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Opens it on a thread of its own.
pub(crate) fn open(
    tile: Tile,
    camera: Option<Arc<str>>,
    is_made: bool,
    pictures: Arc<Pictures>,
) -> Option<Opening> {
    let (first, size) = oneshot::channel();
    let (running, over) = oneshot::channel();
    let (stop, stopped) = mpsc::channel();
    let sink = Arc::new(Sink {
        tile,
        pictures,
        source: OnceLock::new(),
        first: Mutex::new(Some(first)),
        last: Mutex::new(None),
    });
    let name = match tile.kind {
        TileKind::Camera => "inupm-camera",
        TileKind::Screen => "inupm-screen",
    };
    let feed = Arc::clone(&sink);
    let run = move || {
        // Goes with the thread, however that ends.
        let _running: oneshot::Sender<()> = running;
        #[cfg(test)]
        OPEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match tile.kind {
            _ if is_made => made::pattern(&feed, &stopped),
            TileKind::Camera => camera::run(camera.as_deref(), &feed, &stopped),
            TileKind::Screen => screen::run(&feed, &stopped),
        }
        #[cfg(test)]
        OPEN.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    };
    thread::Builder::new().name(name.into()).spawn(run).ok()?;
    Some(Opening {
        capture: Capture { _stop: stop, sink },
        size,
        over,
    })
}
