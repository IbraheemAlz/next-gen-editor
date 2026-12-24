//! Issue #1089 — a picture in the markup of a copy or of an exported file,
//! beyond its `<img>`: where it stands beside the text and its border, in
//! words other programs read. What HTML has no word for (its effects, the
//! exact place) only a paste of our own gets back, from the picture's own
//! markup ([`crate::html_object`]).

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
    /* A group may hold a picture with a border: that one is not the group's. */
    let is_picture = matches!(&object.kind, InlineKind::Image { rel_id, .. } if !rel_id.is_empty());
    let source = object.source_xml.as_deref().filter(|_| is_picture);
    let source = source.and_then(|xml| std::str::from_utf8(xml).ok());
    if let Some(line) = source.and_then(border_of) {
        css.push(format!("border:{}", border_css(&line, false)));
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

/// The border a picture's own markup gives it: the `<a:ln>` of its
/// `<pic:spPr>`. A colour of the theme is written as black.
fn border_of(xml: &str) -> Option<BorderStroke> {
    let look = between(xml, "<pic:spPr", "</pic:spPr>")?;
    let line = between(look, "<a:ln", "</a:ln>")?;
    let (tag, inside) = line.split_once('>')?;
    let paints = ["<a:solidFill", "<a:gradFill", "<a:pattFill"];
    let first = inside.trim_start();
    if !paints.iter().any(|paint| first.starts_with(paint)) {
        return None;
    }
    let value = |xml: &str, name: &str| {
        let (_, rest) = xml.split_once(&format!("{name}=\""))?;
        rest.split_once('"').map(|(value, _)| value.to_owned())
    };
    /* What DrawingML draws where no width is said: 0.75 pt. */
    let emu = value(tag, " w").and_then(|w| w.parse::<u32>().ok());
    let eighths = f64::from(emu.unwrap_or(9_525)) / EMU_PER_PT * 8.0;
    let color = inside
        .split_once("<a:srgbClr")
        .and_then(|(_, rest)| value(rest, "val"))
        .and_then(|hex| u32::from_str_radix(hex.get(..6)?, 16).ok())
        .map_or([0, 0, 0, 255], |rgb| {
            let [_, r, g, b] = rgb.to_be_bytes();
            [r, g, b, 255]
        });
    let dash = inside.split_once("<a:prstDash");
    let dash = dash.and_then(|(_, rest)| value(rest, "val"));
    let style = match dash.as_deref() {
        _ if value(tag, "cmpd").is_some_and(|kind| kind != "sng") => BorderStyle::Double,
        None | Some("solid") => BorderStyle::Single,
        Some("dot" | "sysDot") => BorderStyle::Dotted,
        Some(_) => BorderStyle::Dashed,
    };
    Some(BorderStroke {
        style,
        size_eighth_pt: eighths.round().clamp(1.0, 255.0) as _,
        color: Some(color),
        ..BorderStroke::default()
    })
}

/// What is between the first `from` of `xml`, a start tag without its end,
/// and the `to` behind it.
fn between<'x>(xml: &'x str, from: &str, to: &str) -> Option<&'x str> {
    let mut rest = xml;
    loop {
        let (_, behind) = rest.split_once(from)?;
        /* `<a:ln` is not `<a:lnRef`. */
        if behind.starts_with([' ', '>', '/', '\n', '\t', '\r']) {
            return behind.split_once(to).map(|(inside, _)| inside);
        }
        rest = behind;
    }
}

#[cfg(test)]
#[path = "html_picture_tests.rs"]
mod tests;
