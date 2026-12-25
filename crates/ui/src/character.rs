//! People as small illustrated characters. One drawing serves as the avatar in
//! chat and as the figure that walks through the office.

use gpui_kit::Hsla;
use inupm_domain::{Hair, Look};

use crate::color::{color, parse};

/// Width and height of a figure in office units. The feet stand at
/// `FIGURE_FEET` below the top.
pub const FIGURE_WIDTH: f32 = 48.;
pub const FIGURE_HEIGHT: f32 = 66.;
pub const FIGURE_FEET: f32 = 60.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Facing {
    Front,
    Back,
    Left,
    Right,
}

/// What the legs do: which foot is forward, or sitting down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Step {
    #[default]
    Standing,
    LeftFoot,
    RightFoot,
    Seated,
}

struct Shade {
    base: &'static str,
    dark: &'static str,
}

const fn shade(base: &'static str, dark: &'static str) -> Shade {
    Shade { base, dark }
}

const SKIN: [Shade; 4] = [
    shade("#FBDCC4", "#EFBE9F"),
    shade("#F0C29C", "#DDA37A"),
    shade("#D69D70", "#BD8052"),
    shade("#A86F48", "#8D5834"),
];

const HAIR: [Shade; 6] = [
    shade("#2B2530", "#1B171F"),
    shade("#5A3A2C", "#43291E"),
    shade("#5C7FA8", "#466488"),
    shade("#B5663C", "#95502B"),
    shade("#D98C86", "#BE6F69"),
    shade("#A9A6AE", "#8B8891"),
];

const OUTFIT: [Shade; 8] = [
    shade("#3E63DD", "#2F4FBD"),
    shade("#E5684F", "#C75039"),
    shade("#2E9E76", "#21805E"),
    shade("#F2B33D", "#D8972A"),
    shade("#7A5BC7", "#6346AB"),
    shade("#4A5468", "#38404F"),
    shade("#E98BAE", "#D06E93"),
    shade("#2F9DB5", "#237F94"),
];

/// The colours a [`Look`] picks from, in the order of its numbers.
pub struct LookColors {
    pub skin: Vec<Hsla>,
    pub hair: Vec<Hsla>,
    pub outfit: Vec<Hsla>,
}

pub fn look_colors() -> LookColors {
    let bases = |palette: &[Shade]| {
        palette
            .iter()
            .filter_map(|shade| parse(shade.base).map(color))
            .collect()
    };
    LookColors {
        skin: bases(&SKIN),
        hair: bases(&HAIR),
        outfit: bases(&OUTFIT),
    }
}

const INK: &str = "#2A2431";

fn pick<const N: usize>(palette: &'static [Shade; N], ix: u8) -> &'static Shade {
    &palette[usize::from(ix) % N]
}

/// Head and shoulders, for avatars.
pub fn portrait_svg(look: Look) -> String {
    let body = torso(look, Facing::Front, 0.);
    let head = head(look, Facing::Front);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40" viewBox="5 4 38 38">{}{body}{head}</svg>"#,
        behind_head(look, Facing::Front),
    )
}

/// The whole figure, for the office.
pub fn figure_svg(look: Look, facing: Facing, step: Step) -> String {
    let lift = match step {
        Step::Standing | Step::Seated => 0.,
        Step::LeftFoot | Step::RightFoot => -1.,
    };
    let shadow = if step == Step::Seated {
        ""
    } else {
        r##"<ellipse cx="24" cy="60" rx="13" ry="3.6" fill="#1B1824" opacity=".16"/>"##
    };
    // Side views are drawn once, facing right.
    let mirror = if facing == Facing::Left {
        r#"transform="translate(48 0) scale(-1 1)""#
    } else {
        ""
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="66" viewBox="0 0 48 66">{shadow}<g {mirror}>{legs}<g transform="translate(0 {lift})">{behind}{torso}{head}</g></g></svg>"#,
        legs = legs(facing, step),
        behind = behind_head(look, facing),
        torso = torso(look, facing, swing(step)),
        head = head(look, facing),
    )
}

fn swing(step: Step) -> f32 {
    match step {
        Step::Standing | Step::Seated => 0.,
        Step::LeftFoot => 1.,
        Step::RightFoot => -1.,
    }
}

fn is_side(facing: Facing) -> bool {
    matches!(facing, Facing::Left | Facing::Right)
}

fn legs(facing: Facing, step: Step) -> String {
    if step == Step::Seated {
        return r##"<rect x="15" y="46" width="18" height="10" rx="4.5" fill="#3A3F55"/>"##
            .to_owned();
    }
    let swing = swing(step);
    let leg = |x: f32, y: f32| {
        format!(
            r##"<rect x="{x}" y="46" width="7" height="{h}" rx="3" fill="#3A3F55"/><rect x="{shoe}" y="{foot}" width="8.4" height="4.4" rx="2.2" fill="#F7F7FA"/><rect x="{shoe}" y="{sole}" width="8.4" height="1.6" rx=".8" fill="#C9CBD6"/>"##,
            h = 12. + y,
            shoe = x - 0.7,
            foot = 56. + y,
            sole = 58.8 + y,
        )
    };
    if is_side(facing) {
        let stride = swing * 4.;
        format!("{}{}", leg(20.5 - stride, 0.), leg(20.5 + stride, 0.))
    } else {
        let lifted = |up: bool| if up { -2.5 } else { 0. };
        format!(
            "{}{}",
            leg(16.4, lifted(swing > 0.)),
            leg(24.6, lifted(swing < 0.))
        )
    }
}

fn torso(look: Look, facing: Facing, swing: f32) -> String {
    let outfit = pick(&OUTFIT, look.outfit);
    let skin = pick(&SKIN, look.skin);
    let (base, dark) = (outfit.base, outfit.dark);
    let arm = |x: f32, dy: f32, color: &str| {
        format!(
            r#"<rect x="{x}" y="{y}" width="6" height="13" rx="3" fill="{color}"/><circle cx="{hand}" cy="{palm}" r="2.6" fill="{skin}"/>"#,
            y = 36. + dy,
            hand = x + 3.,
            palm = 49. + dy,
            skin = skin.base,
        )
    };
    if is_side(facing) {
        return format!(
            r#"{far}<path d="M17 38q0-5 7-5t7 5v10q0 3-3 3h-8q-3 0-3-3z" fill="{base}"/><path d="M17 45v3q0 3 3 3h8q3 0 3-3v-3q-7 3-14 0z" fill="{dark}" opacity=".55"/>{near}"#,
            far = arm(21. - swing * 4., 0., dark),
            near = arm(21. + swing * 4., 0.3, dark),
        );
    }
    let neck = if facing == Facing::Front {
        format!(
            r##"<path d="M20.5 32h7v2.6q-3.500 3.400-7 0z" fill="{}"/><path d="M19.500 33.200q4.500 5.600 9 0" fill="none" stroke="#fff" stroke-opacity=".55" stroke-width="1.3" stroke-linecap="round"/>"##,
            skin.dark
        )
    } else {
        String::new()
    };
    format!(
        r#"{left}{right}<path d="M14 39.500q0-6.500 10-6.500t10 6.500v8.500q0 3-3 3h-14q-3 0-3-3z" fill="{base}"/><path d="M14 45v3q0 3 3 3h14q3 0 3-3v-3q-10 4-20 0z" fill="{dark}" opacity=".55"/>{neck}"#,
        left = arm(10.4, swing, dark),
        right = arm(31.6, -swing, dark),
    )
}

/// Hair that falls behind the head and shoulders.
fn behind_head(look: Look, facing: Facing) -> String {
    let hair = pick(&HAIR, look.hair_color);
    let (base, dark) = (hair.base, hair.dark);
    match (look.hair, facing) {
        (_, Facing::Back) => String::new(),
        (Hair::Long, Facing::Front) => {
            format!(
                r#"<path d="M9.500 20q0-14 14.500-14t14.500 14v17q0 3-4 3h-21q-4 0-4-3z" fill="{dark}"/>"#
            )
        }
        (Hair::Long, _) => {
            format!(r#"<path d="M9 20q0-13 14-13v31q0 2-3 2h-7q-4 0-4-4z" fill="{dark}"/>"#)
        }
        (Hair::Bob, _) => {
            format!(
                r#"<path d="M9 21q0-15 15-15t15 15v7q0 4-4.500 4h-21q-4.500 0-4.500-4z" fill="{dark}"/>"#
            )
        }
        (Hair::Bun, Facing::Front) => {
            format!(
                r#"<circle cx="24" cy="6.500" r="5" fill="{dark}"/><circle cx="24" cy="5.800" r="4" fill="{base}"/>"#
            )
        }
        (Hair::Bun, _) => {
            format!(
                r#"<circle cx="11" cy="11" r="5" fill="{dark}"/><circle cx="11" cy="10.300" r="4" fill="{base}"/>"#
            )
        }
        (Hair::Headscarf, _) => {
            format!(
                r#"<path d="M9.500 21q0-15 14.500-15t14.500 15v9q2 7-3 8.500h-23q-5-1.500-3-8.500z" fill="{dark}"/>"#
            )
        }
        _ => String::new(),
    }
}

fn head(look: Look, facing: Facing) -> String {
    let skin = pick(&SKIN, look.skin);
    let hair = pick(&HAIR, look.hair_color);
    match facing {
        Facing::Back => back_of_head(look, skin, hair),
        Facing::Front => {
            let ears = if matches!(look.hair, Hair::Headscarf | Hair::Bob | Hair::Long) {
                String::new()
            } else {
                format!(
                    r#"<circle cx="11.600" cy="23.500" r="2.800" fill="{0}"/><circle cx="36.400" cy="23.500" r="2.800" fill="{0}"/>"#,
                    skin.dark
                )
            };
            format!(
                r##"{ears}<rect x="11.500" y="9.500" width="25" height="24" rx="11.500" fill="{}"/><ellipse cx="16.300" cy="27.300" rx="2.300" ry="1.400" fill="#EE6A62" opacity=".28"/><ellipse cx="31.700" cy="27.300" rx="2.300" ry="1.400" fill="#EE6A62" opacity=".28"/><ellipse cx="19" cy="23.600" rx="1.600" ry="2.100" fill="{INK}"/><ellipse cx="29" cy="23.600" rx="1.600" ry="2.100" fill="{INK}"/><circle cx="19.600" cy="22.800" r=".6" fill="#fff"/><circle cx="29.600" cy="22.800" r=".6" fill="#fff"/><path d="M21.800 28q2.200 1.900 4.400 0" fill="none" stroke="{INK}" stroke-width="1.100" stroke-linecap="round"/>{}{}"##,
                skin.base,
                front_hair(look.hair, hair),
                if look.glasses { GLASSES } else { "" },
            )
        }
        Facing::Left | Facing::Right => format!(
            r##"<rect x="11.500" y="9.500" width="24.500" height="24" rx="11.500" fill="{}"/><circle cx="21" cy="24" r="2.800" fill="{}"/><ellipse cx="30.500" cy="27.300" rx="2" ry="1.300" fill="#EE6A62" opacity=".28"/><ellipse cx="31.200" cy="23.600" rx="1.500" ry="2.100" fill="{INK}"/><path d="M30.500 28.300q1.600.9 2.900-.3" fill="none" stroke="{INK}" stroke-width="1.100" stroke-linecap="round"/>{}{}"##,
            skin.base,
            skin.dark,
            side_hair(look.hair, hair),
            if look.glasses { SIDE_GLASSES } else { "" },
        ),
    }
}

const GLASSES: &str = r##"<g fill="#fff" fill-opacity=".25" stroke="#3B3644" stroke-width="1.100"><rect x="14.800" y="20.200" width="7.900" height="6.600" rx="3"/><rect x="25.300" y="20.200" width="7.900" height="6.600" rx="3"/><path d="M22.700 23h2.600" fill="none"/></g>"##;
const SIDE_GLASSES: &str = r##"<g fill="#fff" fill-opacity=".25" stroke="#3B3644" stroke-width="1.100"><rect x="27.800" y="20.200" width="6.800" height="6.600" rx="3"/><path d="M27.800 23h-6" fill="none"/></g>"##;

fn front_hair(style: Hair, hair: &Shade) -> String {
    let (base, dark) = (hair.base, hair.dark);
    match style {
        Hair::Short => format!(
            r#"<path d="M10.800 21q-1-14.500 13.200-14.500t13.200 14.500q-1.400-1-1.800-4.500-11 1.500-22.800 0-.4 3.500-1.800 4.500z" fill="{base}"/><path d="M15 11q4-3 10-2.600" stroke="{dark}" stroke-opacity=".5" stroke-width="1.300" fill="none" stroke-linecap="round"/>"#
        ),
        Hair::Swept => format!(
            r#"<path d="M10.600 22q-1.600-16 13-16 15.400 0 13.800 16-1.600-1.200-2.200-5.600-5.600.6-11.200-3-3.600 4.600-11.200 4.600-.8 3-2.200 4z" fill="{base}"/><path d="M24 13.200q-3 3.600-8 4.400" stroke="{dark}" stroke-opacity=".6" stroke-width="1.300" fill="none" stroke-linecap="round"/>"#
        ),
        Hair::Curly => format!(
            r#"<g fill="{dark}"><circle cx="13" cy="15" r="4.800"/><circle cx="35" cy="15" r="4.800"/><circle cx="24" cy="8.500" r="5.600"/></g><g fill="{base}"><circle cx="12.200" cy="18" r="3.600"/><circle cx="35.800" cy="18" r="3.600"/><circle cx="16.500" cy="11" r="5"/><circle cx="31.500" cy="11" r="5"/><circle cx="24" cy="9.500" r="5.400"/><circle cx="20" cy="14" r="3.600"/><circle cx="28" cy="14" r="3.600"/></g>"#
        ),
        Hair::Bob | Hair::Long => format!(
            r#"<path d="M9.500 27q-1.500-20.500 14.500-20.500t14.500 20.500q-2.500-.5-3.500-3-.6-3.600-1.600-7.200-9 1-14.400-2.600-2.600 3.800-5.400 5.400-.4 2.400-.8 4.400-.9 2.500-3.300 3z" fill="{base}"/><path d="M19 9.800q5-1.800 10 .4" stroke="{dark}" stroke-opacity=".5" stroke-width="1.300" fill="none" stroke-linecap="round"/>"#
        ),
        Hair::Bun => format!(
            r#"<path d="M10.800 21.500q-1.300-14.500 13.200-14.500t13.200 14.500q-1.500-.8-2-4.500-7-1-11.200-5-4.200 4-11.200 5-.5 3.700-2 4.500z" fill="{base}"/>"#
        ),
        Hair::Headscarf => format!(
            r#"<path fill-rule="evenodd" d="M9.500 22q0-15.500 14.500-15.500t14.500 15.500v5q0 10-14.500 11.500-14.500-1.500-14.500-11.500zM24 11.600q-10 0-10 11t10 10 10-10-10-11z" fill="{base}"/><path d="M13 33q9 6 22-1.500" stroke="{dark}" stroke-opacity=".7" stroke-width="1.300" fill="none" stroke-linecap="round"/>"#
        ),
    }
}

fn side_hair(style: Hair, hair: &Shade) -> String {
    let (base, dark) = (hair.base, hair.dark);
    match style {
        Hair::Short | Hair::Swept | Hair::Bun => format!(
            r#"<path d="M36 17.500q-1-11.500-13-11.500-13 0-12.500 15 .4 6 4 8 2.500-2 3-7.500 1.500-1.500 4-1.500.5-2.500 2-4 6 2.500 12.500 1.500z" fill="{base}"/><path d="M15 12q3-3.200 8-3.200" stroke="{dark}" stroke-opacity=".5" stroke-width="1.300" fill="none" stroke-linecap="round"/>"#
        ),
        Hair::Curly => format!(
            r#"<g fill="{dark}"><circle cx="13" cy="20" r="4.600"/><circle cx="19" cy="9" r="5"/></g><g fill="{base}"><circle cx="13.500" cy="15" r="5"/><circle cx="14" cy="24" r="3.800"/><circle cx="22" cy="10" r="5.400"/><circle cx="30" cy="11" r="5"/><circle cx="18" cy="16" r="4.400"/><circle cx="33.500" cy="14" r="3"/></g>"#
        ),
        Hair::Bob | Hair::Long => format!(
            r#"<path d="M36.500 18q-1-12-13.500-12-14 0-14 16v7q0 3.500 5 3.500h6q3 0 3.500-4l.8-9q1-2 2-3.500 4.500 2.500 10.200 2z" fill="{base}"/>"#
        ),
        Hair::Headscarf => format!(
            r#"<path d="M35.500 16q-2-10-12.500-10-13.500 0-13.500 16v7q0 9 13 9.500 6 0 7-5-7-2-7-10.500 0-7 5.500-9z" fill="{base}"/><path d="M14 34q7 4 14 1.500" stroke="{dark}" stroke-opacity=".7" stroke-width="1.300" fill="none" stroke-linecap="round"/>"#
        ),
    }
}

fn back_of_head(look: Look, skin: &Shade, hair: &Shade) -> String {
    let (base, dark) = (hair.base, hair.dark);
    let ears = format!(
        r#"<circle cx="11.600" cy="23.500" r="2.800" fill="{0}"/><circle cx="36.400" cy="23.500" r="2.800" fill="{0}"/><rect x="20.500" y="29" width="7" height="6" fill="{0}"/>"#,
        skin.dark
    );
    match look.hair {
        Hair::Long => format!(
            r#"<path d="M9.500 21q0-15 14.500-15t14.500 15v17q0 3-4 3h-21q-4 0-4-3z" fill="{base}"/><path d="M19 22v16M29 22v16" stroke="{dark}" stroke-opacity=".5" stroke-width="1.300" stroke-linecap="round"/>"#
        ),
        Hair::Bob => format!(
            r#"<path d="M9 21q0-15 15-15t15 15v8q0 4-4.500 4h-21q-4.500 0-4.500-4z" fill="{base}"/><path d="M14 30q10 3 20 0" stroke="{dark}" stroke-opacity=".6" stroke-width="1.300" fill="none" stroke-linecap="round"/>"#
        ),
        Hair::Headscarf => format!(
            r#"<path d="M9.500 21q0-15 14.500-15t14.500 15v9q2 8-3 9.500h-23q-5-1.500-3-9.500z" fill="{base}"/><path d="M14 31q10 5 20 0" stroke="{dark}" stroke-opacity=".7" stroke-width="1.300" fill="none" stroke-linecap="round"/>"#
        ),
        Hair::Curly => format!(
            r#"{ears}<g fill="{dark}"><circle cx="13" cy="15" r="4.800"/><circle cx="35" cy="15" r="4.800"/><circle cx="24" cy="8.500" r="5.600"/></g><rect x="11" y="9" width="26" height="22" rx="10" fill="{base}"/><g fill="{base}"><circle cx="16.500" cy="11" r="5"/><circle cx="31.500" cy="11" r="5"/><circle cx="14" cy="26" r="4"/><circle cx="34" cy="26" r="4"/><circle cx="24" cy="29" r="4.500"/></g>"#
        ),
        Hair::Short | Hair::Swept | Hair::Bun => {
            let bun = if look.hair == Hair::Bun {
                format!(
                    r#"<circle cx="24" cy="9" r="5.600" fill="{dark}"/><circle cx="24" cy="8.200" r="4.600" fill="{base}"/>"#
                )
            } else {
                String::new()
            };
            format!(
                r#"{ears}<path d="M10.800 22q-1-15.500 13.200-15.500t13.200 15.500q-.6 6-3.600 8.500-9.600 3-19.200 0-3-2.500-3.600-8.500z" fill="{base}"/><path d="M16 28q8 2.500 16 0" stroke="{dark}" stroke-opacity=".6" stroke-width="1.300" fill="none" stroke-linecap="round"/>{bun}"#
            )
        }
    }
}
