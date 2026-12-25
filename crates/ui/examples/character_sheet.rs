//! Prints every character as one SVG, to check the drawings by eye:
//! `cargo run -p inupm-ui --example character_sheet > sheet.svg`

use inupm_domain::mock;
use inupm_ui::{Facing, Step, figure_svg, portrait_svg};

fn main() {
    println!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="1280" viewBox="0 0 500 640"><rect width="500" height="640" fill="#E9E4DB"/>"##
    );
    for (ix, member) in (0_u16..).zip(mock::workspace().members()) {
        let (x, y) = (ix % 2 * 250, ix / 2 * 78);
        let drawings = [
            portrait_svg(member.look),
            figure_svg(member.look, Facing::Front, Step::Standing),
            figure_svg(member.look, Facing::Front, Step::LeftFoot),
            figure_svg(member.look, Facing::Right, Step::LeftFoot),
            figure_svg(member.look, Facing::Back, Step::Standing),
        ];
        for (column, drawing) in (0_u16..).zip(drawings) {
            println!(
                r#"<g transform="translate({} {y})">{drawing}</g>"#,
                x + column * 48
            );
        }
    }
    println!("</svg>");
}
