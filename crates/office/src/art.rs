//! Original vector drawings of the floor and furniture, seen from the front
//! and slightly above. All sizes are office units.

use inupm_domain::{DecorKind, Look};
use inupm_ui::{FIGURE_HEIGHT, FIGURE_WIDTH, Facing, Step, figure_svg};

pub const TILE: f32 = 96.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flooring {
    Wood,
    BlueCarpet,
    GreenCarpet,
    Tiles,
}

/// One drawing. Equal values share one raster.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sprite {
    Figure(Look, Facing, Step),
    Floor {
        flooring: Flooring,
        is_night: bool,
    },
    /// The number picks what lies on the desk.
    Desk(u8),
    ChairFront,
    ChairBack,
    Table {
        w: u16,
        h: u16,
    },
    NightWindow {
        w: u16,
    },
    /// A raised hand, tilted by this many degrees.
    Hand(i8),
    Decor {
        kind: DecorKind,
        w: u16,
        h: u16,
    },
}

impl Sprite {
    /// The same object after dark.
    pub fn at_night(self) -> Self {
        match self {
            Self::Decor {
                kind: DecorKind::Window,
                w,
                ..
            } => Self::NightWindow { w },
            _ => self,
        }
    }

    pub fn size(self) -> (f32, f32) {
        match self {
            Self::Figure(..) => (FIGURE_WIDTH, FIGURE_HEIGHT),
            Self::Floor { .. } => (TILE, TILE),
            Self::Desk(_) => (128., 92.),
            Self::ChairFront | Self::ChairBack => (40., 54.),
            Self::Table { w, h } => (f32::from(w) + 12., f32::from(h) + 28.),
            Self::NightWindow { w } => (f32::from(w), 36.),
            Self::Hand(_) => (48., 48.),
            Self::Decor { kind, w, h } => {
                let (w, h) = (f32::from(w), f32::from(h));
                match kind {
                    DecorKind::Plant => (46., 58.),
                    DecorKind::TallPlant => (60., 92.),
                    DecorKind::Sofa => (w + 10., h + 38.),
                    DecorKind::CoffeeTable => (w + 8., h + 18.),
                    DecorKind::Bookshelf => (w + 4., h + 74.),
                    DecorKind::Whiteboard | DecorKind::Window => (w, 36.),
                    DecorKind::Counter => (w + 4., h + 44.),
                    DecorKind::Fridge => (w + 4., h + 72.),
                    DecorKind::Beanbag => (w + 8., h + 20.),
                    DecorKind::Lamp => (44., 96.),
                    DecorKind::Rug => (w, h),
                }
            }
        }
    }

    pub fn svg(self) -> String {
        let (w, h) = self.size();
        let body = match self {
            Self::Figure(look, facing, step) => return figure_svg(look, facing, step),
            Self::Floor { flooring, is_night } => floor(flooring, is_night),
            Self::Desk(variant) => desk(variant),
            Self::ChairFront => CHAIR_FRONT.to_owned(),
            Self::ChairBack => CHAIR_BACK.to_owned(),
            Self::Table { .. } => table(w, h),
            Self::NightWindow { .. } => window(w, true),
            Self::Hand(tilt) => hand(tilt),
            Self::Decor { kind, .. } => decor(kind, w, h),
        };
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#
        )
    }
}

/// Four fingers, a thumb, and a cuff, turning around the wrist.
fn hand(tilt: i8) -> String {
    let fingers = [(13.5, 12.), (19.5, 7.), (25.5, 7.5), (31.5, 12.5)]
        .map(|(x, y)| {
            format!(r##"<rect x="{x}" y="{y}" width="5" height="22" rx="2.500" fill="#F2B98C"/>"##)
        })
        .concat();
    format!(
        r##"<g transform="rotate({tilt} 24 42)"><path d="M14.500 30 8.500 23.500" stroke="#F2B98C" stroke-width="5.500" stroke-linecap="round"/>{fingers}<path d="M13.500 23h23v7a9 9 0 0 1-9 9h-5a9 9 0 0 1-9-9z" fill="#F2B98C"/><path d="M19 31q6 3.500 12 0" stroke="#D79868" stroke-width="1.500" stroke-linecap="round" fill="none"/><rect x="16" y="37" width="18" height="8" rx="3" fill="#3F63D8"/></g>"##
    )
}

fn window(w: f32, is_night: bool) -> String {
    let (frame, sky, hill, light) = if is_night {
        ("#8A8FA8", "#1C2446", "#141B34", "#F3E7BE")
    } else {
        ("#fff", "#BFE0F7", "#A9D8B4", "#FFE7A6")
    };
    format!(
        r#"<rect width="{w}" height="36" rx="4" fill="{frame}"/><rect x="3" y="3" width="{iw}" height="30" rx="2" fill="{sky}"/><path d="M3 24q12-9 24-3t{slope} 0v12H3z" fill="{hill}"/><circle cx="{moon}" cy="11" r="4" fill="{light}"/><path d="M{m} 3v30M3 17h{iw}" stroke="{frame}" stroke-width="2.500"/>"#,
        iw = w - 6.,
        slope = w - 30.,
        moon = w - 16.,
        m = w / 2.,
    )
}

fn floor(flooring: Flooring, is_night: bool) -> String {
    match (flooring, is_night) {
        (Flooring::Wood, false) => wood(["#EBD6B9", "#E6CEAD", "#EDDAC0", "#E8D2B3"], "#D3B88F"),
        (Flooring::Wood, true) => wood(["#4B3D3A", "#463836", "#4F413D", "#483A38"], "#352A2A"),
        (Flooring::BlueCarpet, false) => carpet("#C9D5EA", "#BDCBE4"),
        (Flooring::BlueCarpet, true) => carpet("#2F3A5C", "#374469"),
        (Flooring::GreenCarpet, false) => carpet("#CADFCF", "#BDD5C3"),
        (Flooring::GreenCarpet, true) => carpet("#2B4640", "#33524A"),
        (Flooring::Tiles, false) => checks("#F6F1E8", "#E9E4DA", "#D9D2C5"),
        (Flooring::Tiles, true) => checks("#464756", "#3E3F4D", "#33343F"),
    }
}

fn wood(planks: [&str; 4], line: &str) -> String {
    (0_u8..)
        .zip(planks.into_iter().zip([30., 72., 12., 54.]))
        .map(|(row, (color, joint)): (u8, (&str, f32))| {
            let y = f32::from(row) * 24.;
            format!(
                r#"<rect y="{y}" width="96" height="24" fill="{color}"/><path d="M0 {edge}h96M{joint} {y}v24" stroke="{line}" stroke-opacity=".55" stroke-width="1"/><path d="M{grain} {middle}h22" stroke="{line}" stroke-opacity=".35" stroke-width="1" stroke-linecap="round"/>"#,
                edge = y + 23.5,
                grain = (joint + 26.) % 70.,
                middle = y + 11.,
            )
        })
        .collect::<Vec<_>>()
        .concat()
}

fn checks(base: &str, check: &str, line: &str) -> String {
    format!(
        r#"<rect width="96" height="96" fill="{base}"/><path d="M0 0h48v48H0zM48 48h48v48H48z" fill="{check}"/><path d="M0 .5h96M0 48.500h96M.5 0v96M48.500 0v96" stroke="{line}" stroke-width="1"/>"#
    )
}

fn carpet(base: &str, thread: &str) -> String {
    let mut drawing = vec![format!(r#"<rect width="96" height="96" fill="{base}"/>"#)];
    for row in 0_u8..8 {
        for column in 0_u8..4 {
            let x = f32::from(column) * 24. + f32::from(row % 2) * 12. + 4.;
            let y = f32::from(row) * 12. + 6.;
            drawing.push(format!(
                r#"<path d="M{x} {y}h6" stroke="{thread}" stroke-width="2" stroke-linecap="round"/>"#
            ));
        }
    }
    drawing.concat()
}

fn desk(variant: u8) -> String {
    const MONITOR: &str = r##"<rect x="58" y="34" width="12" height="7" fill="#7C8499"/><ellipse cx="64" cy="42" rx="13" ry="3" fill="#5C647A"/><rect x="41" y="9" width="46" height="28" rx="4" fill="#343A4E"/><rect x="43" y="11" width="42" height="21" rx="2.500" fill="#454D66"/><circle cx="64" cy="21.500" r="2.600" fill="#6B7491"/>"##;
    const LAPTOP: &str = r##"<path d="M47 41h34l3 4H44z" fill="#AEB5C6"/><rect x="47" y="21" width="34" height="21" rx="3" fill="#D5DAE5"/><circle cx="64" cy="31.500" r="2.600" fill="#A7AFC2"/>"##;
    const MUG: &str = r##"<ellipse cx="103" cy="46" rx="6" ry="2" fill="#A9743F" opacity=".5"/><rect x="98" y="35" width="10" height="11" rx="2.500" fill="#E5684F"/><path d="M108 38q4 0 4 3.200t-4 2.800" fill="none" stroke="#E5684F" stroke-width="2"/><ellipse cx="103" cy="35.500" rx="5" ry="1.700" fill="#7A3527"/>"##;
    const POT: &str = r##"<path d="M22 26q-9-3-8-11 8 1 9 9 0-11 8-14 4 9-5 15 7-6 12-2-3 7-13 6z" fill="#3E9A6B"/><path d="M18 31h14l-2 12H20z" fill="#F7F3EC"/><path d="M18 31h14v3H18.500z" fill="#DDD5C8"/>"##;
    const BOOKS: &str = r##"<rect x="13" y="39" width="26" height="6" rx="1.500" fill="#3E63DD"/><rect x="15" y="33" width="23" height="6" rx="1.500" fill="#F2B33D"/><rect x="13" y="27" width="22" height="6" rx="1.500" fill="#E98BAE"/>"##;
    const PAPER: &str = r##"<path d="M94 38l18-2 2 14-18 2z" fill="#fff"/><path d="M97 41.500l12-1.300M97.500 45l12-1.300M98 48.500l8-.9" stroke="#B9BFCE" stroke-width="1.200"/>"##;
    let (screen, left, right) = match variant % 4 {
        0 => (MONITOR, POT, MUG),
        1 => (LAPTOP, BOOKS, PAPER),
        2 => (MONITOR, BOOKS, MUG),
        _ => (LAPTOP, POT, PAPER),
    };
    format!(
        r##"<rect x="5" y="74" width="118" height="16" rx="8" fill="#3B2A1A" opacity=".16"/><rect x="9" y="52" width="110" height="33" rx="4" fill="#B98350"/><rect x="9" y="52" width="110" height="9" fill="#8F6036" opacity=".45"/><rect x="82" y="63" width="31" height="16" rx="3" fill="#CB9763"/><path d="M93 71h9" stroke="#8F6036" stroke-width="2" stroke-linecap="round"/><rect x="4" y="30" width="120" height="28" rx="6" fill="#D29F6B"/><rect x="4" y="27" width="120" height="27" rx="6" fill="#EDC596"/><path d="M12 30h104" stroke="#fff" stroke-opacity=".45" stroke-width="2" stroke-linecap="round"/>{left}{screen}{right}"##
    )
}

const CHAIR_FRONT: &str = r##"<ellipse cx="20" cy="49" rx="15" ry="4" fill="#1B1824" opacity=".16"/><rect x="18" y="36" width="4" height="10" fill="#4A5166"/><path d="M8 48q12-6 24 0" fill="none" stroke="#4A5166" stroke-width="3" stroke-linecap="round"/><rect x="6" y="4" width="28" height="28" rx="9" fill="#5F6B8A"/><rect x="9" y="7" width="22" height="20" rx="7" fill="#7280A3"/><rect x="5" y="28" width="30" height="11" rx="5.500" fill="#7B89AD"/><rect x="5" y="33" width="30" height="6" rx="3" fill="#515C79"/>"##;

const CHAIR_BACK: &str = r##"<ellipse cx="20" cy="49" rx="15" ry="4" fill="#1B1824" opacity=".16"/><rect x="18" y="36" width="4" height="10" fill="#4A5166"/><path d="M8 48q12-6 24 0" fill="none" stroke="#4A5166" stroke-width="3" stroke-linecap="round"/><rect x="5" y="26" width="30" height="10" rx="5" fill="#7B89AD"/><rect x="6" y="9" width="28" height="30" rx="9" fill="#5F6B8A"/><path d="M12 13q8-3 16 0" fill="none" stroke="#8492B6" stroke-width="2.500" stroke-linecap="round"/>"##;

fn table(w: f32, h: f32) -> String {
    let (right, middle) = (w - 6., w / 2.);
    let surface = h - 26.;
    format!(
        r##"<rect x="10" y="{sy}" width="{sw}" height="16" rx="8" fill="#3B2A1A" opacity=".16"/><rect x="26" y="{ly}" width="10" height="18" rx="3" fill="#8F6036"/><rect x="{lx}" y="{ly}" width="10" height="18" rx="3" fill="#8F6036"/><rect x="6" y="14" width="{tw}" height="{surface}" rx="18" fill="#C48F5C"/><rect x="6" y="6" width="{tw}" height="{surface}" rx="18" fill="#EDC596"/><path d="M24 10h{shine}" stroke="#fff" stroke-opacity=".45" stroke-width="2" stroke-linecap="round"/><rect x="{a}" y="14" width="26" height="17" rx="2.500" fill="#D5DAE5"/><path d="M{a} 31h26l3 4H{a3}z" fill="#AEB5C6"/><path d="M{b} 24l17-2 2 15-17 2z" fill="#fff"/><path d="M{b2} 28l11-1.300M{b2} 32l11-1.300" stroke="#B9BFCE" stroke-width="1.200"/><circle cx="{c}" cy="{cy}" r="5" fill="#2F9DB5"/><circle cx="{c}" cy="{cy}" r="3.200" fill="#5A3A2C"/>"##,
        sy = h - 18.,
        sw = w - 20.,
        ly = h - 24.,
        lx = right - 30.,
        tw = w - 12.,
        shine = w - 48.,
        a = middle - 52.,
        a3 = middle - 55.,
        b = middle + 24.,
        b2 = middle + 28.,
        c = middle + 4.,
        cy = surface - 8.,
    )
}

fn decor(kind: DecorKind, w: f32, h: f32) -> String {
    match kind {
        DecorKind::Plant => PLANT.to_owned(),
        DecorKind::TallPlant => TALL_PLANT.to_owned(),
        DecorKind::Lamp => LAMP.to_owned(),
        DecorKind::Sofa => sofa(w, h),
        DecorKind::CoffeeTable => coffee_table(w, h),
        DecorKind::Bookshelf => bookshelf(w, h),
        DecorKind::Whiteboard => format!(
            r##"<rect width="{w}" height="36" rx="4" fill="#AEB5C6"/><rect x="2.500" y="2.500" width="{iw}" height="30" rx="2.500" fill="#fff"/><path d="M12 12h26M12 18h18" stroke="#3E63DD" stroke-width="2" stroke-linecap="round"/><rect x="{bx}" y="9" width="18" height="14" rx="2" fill="none" stroke="#E5684F" stroke-width="2"/><path d="M{ax} 16h12" stroke="#2E9E76" stroke-width="2" stroke-linecap="round"/><path d="M12 25h40" stroke="#C9CEDA" stroke-width="2" stroke-linecap="round"/>"##,
            iw = w - 5.,
            bx = w - 32.,
            ax = w - 50.,
        ),
        DecorKind::Window => window(w, false),
        DecorKind::Counter => counter(w, h),
        DecorKind::Fridge => format!(
            r##"<rect x="3" y="{s}" width="{iw}" height="8" rx="4" fill="#1B1824" opacity=".16"/><rect x="2" y="2" width="{iw}" height="{ih}" rx="6" fill="#DCE3EC"/><rect x="2" y="2" width="{iw}" height="12" rx="6" fill="#F6F9FC"/><path d="M2 38h{iw}" stroke="#B4BECC" stroke-width="2"/><path d="M10 20v10M10 46v16" stroke="#8D98AA" stroke-width="3" stroke-linecap="round"/><rect x="26" y="22" width="11" height="9" rx="1.500" fill="#F2B33D"/><rect x="30" y="46" width="12" height="12" rx="1.500" fill="#fff"/><path d="M33 50h6M33 54h4" stroke="#E5684F" stroke-width="1.500"/>"##,
            s = h - 8.,
            iw = w - 4.,
            ih = h - 7.,
        ),
        DecorKind::Beanbag => format!(
            r##"<ellipse cx="{m}" cy="{s}" rx="{srx}" ry="6" fill="#1B1824" opacity=".16"/><path d="M5 {low}Q2 {mid} {l} 14Q{m} -6 {r} 14Q{e} {mid} {e2} {low}Q{m} {h} 5 {low}z" fill="#F2A65A"/><path d="M12 {low}Q{m} {bend} {e3} {low}Q{m} {h} 12 {low}z" fill="#D98A3D" opacity=".6"/><path d="M{l} 16Q{m} 26 {r} 16" fill="none" stroke="#D98A3D" stroke-width="2" stroke-linecap="round"/>"##,
            m = w / 2.,
            s = h - 6.,
            srx = w / 2. - 4.,
            low = h - 10.,
            mid = h * 0.5,
            l = w * 0.28,
            r = w * 0.72,
            e = w - 2.,
            e2 = w - 5.,
            e3 = w - 12.,
            bend = h * 0.62,
        ),
        DecorKind::Rug => format!(
            r##"<rect width="{w}" height="{h}" rx="18" fill="#E9C9BE"/><rect x="8" y="8" width="{a}" height="{b}" rx="12" fill="none" stroke="#F8EBE4" stroke-width="3"/><rect x="18" y="18" width="{c}" height="{d}" rx="8" fill="#DDB3A6" opacity=".55"/>"##,
            a = w - 16.,
            b = h - 16.,
            c = w - 36.,
            d = h - 36.,
        ),
    }
}

fn sofa(w: f32, h: f32) -> String {
    let half = (w - 34.) / 2.;
    format!(
        r##"<rect x="6" y="{s}" width="{sw}" height="10" rx="5" fill="#1B1824" opacity=".16"/><rect x="10" y="4" width="{bw}" height="42" rx="12" fill="#3F7F78"/><rect x="16" y="8" width="{half}" height="30" rx="8" fill="#549A92"/><rect x="{x2}" y="8" width="{half}" height="30" rx="8" fill="#549A92"/><rect x="14" y="36" width="{cw}" height="24" rx="7" fill="#66AFA6"/><path d="M{m} 38v18" stroke="#3F7F78" stroke-width="2"/><rect x="14" y="52" width="{cw}" height="14" rx="5" fill="#3F7F78"/><rect x="3" y="24" width="17" height="43" rx="8" fill="#4B8F87"/><rect x="{ax}" y="24" width="17" height="43" rx="8" fill="#4B8F87"/><rect x="26" y="20" width="22" height="20" rx="5" fill="#F2B33D" transform="rotate(-8 37 30)"/>"##,
        s = h - 10.,
        sw = w - 12.,
        bw = w - 20.,
        x2 = w / 2. + 1.,
        cw = w - 28.,
        m = w / 2.,
        ax = w - 20.,
    )
}

fn coffee_table(w: f32, h: f32) -> String {
    format!(
        r##"<rect x="8" y="{s}" width="{sw}" height="10" rx="5" fill="#1B1824" opacity=".16"/><rect x="16" y="{l}" width="6" height="14" rx="2" fill="#6E4C30"/><rect x="{r}" y="{l}" width="6" height="14" rx="2" fill="#6E4C30"/><rect x="4" y="9" width="{tw}" height="{t}" rx="14" fill="#8C6240"/><rect x="4" y="4" width="{tw}" height="{t}" rx="14" fill="#A97B53"/><rect x="18" y="12" width="22" height="14" rx="2" fill="#fff"/><rect x="18" y="12" width="22" height="5" rx="2" fill="#7A5BC7"/><circle cx="{c}" cy="19" r="5.500" fill="#F7F3EC"/><circle cx="{c}" cy="19" r="3.500" fill="#5A3A2C"/>"##,
        s = h - 12.,
        sw = w - 16.,
        l = h - 20.,
        r = w - 22.,
        tw = w - 8.,
        t = h - 20.,
        c = w - 26.,
    )
}

fn bookshelf(w: f32, h: f32) -> String {
    const COLORS: [&str; 7] = [
        "#E5684F", "#3E63DD", "#F2B33D", "#2E9E76", "#F7F3EC", "#7A5BC7", "#E98BAE",
    ];
    let mut drawing = vec![format!(
        r##"<rect x="2" y="{s}" width="{iw}" height="8" rx="4" fill="#1B1824" opacity=".16"/><rect x="1" y="1" width="{ow}" height="{oh}" rx="4" fill="#A8794D"/><rect x="1" y="1" width="{ow}" height="7" rx="3" fill="#D29F6B"/>"##,
        s = h - 8.,
        iw = w - 4.,
        ow = w - 2.,
        oh = h - 6.,
    )];
    for shelf in 0_u8..3 {
        let top = 11. + f32::from(shelf) * 25.;
        drawing.push(format!(
            r##"<rect x="6" y="{top}" width="{inner}" height="21" fill="#7A5433"/>"##,
            inner = w - 12.
        ));
        let mut x = 8.;
        let mut ix = usize::from(shelf) * 3;
        while x < w - 16. {
            let tall = 13. + f32::from(u8::try_from(ix * 5 % 6).unwrap_or(0));
            // A gap now and then keeps the shelf from looking printed.
            if ix % 6 != 5 {
                drawing.push(format!(
                    r#"<rect x="{x}" y="{y}" width="6" height="{tall}" rx="1" fill="{color}"/>"#,
                    y = top + 21. - tall,
                    color = COLORS[ix % COLORS.len()],
                ));
            }
            x += 7.;
            ix += 1;
        }
    }
    drawing.concat()
}

fn counter(w: f32, h: f32) -> String {
    let mut drawing = vec![format!(
        r##"<rect x="3" y="{s}" width="{iw}" height="8" rx="4" fill="#1B1824" opacity=".16"/><rect x="2" y="30" width="{iw}" height="{fh}" rx="4" fill="#F4EFE7"/><rect x="0" y="22" width="{w}" height="20" rx="5" fill="#B98350"/><rect x="0" y="20" width="{w}" height="18" rx="5" fill="#DDAE7C"/>"##,
        s = h - 8.,
        iw = w - 4.,
        fh = h - 35.,
    )];
    let mut x = 10.;
    while x + 36. < w {
        drawing.push(format!(
            r##"<rect x="{x}" y="46" width="34" height="16" rx="3" fill="#E4DCCF"/><path d="M{k} 54h10" stroke="#A69A87" stroke-width="2" stroke-linecap="round"/>"##,
            k = x + 12.
        ));
        x += 38.;
    }
    drawing.concat()
        + r##"<rect x="22" y="3" width="28" height="27" rx="4" fill="#3A4055"/><rect x="26" y="7" width="20" height="8" rx="2" fill="#5D6680"/><rect x="29" y="20" width="14" height="10" rx="1.500" fill="#22273A"/><rect x="32" y="23" width="7" height="7" rx="1.500" fill="#F7F3EC"/><circle cx="43" cy="11" r="1.600" fill="#7BE0AE"/><g fill="#fff" stroke="#D2C9BA"><rect x="66" y="21" width="9" height="9" rx="2"/><rect x="78" y="21" width="9" height="9" rx="2"/></g><ellipse cx="122" cy="29" rx="17" ry="5" fill="#2F9DB5"/><circle cx="114" cy="24" r="5" fill="#E5684F"/><circle cx="123" cy="22" r="5.500" fill="#F2B33D"/><circle cx="131" cy="25" r="4.500" fill="#7DBB5A"/>"##
}

const PLANT: &str = r##"<ellipse cx="23" cy="53" rx="13" ry="4" fill="#1B1824" opacity=".16"/><path d="M23 38Q4 36 5 19q15 1 18 15Q20 14 29 5q10 11-3 29 7-14 17-12 0 15-17 17z" fill="#3E9A6B"/><path d="M23 36Q14 30 9 23M25 34Q27 20 28 12M27 37q7-5 12-10" fill="none" stroke="#2A7850" stroke-width="1.500" stroke-linecap="round"/><path d="M12 36h22l-3 17q-8 3-16 0z" fill="#D9764F"/><path d="M11 34h24v6H11z" fill="#EB8D66"/>"##;

const TALL_PLANT: &str = r##"<ellipse cx="30" cy="86" rx="16" ry="4.500" fill="#1B1824" opacity=".16"/><path d="M30 68V34" stroke="#6B4A30" stroke-width="4" stroke-linecap="round"/><g fill="#2F8A5C"><path d="M30 46Q8 48 4 30q18-5 26 16z"/><path d="M30 46q22 2 26-16-18-5-26 16z"/><path d="M29 34Q10 28 14 9q17 4 16 25z"/><path d="M31 34q19-6 15-25-17 4-15 25z"/></g><g fill="#4BAE7B"><path d="M30 38Q20 18 30 2q10 16 0 36z"/><path d="M30 60Q14 62 10 50q14-4 20 10z"/><path d="M30 60q16 2 20-10-14-4-20 10z"/></g><path d="M30 38V8M30 46Q18 40 9 33M30 46q12-6 21-13" stroke="#2A7850" stroke-width="1.300" fill="none" stroke-linecap="round"/><path d="M17 66h26l-3 20q-10 3.500-20 0z" fill="#F7F3EC"/><path d="M16 64h28v6H16z" fill="#fff"/><path d="M36 70h6l-2.500 16.500q-3 1-6 1.300z" fill="#DCD4C7"/>"##;

const LAMP: &str = r##"<ellipse cx="22" cy="90" rx="13" ry="4" fill="#1B1824" opacity=".16"/><ellipse cx="22" cy="88" rx="10" ry="3" fill="#4A5166"/><path d="M22 88V30" stroke="#4A5166" stroke-width="3"/><path d="M11 6h22l7 26H4z" fill="#FFE2A3"/><path d="M11 6h22l1.500 5h-25z" fill="#FFF1CC"/><path d="M4.500 30h35l.5 3H4z" fill="#EBC073"/>"##;
