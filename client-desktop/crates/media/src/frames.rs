//! Pictures on their way to the screen. Only the latest one counts.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use inupm_protocol::CallSeat;
#[cfg(target_os = "macos")]
use objc2_core_foundation::CFRetained;
#[cfg(target_os = "macos")]
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use tokio::sync::watch;

/// One picture that someone sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tile {
    pub seat: CallSeat,
    pub kind: TileKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TileKind {
    /// That of this device is not mirrored here.
    Camera,
    Screen,
}

/// One picture in the memory of the graphics card, in the format 420f that
/// `gpui::surface` draws without a copy.
#[derive(Clone)]
pub struct Frame {
    #[cfg(target_os = "macos")]
    pub(crate) pixels: CFRetained<CVPixelBuffer>,
}

// SAFETY: Core Foundation counts references to it atomically, and nobody writes
// into the pixels after the frame was made.
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the type is only not marked as sendable")]
unsafe impl Send for Frame {}
// SAFETY: As above. Everything that reads it takes it by a shared reference.
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the type is only not marked as sendable")]
unsafe impl Sync for Frame {}

#[cfg(target_os = "macos")]
impl Frame {
    /// For `gpui::surface`. The one thing here that only macOS has.
    pub fn pixels(&self) -> CFRetained<CVPixelBuffer> {
        self.pixels.clone()
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (usize, usize) {
        let pixels = &self.pixels;
        (
            CVPixelBufferGetWidth(pixels),
            CVPixelBufferGetHeight(pixels),
        )
    }
}

/// The latest frame of one tile.
pub struct Frames(pub(crate) watch::Receiver<Option<Frame>>);

impl Frames {
    /// Waits for a frame newer than the last one from here, and skips all but the
    /// latest. `None` once the tile is gone.
    pub async fn next(&mut self) -> Option<Frame> {
        loop {
            self.0.changed().await.ok()?;
            if let Some(frame) = self.0.borrow_and_update().clone() {
                return Some(frame);
            }
        }
    }

    /// The latest one, if any came yet.
    pub fn latest(&self) -> Option<Frame> {
        self.0.borrow().clone()
    }
}

/// The latest frame of every tile that there is.
#[derive(Default)]
pub(crate) struct Pictures(Mutex<HashMap<Tile, Picture>>);

struct Picture {
    latest: watch::Sender<Option<Frame>>,
    #[cfg(target_os = "macos")]
    is_looked_at: bool,
}

impl Pictures {
    pub fn frames(&self, tile: Tile) -> Frames {
        let picture = self.all().get(&tile).map(|it| it.latest.subscribe());
        // Without a tile the sender is gone at once, so there is never one.
        Frames(picture.unwrap_or_else(|| watch::channel(None).1))
    }

    /// Nothing under this lock waits.
    fn all(&self) -> MutexGuard<'_, HashMap<Tile, Picture>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(target_os = "macos")]
impl Pictures {
    /// Whoever waits for a frame of a tile that is gone gets `None`.
    pub fn keep(&self, tiles: &[Tile]) {
        let mut all = self.all();
        all.retain(|tile, _| tiles.contains(tile));
        for tile in tiles {
            all.entry(*tile).or_insert_with(|| Picture {
                latest: watch::channel(None).0,
                is_looked_at: false,
            });
        }
    }

    /// Lets go of the frames that nobody looks at, which are large.
    pub fn look_at(&self, tiles: &[Tile]) {
        for (tile, picture) in self.all().iter_mut() {
            picture.is_looked_at = tiles.contains(tile);
            if !picture.is_looked_at {
                picture.latest.send_if_modified(|it| {
                    *it = None;
                    false
                });
            }
        }
    }

    pub fn show(&self, tile: Tile, frame: Frame) {
        if let Some(picture) = self.all().get(&tile)
            && picture.is_looked_at
        {
            picture.latest.send_replace(Some(frame));
        }
    }
}
