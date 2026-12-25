//! Colour schemes. Every scheme is the bundled theme carried over to two seed
//! colours, so a new scheme cannot forget a colour.

use std::fmt::Write;

use gpui_kit::Hsla;

use crate::{
    color::{Shift, color, parse, readable, to_hex},
    preferences::Scheme,
    tokens::{AppTokens, Tint},
};

/// Seeds of the bundled theme.
const COBALT: u32 = 0x0033_55E0;
const LIGHT_ACCENT: [&str; 3] = ["3355E0", "2744C0", "1F379E"];
const DARK_ACCENT: [&str; 3] = ["9DB0FF", "B4C2FF", "8298F5"];
/// Filled buttons, which are neutral unless asked otherwise.
const LIGHT_BUTTON: [&str; 3] = ["1C1E2E", "33364C", "0F1020"];
const DARK_BUTTON: [&str; 3] = ["F0F1F8", "D9DBE8", "C4C7D8"];
/// Success, warning, and danger mean the same in every scheme.
const STATES: [&str; 6] = ["1E7A50", "9A530C", "C5343B", "74D6A6", "F2B26B", "FF9292"];
/// The palest and the darkest surfaces that carry accent text.
const LIGHT_SURFACE: u32 = 0x00F3_F4F9;
const DARK_SURFACE: u32 = 0x0032_3646;
/// Leaves room for text on tinted backgrounds, which need 4.5.
const TEXT: f32 = 4.7;

/// The hue that stands for blocked, overdue, and mentions, and how close an
/// accent may come to it. Both are parts of a full turn.
const RED: f32 = 357. / 360.;
const RED_REACH: f32 = 15. / 360.;

/// Moves a red accent to the nearest hue that nobody takes for a warning.
fn apart_from_red(accent: Hsla) -> Hsla {
    let distance = (accent.h - RED + 0.5).rem_euclid(1.) - 0.5;
    if accent.s < 0.25 || distance.abs() >= RED_REACH {
        return accent;
    }
    Hsla {
        h: (RED + RED_REACH.copysign(distance)).rem_euclid(1.),
        ..accent
    }
}

/// The two colours a scheme grows from. Only the hue and strength of `frame`
/// count: its lightness follows from the light or dark theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seeds {
    pub accent: u32,
    pub frame: u32,
}

impl Default for Seeds {
    fn default() -> Self {
        Self {
            accent: COBALT,
            frame: COBALT,
        }
    }
}

impl Scheme {
    /// `None` for the scheme people make themselves.
    pub fn seeds(self) -> Option<Seeds> {
        let (accent, frame) = match self {
            Self::Cobalt => (COBALT, COBALT),
            Self::Lagoon => (0x000E_7490, 0x0012_9FB0),
            Self::Forest => (0x001F_7A4D, 0x002F_9A63),
            Self::Cocoa => (0x008A_5A2B, 0x00B9_8A4E),
            Self::Dusk => (0x00B8_4A0A, 0x00EE_8A4A),
            Self::Rose => (0x00B8_2A74, 0x00E0_66A0),
            Self::Grape => (0x0076_38D8, 0x009A_62F0),
            Self::Graphite => (0x003F_4756, 0x0076_7C88),
            Self::Custom => return None,
        };
        Some(Seeds { accent, frame })
    }
}

/// The colours that show what a scheme looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swatch {
    pub frame: [Hsla; 2],
    pub card: Hsla,
    pub line: Hsla,
    pub accent: Hsla,
}

/// Turns the bundled colours into those of one scheme.
#[derive(Clone, Debug)]
pub struct Palette {
    accent: Shift,
    neutral: Shift,
    /// Text, hover, and pressed.
    light: [Hsla; 3],
    dark: [Hsla; 3],
    tints_buttons: bool,
}

impl Palette {
    pub fn new(seeds: Seeds, tints_buttons: bool) -> Self {
        let base = color(COBALT);
        let seed = apart_from_red(color(seeds.accent));
        let light = readable(seed, color(LIGHT_SURFACE), TEXT);
        let dark = if seeds.accent == COBALT {
            color(0x009D_B0FF)
        } else {
            let soft = Hsla {
                l: seed.l.max(0.68),
                ..seed
            };
            readable(soft, color(DARK_SURFACE), TEXT)
        };
        let scaled = |color: Hsla, factor: f32| Hsla {
            l: color.l * factor,
            ..color
        };
        Self {
            accent: Shift::new(base, seed, 0.5),
            neutral: Shift::new(base, color(seeds.frame), 0.4),
            light: [light, scaled(light, 0.85), scaled(light, 0.7)],
            dark: [
                dark,
                Hsla {
                    l: dark.l + (1. - dark.l) * 0.3,
                    ..dark
                },
                scaled(dark, 0.9),
            ],
            tints_buttons,
        }
    }

    pub fn swatch(&self, is_dark: bool) -> Swatch {
        let tokens = AppTokens::bundled(is_dark);
        let (card, line, accent) = if is_dark {
            (0x001D_1F2A, 0x0037_3B4B, self.dark[0])
        } else {
            (0x00FF_FFFF, 0x00E1_E4EE, self.light[0])
        };
        Swatch {
            frame: tokens.frame.map(|color| self.neutral.apply(color)),
            card: self.neutral.apply(color(card)),
            line: self.neutral.apply(color(line)),
            accent,
        }
    }

    /// The theme file with every colour moved to this scheme.
    pub fn recolour(&self, theme: &str) -> String {
        let mut result = String::with_capacity(theme.len());
        let mut rest = theme;
        while let Some(start) = rest.find("\"#") {
            let (before, hex) = rest.split_at(start + 2);
            result.push_str(before);
            let known = hex.get(..6).and_then(|hex| Some((hex, parse(hex)?)));
            rest = match known {
                Some((digits, value)) => {
                    let color = self.replace(digits, color(value));
                    // Writing to a string cannot fail.
                    let _ = write!(result, "{:06X}", to_hex(color));
                    &hex[6..]
                }
                None => hex,
            };
        }
        result.push_str(rest);
        result
    }

    fn replace(&self, digits: &str, color: Hsla) -> Hsla {
        let place = |family: [&str; 3]| family.iter().position(|member| *member == digits);
        if let Some(ix) = place(LIGHT_ACCENT) {
            return self.light[ix];
        }
        if let Some(ix) = place(DARK_ACCENT) {
            return self.dark[ix];
        }
        if self.tints_buttons {
            if let Some(ix) = place(LIGHT_BUTTON) {
                return self.light[ix];
            }
            if let Some(ix) = place(DARK_BUTTON) {
                return self.dark[ix];
            }
        }
        if STATES.contains(&digits) {
            return color;
        }
        self.neutral.apply(color)
    }

    pub fn tokens(&self, bundled: &AppTokens) -> AppTokens {
        let mut tokens = bundled.clone();
        for color in &mut tokens.frame {
            *color = self.neutral.apply(*color);
        }
        tokens.shadow = self.neutral.apply(tokens.shadow);
        tokens.lane = self.neutral.apply(tokens.lane);
        tokens.own_message = self.accent.apply(tokens.own_message);
        let fill = self.accent.apply(tokens.mention.fill);
        let ink = self.accent.apply(tokens.mention.ink);
        tokens.mention = Tint {
            fill,
            ink: readable(ink, fill, TEXT),
        };
        tokens.you = readable(self.accent.apply(tokens.you), color(0x00FF_FFFF), TEXT);
        tokens
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{color::contrast, preferences::Setting};

    /// The offered schemes and a sweep through everything people can pick.
    fn seeds() -> Vec<Seeds> {
        let hues = (0..24u8).flat_map(|step| {
            [(1., 0.5), (0.6, 0.2), (0.3, 0.85)].map(|(s, l)| {
                to_hex(Hsla {
                    h: f32::from(step) / 24.,
                    s,
                    l,
                    a: 1.,
                })
            })
        });
        let picked: Vec<u32> = hues
            .chain([0x0000_0000, 0x0080_8080, 0x00FF_FFFF])
            .collect();
        let swept = picked.iter().map(|&seed| Seeds {
            accent: seed,
            frame: seed,
        });
        Scheme::ALL
            .iter()
            .filter_map(|scheme| scheme.seeds())
            .chain(swept)
            .collect()
    }

    fn check(ink: Hsla, surface: Hsla, ratio: f32, what: &str, seeds: Seeds) {
        let found = contrast(ink, surface);
        assert!(found >= ratio, "{what} has {found:.2} with {seeds:06X?}");
    }

    #[test]
    fn text_stays_readable_in_every_scheme() {
        for seeds in seeds() {
            let palette = Palette::new(seeds, true);
            let white = color(0x00FF_FFFF);
            check(white, palette.light[0], 4.5, "a filled button", seeds);
            check(
                color(0x0016_171F),
                palette.dark[0],
                4.5,
                "a dark one",
                seeds,
            );
            for (is_dark, muted, text, surfaces) in [
                (
                    false,
                    0x005F_637A,
                    0x001A_1C2B,
                    [0x00FF_FFFF, 0x00F3_F4F9, 0x00EB_EDF6],
                ),
                (
                    true,
                    0x00A6_AABF,
                    0x00EC_EDF5,
                    [0x001D_1F2A, 0x0027_2A37, 0x0012_131B],
                ),
            ] {
                let tokens = palette.tokens(AppTokens::bundled(is_dark));
                let accent = palette.swatch(is_dark).accent;
                let [muted, text] = [muted, text].map(|ink| palette.neutral.apply(color(ink)));
                let surfaces = surfaces.map(|surface| palette.neutral.apply(color(surface)));
                for surface in surfaces.into_iter().chain(tokens.frame) {
                    check(muted, surface, 4.5, "secondary text", seeds);
                }
                for surface in &surfaces[..2] {
                    check(accent, *surface, 4.5, "a link", seeds);
                }
                check(text, tokens.own_message, 7., "an own message", seeds);
                check(muted, tokens.own_message, 4.5, "its edited mark", seeds);
                check(
                    tokens.mention.ink,
                    tokens.mention.fill,
                    4.5,
                    "a mention",
                    seeds,
                );
                check(white, tokens.you, 4.5, "the own name", seeds);
            }
        }
    }

    #[test]
    fn a_scheme_keeps_the_colours_of_states() {
        let palette = Palette::new(Scheme::Rose.seeds().expect("a preset"), false);
        let theme = palette.recolour(r##"{"a": "#C5343B", "b": "#3355E01F", "c": "Rose"}"##);
        let accent = to_hex(palette.light[0]);
        assert_eq!(
            theme,
            format!(r##"{{"a": "#C5343B", "b": "#{accent:06X}1F", "c": "Rose"}}"##)
        );
    }

    #[test]
    fn filled_buttons_take_the_accent_only_when_asked() {
        let seeds = Scheme::Forest.seeds().expect("a preset");
        let button = color(0x001C_1E2E);
        let accent = Palette::new(seeds, false).light[0];
        assert_ne!(Palette::new(seeds, false).replace("1C1E2E", button), accent);
        assert_eq!(Palette::new(seeds, true).replace("1C1E2E", button), accent);
    }

    #[test]
    fn no_accent_looks_like_a_warning() {
        for hue in 0u8..=255 {
            let accent = apart_from_red(Hsla {
                h: f32::from(hue) / 255.,
                s: 0.7,
                l: 0.5,
                a: 1.,
            });
            let distance = (accent.h - RED + 0.5).rem_euclid(1.) - 0.5;
            assert!(distance.abs() > RED_REACH - 0.001, "{hue}: {distance}");
        }
        for scheme in Scheme::ALL.iter().filter_map(|scheme| scheme.seeds()) {
            let accent = color(scheme.accent);
            assert_eq!(apart_from_red(accent), accent);
        }
    }
}
