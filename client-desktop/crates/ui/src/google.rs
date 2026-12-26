//! The mark of Google on the button that signs in with it. Its form and its
//! colours are theirs, so it never follows the theme.

use std::sync::{Arc, LazyLock};

use gpui_kit::{App, Image, ImageFormat, IntoElement, RenderOnce, Styled, Window, img, rems};

static MARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let bytes = include_bytes!("../assets/google.svg");
    Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))
});

/// Its name must be available next to it.
#[derive(IntoElement)]
pub struct GoogleMark {
    size: f32,
}

impl GoogleMark {
    /// `size` is in rem.
    pub fn new(size: f32) -> Self {
        Self { size }
    }
}

impl RenderOnce for GoogleMark {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        // Decoded once, away from the main thread, and then shared.
        img(MARK.clone()).flex_none().size(rems(self.size))
    }
}
