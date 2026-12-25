//! Colour arithmetic for schemes: moving hues and keeping text readable.

use gpui_kit::{Hsla, Rgba, rgb};

const STEP: f32 = 0.01;
/// Enough for less than one step of an eight-bit channel.
const HALVINGS: usize = 12;

pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// `#RRGGBB` as a number, with or without the leading sign.
pub fn parse(hex: &str) -> Option<u32> {
    let digits = hex.strip_prefix('#').unwrap_or(hex);
    (digits.len() == 6)
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

/// The opposite of [`color`]. Transparency is lost.
pub fn to_hex(color: Hsla) -> u32 {
    let Rgba { r, g, b, .. } = color.into();
    [r, g, b].into_iter().fold(0, |hex, channel| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the value is between 0 and 255"
        )]
        let byte = (channel.clamp(0., 1.) * 255.).round() as u32;
        hex << 8 | byte
    })
}

fn luminance(color: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = color.into();
    let linear = |channel: f32| {
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// WCAG contrast between two opaque colours.
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Darkens `ink` on a light surface, or lightens it on a dark one, until it
/// reaches `ratio`. A colour that already does stays as it is.
pub fn readable(mut ink: Hsla, surface: Hsla, ratio: f32) -> Hsla {
    let step = if luminance(surface) > 0.18 {
        -STEP
    } else {
        STEP
    };
    while contrast(ink, surface) < ratio && (0.0..=1.0).contains(&(ink.l + step)) {
        ink.l += step;
    }
    ink
}

/// Carries the colours of one family over to another hue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    hue: f32,
    saturation: f32,
}

impl Shift {
    /// From the family of `base` to that of `seed`. A seed at least as vivid as
    /// `vivid` keeps the full saturation, a grey one removes it.
    pub fn new(base: Hsla, seed: Hsla, vivid: f32) -> Self {
        Self {
            hue: seed.h - base.h,
            saturation: (seed.s / vivid).min(1.),
        }
    }

    /// Keeps the luminance, and with it every contrast the colour had: equally
    /// light blue and yellow look far from equally bright.
    pub fn apply(self, color: Hsla) -> Hsla {
        let mut shifted = Hsla {
            h: (color.h + self.hue).rem_euclid(1.),
            s: color.s * self.saturation,
            ..color
        };
        let target = luminance(color);
        let (mut low, mut high) = (0., 1.);
        for _ in 0..HALVINGS {
            shifted.l = f32::midpoint(low, high);
            if luminance(shifted) < target {
                low = shifted.l;
            } else {
                high = shifted.l;
            }
        }
        shifted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_survives_a_round_trip() {
        for hex in [0x0033_55E0, 0x0000_0000, 0x00FF_FFFF, 0x00C2_570C] {
            assert_eq!(to_hex(color(hex)), hex);
        }
        assert_eq!(parse("#3355E0"), Some(0x0033_55E0));
        assert_eq!(parse("3355e0"), Some(0x0033_55E0));
        assert_eq!(parse("#3355E"), None);
        assert_eq!(parse("#33-5E0"), None);
    }

    #[test]
    fn a_colour_changes_only_as_far_as_reading_needs() {
        let white = color(0x00FF_FFFF);
        let cobalt = color(0x0033_55E0);
        assert_eq!(readable(cobalt, white, 4.5), cobalt);
        let yellow = readable(color(0x00FF_E600), white, 4.5);
        assert!((4.5..5.2).contains(&contrast(yellow, white)));
    }
}
