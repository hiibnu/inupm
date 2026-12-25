use gpui_kit::{App, BoxShadow, Styled, px};

use crate::app_tokens;

/// The three heights a surface can have above the window frame.
pub trait Elevation: Styled + Sized {
    /// A small object resting on a surface: a selected row, a task card.
    fn raised(self, cx: &App) -> Self {
        self.shadow(layers(cx, &[(1., 2., 1.), (3., 8., 0.6)]))
    }

    /// A large surface resting on the frame.
    fn sheet(self, cx: &App) -> Self {
        self.shadow(layers(cx, &[(1., 3., 0.8), (10., 32., 1.)]))
    }

    /// Something above the content: the composer, map controls.
    fn floating(self, cx: &App) -> Self {
        self.shadow(layers(cx, &[(1., 3., 1.), (8., 24., 1.4)]))
    }
}

impl<T: Styled> Elevation for T {}

/// Offset, blur, and strength of each layer.
fn layers(cx: &App, layers: &[(f32, f32, f32)]) -> Vec<BoxShadow> {
    let ink = app_tokens(cx).shadow;
    layers
        .iter()
        .map(|&(offset, blur, strength)| {
            BoxShadow::new(px(0.), px(offset), ink.opacity(strength)).blur_radius(px(blur))
        })
        .collect()
}
