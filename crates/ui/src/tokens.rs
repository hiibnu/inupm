use std::{rc::Rc, sync::LazyLock};

use gpui_kit::{App, Global, Hsla, component::ActiveTheme};
use inupm_domain::{MemberId, Presence};

use crate::{color::color, scheme::Palette};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub fill: Hsla,
    pub ink: Hsla,
}

/// Colours the component theme has no role for.
#[derive(Clone, Debug)]
pub struct AppTokens {
    /// The window behind every surface, from top left to bottom right.
    pub frame: [Hsla; 2],
    /// Shadow colour at its base strength. See [`crate::Elevation`].
    pub shadow: Hsla,
    /// Unread mentions. Nothing else uses it.
    pub badge: Tint,
    /// The current member's own messages.
    pub own_message: Hsla,
    pub mention: Tint,
    /// Behind words that a search found. The same in every scheme, like the
    /// marker pen it stands for.
    pub found: Hsla,
    /// Behind white text that says "you" in the office.
    pub you: Hsla,
    /// Behind the cards of a board column, darker than the cards themselves.
    pub lane: Hsla,
    /// The map around the office.
    pub outside: Hsla,
    /// Laid over the office after dark.
    pub night: Hsla,
    presence: [Hsla; 5],
    pastels: [Tint; 6],
    /// Behind portraits. Dark enough hair and skin must stand out on these.
    portraits: [Hsla; 6],
}

impl AppTokens {
    /// The colours of the default scheme.
    pub(crate) fn bundled(is_dark: bool) -> &'static Self {
        if is_dark { &DARK } else { &LIGHT }
    }

    /// A person keeps one tint everywhere, because it follows their ID.
    pub fn person(&self, member: MemberId) -> Hsla {
        // The second term keeps people six IDs apart, who often sit in the
        // same column of desks, from sharing a tint.
        let key = member.0 + member.0 / 6;
        self.portraits[usize::try_from(key % 6).unwrap_or(0)]
    }

    /// Tells neighbouring objects such as channels and projects apart.
    pub fn pastel(&self, key: u64) -> Tint {
        self.pastels[usize::try_from(key % 6).unwrap_or(0)]
    }

    /// Whether the office is drawn after dark.
    pub fn is_night(&self) -> bool {
        self.night.a > 0.
    }

    /// Presence on a dark label, whatever the theme.
    pub fn presence_on_dark(&self, presence: Presence) -> Hsla {
        DARK.presence(presence)
    }

    /// Always paired with a shape or a label. Never used for anything else.
    pub fn presence(&self, presence: Presence) -> Hsla {
        self.presence[match presence {
            Presence::Open => 0,
            Presence::Focusing => 1,
            Presence::InConversation => 2,
            Presence::Away => 3,
            Presence::Offline => 4,
        }]
    }
}

static LIGHT: LazyLock<AppTokens> = LazyLock::new(|| AppTokens {
    frame: [color(0x00E3_E9F7), color(0x00F1_ECF6)],
    shadow: color(0x0025_2B52).opacity(0.075),
    badge: tint(0x00D6_333C, 0x00FF_FFFF),
    own_message: color(0x00E9_EEFE),
    mention: tint(0x00DC_E4FF, 0x0027_44BE),
    found: color(0x00FF_E08A),
    you: color(0x0027_44BE),
    lane: color(0x00F1_F2F8),
    outside: color(0x00DD_E6DC),
    night: color(0x0000_0000).opacity(0.),
    presence: [
        color(0x001F_9D66),
        color(0x00D9_4A3D),
        color(0x003F_6BE8),
        color(0x00C2_7C0E),
        color(0x0084_899E),
    ],
    pastels: [
        tint(0x00D5_F0E3, 0x001B_5E42),
        tint(0x00D8_E8FD, 0x0024_4F8C),
        tint(0x00E7_E1FC, 0x0054_3FA0),
        tint(0x00FE_E4D3, 0x008A_4316),
        tint(0x00FC_DFE8, 0x008F_2F55),
        tint(0x00FA_EDC4, 0x006E_520D),
    ],
    portraits: [
        color(0x00D5_F0E3),
        color(0x00D8_E8FD),
        color(0x00E7_E1FC),
        color(0x00FE_E4D3),
        color(0x00FC_DFE8),
        color(0x00FA_EDC4),
    ],
});

static DARK: LazyLock<AppTokens> = LazyLock::new(|| AppTokens {
    frame: [color(0x0011_141F), color(0x0019_1622)],
    shadow: color(0x0000_0000).opacity(0.3),
    badge: tint(0x00E0_4A52, 0x00FF_FFFF),
    own_message: color(0x002A_3150),
    mention: tint(0x0033_3E70, 0x00C5_D1FF),
    found: color(0x0066_4E12),
    you: color(0x0027_44BE),
    lane: color(0x0016_1821),
    outside: color(0x0019_211E),
    night: color(0x0014_1638).opacity(0.2),
    presence: [
        color(0x0046_CF91),
        color(0x00FF_7D70),
        color(0x007F_A0FF),
        color(0x00EF_B048),
        color(0x008D_92A8),
    ],
    pastels: [
        tint(0x0024_4A3C, 0x00BD_EED6),
        tint(0x0026_405F, 0x00C6_DEFC),
        tint(0x003C_3560, 0x00DC_D3FF),
        tint(0x0058_3A28, 0x00FF_D8BF),
        tint(0x0056_3042, 0x00FF_D0DF),
        tint(0x004D_4223, 0x00F7_E3A4),
    ],
    portraits: [
        color(0x006F_B095),
        color(0x006E_9BD1),
        color(0x009A_8AD6),
        color(0x00D0_9A74),
        color(0x00CF_86A2),
        color(0x00C2_A963),
    ],
});

/// The tokens of the chosen scheme, for the light and the dark theme.
struct Chosen {
    light: Rc<AppTokens>,
    dark: Rc<AppTokens>,
}

impl Global for Chosen {}

/// Without a palette the bundled colours apply.
pub(crate) fn apply(palette: Option<&Palette>, cx: &mut App) {
    let [light, dark] = [false, true].map(|is_dark| {
        let bundled = AppTokens::bundled(is_dark);
        Rc::new(palette.map_or_else(|| bundled.clone(), |palette| palette.tokens(bundled)))
    });
    cx.set_global(Chosen { light, dark });
}

pub fn app_tokens(cx: &App) -> Rc<AppTokens> {
    let chosen = cx.global::<Chosen>();
    let is_dark = cx.theme().is_dark();
    Rc::clone(if is_dark { &chosen.dark } else { &chosen.light })
}

fn tint(fill: u32, ink: u32) -> Tint {
    Tint {
        fill: color(fill),
        ink: color(ink),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::contrast;

    #[test]
    fn text_is_readable_on_every_tint() {
        for tokens in [&*LIGHT, &*DARK] {
            for tint in tokens.pastels.iter().chain([&tokens.mention]) {
                assert!(contrast(tint.fill, tint.ink) >= 4.5);
            }
        }
        assert!(contrast(LIGHT.badge.fill, LIGHT.badge.ink) >= 4.5);
        // Counts are bold, and their colour is not their only sign.
        assert!(contrast(DARK.badge.fill, DARK.badge.ink) >= 3.0);
    }

    #[test]
    fn found_words_stay_readable() {
        for (tokens, text) in [(&*LIGHT, 0x001A_1C2B), (&*DARK, 0x00EC_EDF5)] {
            assert!(contrast(tokens.found, color(text)) >= 4.5);
            assert!(contrast(tokens.found, tokens.mention.ink) >= 4.5);
        }
    }

    #[test]
    fn presence_stands_out_from_the_surface_behind_it() {
        for (tokens, surface) in [(&*LIGHT, 0x00FF_FFFF), (&*DARK, 0x001D_1F2A)] {
            for presence in tokens.presence {
                assert!(contrast(presence, color(surface)) >= 3.0);
            }
        }
    }
}
