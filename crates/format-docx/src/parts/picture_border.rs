//! Issue #1376 — the border of a picture that says it as the borders of its
//! four sides, as a paragraph does: `<w10:bordertop>` … (ECMA-376 part 4,
//! 14.3.2) of a picture in VML, `brcTop80` … ([MS-DOC] 2.9.193) of one in a
//! `.doc`. That is how Word 97 to 2003 put a border around a picture that
//! stands in the line of the text.

use super::shape_color::preset_dash;
use super::shape_tree::Node;
use super::shape_vml::color;
use engine::drawing::{LineStripes, ShapeFill, ShapeLine};
use engine::{BorderStroke, BorderStyle, clamp_border_eighth_pt};

/// The line around a picture with the borders `sides`, the top one first. The
/// model has one line for all four, so it is as the top one says; `None` for a
/// picture that has not all of them.
pub fn line_of_sides(sides: &[Option<BorderStroke>; 4]) -> Option<ShapeLine> {
    let drawn = |s: &Option<BorderStroke>| s.as_ref().is_some_and(|s| s.style != BorderStyle::None);
    let top = sides[0].as_ref().filter(|_| sides.iter().all(drawn))?;
    /* The width of a border is that of each of its lines, the width of a line
    with stripes that of all of them with what is between. */
    let (stripes, widths) = match &top.style {
        BorderStyle::Double => (LineStripes::Double, 3),
        BorderStyle::Other(name) if name == "triple" => (LineStripes::Triple, 5),
        _ => (LineStripes::One, 1),
    };
    let dash = match &top.style {
        BorderStyle::Dotted => "sysDot",
        BorderStyle::Dashed => "dash",
        BorderStyle::Other(name) if name == "dashSmallGap" => "sysDash",
        BorderStyle::Other(name) if name == "dotDash" => "dashDot",
        BorderStyle::Other(name) if name == "dotDotDash" => "lgDashDotDot",
        _ => "solid",
    };
    Some(ShapeLine {
        width_emu: i64::from(top.size_eighth_pt) * 12_700 / 8 * widths,
        paint: ShapeFill::Solid(top.color.unwrap_or([0, 0, 0, 255])),
        dash: preset_dash(dash).unwrap_or_default(),
        stripes,
        ..ShapeLine::default()
    })
}

/// The borders of the four sides of the VML `shape`.
pub(crate) fn sides_of(shape: &Node) -> [Option<BorderStroke>; 4] {
    ["top", "left", "bottom", "right"].map(|side| {
        let border = shape.child(&format!("border{side}"))?;
        let style = match border.attr("type").as_deref().unwrap_or("single") {
            "none" => return None,
            "double" => BorderStyle::Double,
            "dot" => BorderStyle::Dotted,
            "dash" => BorderStyle::Dashed,
            "dashedSmall" => BorderStyle::Other("dashSmallGap".into()),
            "dotDash" => BorderStyle::Other("dotDash".into()),
            "dashDotDot" => BorderStyle::Other("dotDotDash".into()),
            "triple" => BorderStyle::Other("triple".into()),
            _ => BorderStyle::Single,
        };
        /* Eighths of a point. */
        let width = border.attr("width").and_then(|w| w.trim().parse().ok());
        Some(BorderStroke {
            size_eighth_pt: clamp_border_eighth_pt(&style, width.unwrap_or(4)),
            style,
            color: shape
                .attr(&format!("o:border{side}color"))
                .and_then(|c| color(&c)),
            ..BorderStroke::default()
        })
    })
}
