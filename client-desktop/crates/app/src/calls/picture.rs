//! The moving pictures in a call. Each one draws itself, so a page of them does
//! not wait for the slowest. On macOS they are surfaces, elsewhere images.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(not(target_os = "macos"), test))]
mod portable;

use std::collections::HashMap;

use gpui_kit::{App, Entity, ObjectFit};
use inupm_domain::MemberId;
use inupm_media::{Tile, TileKind};

#[cfg(target_os = "macos")]
pub use macos::Picture;
#[cfg(not(target_os = "macos"))]
pub use portable::Picture;

use crate::remote::Stay;

fn fit(kind: TileKind) -> ObjectFit {
    match kind {
        TileKind::Camera => ObjectFit::Cover,
        // Nothing of a screen may be cut off.
        TileKind::Screen => ObjectFit::Contain,
    }
}

/// What the media of a call say, for drawing it. Nothing is there for a call that
/// is only played.
#[derive(Clone, Copy)]
pub struct Live<'a> {
    pub stay: &'a Stay,
    pub pictures: &'a HashMap<Tile, Entity<Picture>>,
}

impl Live<'_> {
    /// A picture that has something to show.
    pub fn picture(&self, member: MemberId, kind: TileKind, cx: &App) -> Option<Entity<Picture>> {
        let picture = self.pictures.get(&self.stay.tile(member, kind)?)?;
        picture.read(cx).is_there().then(|| picture.clone())
    }
}
