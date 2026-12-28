//! The moving pictures in a call. Each one draws itself, so a page of them does
//! not wait for the slowest.

use std::collections::HashMap;

use gpui_kit::{App, Context, Entity, IntoElement, Render, Task, Window, div};
use inupm_domain::MemberId;
use inupm_media::{Frame, Frames, Tile, TileKind};

use crate::remote::Stay;

pub struct Picture {
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "only macOS draws pictures of calls so far")
    )]
    kind: TileKind,
    frame: Option<Frame>,
    _frames: Task<()>,
}

impl Picture {
    pub fn new(kind: TileKind, mut frames: Frames, cx: &mut Context<Self>) -> Self {
        Self {
            kind,
            frame: frames.latest(),
            _frames: cx.spawn(async move |this, cx| {
                while let Some(frame) = frames.next().await {
                    let is_shown = this.update(cx, |this, cx| {
                        this.frame = Some(frame);
                        cx.notify();
                    });
                    if is_shown.is_err() {
                        return;
                    }
                }
            }),
        }
    }
}

impl Render for Picture {
    #[cfg(target_os = "macos")]
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::{ObjectFit, ParentElement, Styled, surface};

        let fit = match self.kind {
            TileKind::Camera => ObjectFit::Cover,
            // Nothing of a screen may be cut off.
            TileKind::Screen => ObjectFit::Contain,
        };
        let frame = self.frame.as_ref();
        let frame = frame.map(|it| surface(it.pixels()).object_fit(fit).size_full());
        div().size_full().children(frame)
    }

    #[cfg(not(target_os = "macos"))]
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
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
        picture.read(cx).frame.is_some().then(|| picture.clone())
    }
}
