use gpui_kit::{Context, IntoElement, ParentElement, Render, Styled, Task, Window, div, surface};
use inupm_media::{Frame, Frames, TileKind};

use super::fit;

pub struct Picture {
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

    pub fn is_there(&self) -> bool {
        self.frame.is_some()
    }
}

impl Render for Picture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let frame = self.frame.as_ref();
        let frame = frame.map(|it| surface(it.pixels()).object_fit(fit(self.kind)).size_full());
        div().size_full().children(frame)
    }
}
