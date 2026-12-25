use std::{collections::HashMap, sync::Arc};

use gpui_kit::{App, Bounds, Corners, Pixels, RenderImage, Window};

use crate::art::Sprite;

/// Rasters of the drawings at the current zoom. Like glyphs, they are made
/// the first time they are painted and then reused.
#[derive(Default)]
pub struct Sprites {
    /// Device pixels per office unit.
    scale: f32,
    images: HashMap<Sprite, Option<Arc<RenderImage>>>,
}

impl Sprites {
    /// Prepares for painting at `scale` device pixels per unit. Whole steps
    /// keep a pinch from redrawing everything on every frame.
    pub fn prepare(&mut self, scale: f32, window: &mut Window, cx: &mut App) {
        let scale = scale.ceil().clamp(1., 4.);
        if (scale - self.scale).abs() < f32::EPSILON {
            return;
        }
        self.scale = scale;
        for image in self.images.drain().filter_map(|(_, image)| image) {
            cx.drop_image(image, Some(window));
        }
    }

    pub fn paint(
        &mut self,
        sprite: Sprite,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // The renderer doubles the scale it is given.
        let scale = self.scale / 2.;
        let image = self.images.entry(sprite).or_insert_with(|| {
            cx.svg_renderer()
                .render_single_frame(sprite.svg().as_bytes(), scale)
                .inspect_err(|error| eprintln!("{sprite:?} could not be drawn: {error}"))
                .ok()
        });
        if let Some(image) = image.clone()
            && let Err(error) =
                window.paint_image(bounds, bounds, Corners::default(), image, 0, false)
        {
            eprintln!("{sprite:?} could not be painted: {error}");
        }
    }
}
