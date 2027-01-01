//! GPUI draws no surfaces on Windows and Linux. macOS only tests this.

use std::sync::Arc;

use gpui_kit::{
    AppContext, Context, IntoElement, ParentElement, Render, RenderImage, Styled, StyledImage,
    Task, Window, div, img,
};
use inupm_media::TileKind;

use super::fit;

/// Width, height, and blue, green, red, and alpha of every pixel.
type Pixels = (u32, u32, Vec<u8>);

pub struct Picture {
    kind: TileKind,
    /// The only one that is held: GPUI frees the one before with the next frame.
    image: Option<Arc<RenderImage>>,
    _frames: Task<()>,
}

impl Picture {
    // shortcut: every picture is as large as it came, scale it to its tile if the uploads show in a profile
    #[cfg(not(target_os = "macos"))]
    pub fn new(kind: TileKind, mut frames: inupm_media::Frames, cx: &mut Context<Self>) -> Self {
        let first = frames.latest();
        let next = async move || frames.next().await;
        Self::follow(kind, first, next, |it| it.bgra((1920, 1080)), cx)
    }

    fn follow<F: Send + 'static>(
        kind: TileKind,
        mut first: Option<F>,
        mut next: impl AsyncFnMut() -> Option<F> + 'static,
        pixels: fn(&F) -> Pixels,
        cx: &mut Context<Self>,
    ) -> Self {
        let frames = cx.spawn(async move |this, cx| {
            loop {
                let frame = match first.take() {
                    Some(frame) => frame,
                    None => match next().await {
                        Some(frame) => frame,
                        None => return,
                    },
                };
                // Whatever comes meanwhile is skipped but for the latest.
                let drawing = cx.background_spawn(async move { image_of(pixels(&frame)) });
                let Some(image) = drawing.await else {
                    continue;
                };
                let is_shown = this.update(cx, |this, cx| {
                    this.image = Some(image);
                    cx.notify();
                });
                if is_shown.is_err() {
                    return;
                }
            }
        });
        Self {
            kind,
            image: None,
            _frames: frames,
        }
    }

    pub fn is_there(&self) -> bool {
        self.image.is_some()
    }
}

/// GPUI wants the bytes as they come, although the type speaks of red first.
fn image_of((width, height, bytes): Pixels) -> Option<Arc<RenderImage>> {
    let pixels = image::RgbaImage::from_raw(width, height, bytes)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

impl Render for Picture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let image = self.image.clone();
        let image = image.map(|it| img(it).object_fit(fit(self.kind)).size_full());
        div().size_full().children(image)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::{Entity, TestAppContext, test::TestWindowExt};

    use super::*;

    const PACE: Duration = Duration::from_millis(33);

    struct Page(Option<Entity<Picture>>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children(self.0.clone())
        }
    }

    #[gpui_kit::test]
    async fn only_the_latest_image_is_kept(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let opening = cx.update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
                let timer = cx.background_executor().clone();
                let mut count = 0_u8;
                let next = async move || {
                    timer.timer(PACE).await;
                    count += 1;
                    Some(count)
                };
                // The third one is broken.
                let pixels = |count: &u8| (4, 2, vec![*count; if *count == 3 { 5 } else { 32 }]);
                let picture =
                    cx.new(|cx| Picture::follow(TileKind::Camera, Some(0), next, pixels, cx));
                cx.new(|_| Page(Some(picture)))
            })
        });
        let (window, page) = opening.await.expect("a window");
        let paint = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            let painted = cx.update_window(window, |_, window, cx| window.render_frame(cx));
            painted.expect("a window");
            cx.run_until_parked();
        };
        let picture = page.read_with(cx, |page, _| page.0.clone().expect("a picture"));
        let mut images = Vec::new();
        for _ in 0..6 {
            paint(cx);
            picture.read_with(cx, |picture, _| {
                assert!(picture.is_there());
                let image = picture.image.as_ref().expect("an image");
                images.push((image.as_bytes(0).expect("pixels")[0], Arc::downgrade(image)));
            });
            cx.executor().advance_clock(PACE);
        }
        paint(cx);
        assert_eq!(
            images.iter().map(|it| it.0).collect::<Vec<_>>(),
            [0, 1, 2, 2, 4, 5]
        );
        assert!(images.iter().all(|it| it.1.upgrade().is_none()));

        let last = picture.read_with(cx, |it, _| it.image.as_ref().map(Arc::downgrade));
        let last = last.expect("an image");
        assert!(last.upgrade().is_some());
        drop(picture);
        page.update(cx, |page, cx| {
            page.0 = None;
            cx.notify();
        });
        paint(cx);
        assert!(last.upgrade().is_none(), "gone with its tile");
    }
}
