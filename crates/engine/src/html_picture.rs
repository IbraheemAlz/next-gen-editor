//! Issue #1089 — a picture in the markup of a copy or of an exported file,
//! beyond its `<img>`: where it stands beside the text and its border, in
//! words other programs read. What HTML has no word for (its effects, the
//! exact place) only a paste of our own gets back, from the picture's own
//! markup ([`crate::html_object`]).

use crate::drawing::{Shape, ShapeFill, ShapeGeometry};
use crate::html::push_attr;
use crate::html_table::border_css;
use crate::{
    BorderStroke, BorderStyle, DocumentTree, FloatAlign, FloatAnchor, FloatOffset, HRelativeFrom,
    InlineKind, InlineObject, WrapKind, WrapText,
};

const EMU_PER_PT: f64 = 12_700.0;

/// How a picture is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PicturePlace {
    /// `left` or `right`, where text runs beside it. Word and mail programs
    /// read the attribute (`align`) and not the CSS for it.
    pub align: Option<&'static str>,
    /// The CSS of its place and its border.
    pub css: String,
}

impl PicturePlace {
    /// The start of an element around a picture that has a frame of its own;
    /// nothing where there is nothing to say.
    pub fn open_around(&self) -> String {
        let mut out = String::new();
        if !self.css.is_empty() {
            out.push_str("<span");
            push_attr(
                &mut out,
                "style",
                &format!("display:inline-block;{}", self.css),
            );
            out.push('>');
        }
        out
    }

    /// The end of it.
    pub fn close_around(&self) -> &'static str {
        if self.css.is_empty() { "" } else { "</span>" }
    }
}

/// The place and the border of `object`, a picture of `doc`; the place alone
/// of a text box or a shape.
pub fn picture_place(object: &InlineObject, doc: Option<&DocumentTree>) -> PicturePlace {
    let mut out = PicturePlace::default();
    let (InlineKind::Image { width_emu, .. } | InlineKind::TextBox { width_emu, .. }) = object.kind
    else {
        return out;
    };
    let mut css: Vec<String> = Vec::new();
    if let Some(anchor) = object.anchor.as_deref().filter(|a| !a.hidden) {
        let away = |emu: i64| match emu {
            1.. => format!("{}pt", (emu as f64 / EMU_PER_PT * 100.0).round() / 100.0),
            _ => "0".to_owned(),
        };
        let above = away(anchor.dist_top_emu);
        let below = away(anchor.dist_bottom_emu);
        match anchor.wrap {
            /* Over or under the text: a line of text is all HTML has. */
            WrapKind::None => {}
            WrapKind::TopAndBottom => {
                let [left, right] = match side_of(anchor, width_emu, doc) {
                    Some(Side::Left) => ["0", "auto"],
                    Some(Side::Right) => ["auto", "0"],
                    None => ["auto", "auto"],
                };
                css.push("display:block".into());
                css.push(format!("margin:{above} {right} {below} {left}"));
            }
            WrapKind::Square | WrapKind::Tight | WrapKind::Through => {
                /* None between it and the edge it stands at. */
                let right_side = side_of(anchor, width_emu, doc) == Some(Side::Right);
                let (align, margin) = if right_side {
                    let left = away(anchor.dist_left_emu);
                    ("right", format!("margin:{above} 0 {below} {left}"))
                } else {
                    let right = away(anchor.dist_right_emu);
                    ("left", format!("margin:{above} {right} {below} 0"))
                };
                css.push(format!("float:{align}"));
                css.push(margin);
                out.align = Some(align);
            }
        }
    }
    if let Some(look) = object.look.as_deref() {
        css.extend(border_of(look).map(|line| format!("border:{}", border_css(&line, false))));
    }
    /* The corners of what goes around it. A turned one stands in an upright
    box, which has none. */
    let upright = matches!(&object.kind, InlineKind::Image { framing, .. } if framing.is_upright());
    if upright && let Some(corners) = corners_of(object, true) {
        css.push(format!("border-radius:{corners}"));
    }
    out.css = css.join(";");
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// The side of the text a floating picture stands on; `None`: in the middle.
fn side_of(anchor: &FloatAnchor, width_emu: i64, doc: Option<&DocumentTree>) -> Option<Side> {
    if anchor.wrap != WrapKind::TopAndBottom {
        match anchor.wrap_text {
            WrapText::Left => return Some(Side::Right),
            WrapText::Right => return Some(Side::Left),
            WrapText::BothSides | WrapText::Largest => {}
        }
    }
    let offset = match anchor.position_h.offset {
        FloatOffset::Align(FloatAlign::Right | FloatAlign::Outside) => return Some(Side::Right),
        FloatOffset::Align(FloatAlign::Center) => return None,
        FloatOffset::Align(_) | FloatOffset::PercentMilli(_) => return Some(Side::Left),
        FloatOffset::Emu(emu) => emu,
    };
    let page = doc.map(|doc| doc.body_section.geometry).unwrap_or_default();
    let across = match anchor.position_h.relative_from {
        HRelativeFrom::Page | HRelativeFrom::LeftMargin | HRelativeFrom::InsideMargin => page.width,
        HRelativeFrom::RightMargin | HRelativeFrom::OutsideMargin => return Some(Side::Right),
        _ => page.content_width(),
    };
    let middle = offset.saturating_add(width_emu / 2) as f64;
    Some(if middle > f64::from(across) * EMU_PER_PT / 2.0 {
        Side::Right
    } else {
        Side::Left
    })
}

/// The border of a picture that is shown in `look` (issue #1338), as CSS
/// knows borders.
fn border_of(look: &Shape) -> Option<BorderStroke> {
    let line = look.line.as_ref()?;
    let color = match &line.paint {
        ShapeFill::None => return None,
        ShapeFill::Solid(color) => *color,
        ShapeFill::Gradient(g) => g.stops.first().map_or([0; 4], |(_, color)| *color),
        ShapeFill::Picture { .. } => [0; 4],
    };
    let [r, g, b, _] = color;
    let eighths = line.width_emu as f64 / EMU_PER_PT * 8.0;
    let style = match line.dash[..] {
        _ if !line.stripes.is_one() => BorderStyle::Double,
        [] => BorderStyle::Single,
        /* As long as the line is wide. */
        [dash, _] if dash <= 1_000 => BorderStyle::Dotted,
        _ => BorderStyle::Dashed,
    };
    Some(BorderStroke {
        style,
        size_eighth_pt: eighths.round().clamp(1.0, 255.0) as _,
        color: Some([r, g, b, 255]),
        ..BorderStroke::default()
    })
}

/// Issue #869 — the corners of a picture cut to a shape CSS can round, an
/// ellipse or a rectangle with round corners: its own, or those of the border
/// `around` it. Any other shape shows the whole rectangle.
pub fn corners_of(object: &InlineObject, around: bool) -> Option<String> {
    let look = object.look.as_deref()?;
    let ShapeGeometry::Preset { name, adjust } = &look.geometry else {
        return None;
    };
    let InlineKind::Image {
        width_emu,
        height_emu,
        ..
    } = object.kind
    else {
        return None;
    };
    match name.as_str() {
        "ellipse" => Some("50%".to_owned()),
        "roundRect" => {
            /* The share of the shorter side, as the standard has it. */
            let own = adjust.iter().find(|(name, _)| name == "adj");
            let share = own.map_or(16_667, |(_, v)| *v).clamp(0, 50_000) as f64;
            let line = look.line.as_ref().filter(|_| around);
            let line = line.map_or(0, |line| line.width_emu.max(0)) as f64;
            let radius = width_emu.min(height_emu).max(0) as f64 * share / 100_000.0 + line;
            Some(format!(
                "{}pt",
                (radius / EMU_PER_PT * 100.0).round() / 100.0
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "html_picture_tests.rs"]
mod tests;
