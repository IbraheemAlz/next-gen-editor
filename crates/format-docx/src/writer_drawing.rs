//! Issues #578 / #581 — the `<w:drawing>` of a drawing without source bytes:
//! one an importer made (`format-doc`). The inverse of the reader
//! (`parts::shape`, `parts::shape_color`): read back, it is the same
//! [`Drawing`] in the size the object has now.
//!
//! One shape that fills the drawing is a `<wps:wsp>`. Several are ONE flat
//! `<wpg:wgp>`: the model holds every shape in the drawing's own space, and a
//! group inside a group is not told apart there any more.
//!
//! The element declares the prefixes it uses, so it may stand in any part.

use super::{emit_anchor_open, emit_effect_extent, fam, push_escaped_attr};
use crate::parts::shape_color::preset_dash_name;
use crate::parts::textbox::{EmitBlocks, body_pr_xml, color_xml, story_element};
use crate::schema::drawing_patch::{source_rect, transform_attrs};
use engine::drawing::{
    ArrowHead, ArrowKind, ArrowSize, Drawing, FULL_SCALE, GradientRun, Shape, ShapeFill,
    ShapeFrame, ShapeGeometry, ShapeGradient, ShapeLine, ShapeLineCap, ShapeLineJoin, ShapeShadow,
};
use engine::{FloatAnchor, TextBoxStory};

pub(crate) const NAMESPACES: &str = " xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"\
     \u{20}xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"\
     \u{20}xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"\
     \u{20}xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"\
     \u{20}xmlns:wp14=\"http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing\"\
     \u{20}xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"\
     \u{20}xmlns:wpg=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\"";
pub(crate) const SHAPE_URI: &str =
    "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const GROUP_URI: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";

/// See the module docs. `size` is the object's (its shapes are stretched to
/// it, as on the page), `own` its text when it is a text box. `None` when
/// there is nothing to write: the labelled frame of something that is not
/// understood.
pub(crate) fn drawing_xml(
    drawing: &Drawing,
    size: (i64, i64),
    anchor: Option<&FloatAnchor>,
    own: Option<&TextBoxStory>,
    emit: EmitBlocks<'_>,
) -> Option<String> {
    let first = drawing.shapes.first()?;
    if drawing.unsupported.is_some() {
        return None;
    }
    let (cx, cy) = size;
    let alone = drawing.lone_shape().is_some();
    /* What a turned shape or group reaches past its extent. */
    let turn = drawing.turn().unwrap_or_default();
    let effect = turn.effect_extent_emu(cx, cy);
    let mut out = format!("<w:drawing{}>", fam(NAMESPACES));
    match anchor {
        Some(a) => emit_anchor_open(a, cx, cy, effect, &mut out),
        None => {
            out.push_str(&format!(
                "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
                 <wp:extent cx=\"{cx}\" cy=\"{cy}\"/>"
            ));
            emit_effect_extent(effect, &mut out);
            out.push_str("<wp:docPr id=\"1\" name=\"Shape\"/>");
        }
    }
    let uri = if alone { SHAPE_URI } else { GROUP_URI };
    out.push_str(&format!(
        "<wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri=\"{uri}\">"
    ));
    let mut writer = Shapes {
        own,
        emit,
        out: &mut out,
    };
    if alone {
        let frame = ShapeFrame {
            width_emu: cx,
            height_emu: cy,
            ..first.frame
        };
        writer.shape(first, &frame, None);
    } else {
        let (w, h) = (drawing.width_emu, drawing.height_emu);
        writer.out.push_str(&format!(
            "<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm{}><a:off x=\"0\" y=\"0\"/>\
             <a:ext cx=\"{cx}\" cy=\"{cy}\"/><a:chOff x=\"0\" y=\"0\"/>\
             <a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></wpg:grpSpPr>",
            transform_attrs(&turn)
        ));
        /* The members stand in the group's own space. */
        for (i, shape) in drawing.shapes.iter().enumerate() {
            let frame = shape.frame.uncarried(&turn, (w, h));
            writer.shape(shape, &frame, Some(i + 2));
        }
        writer.out.push_str("</wpg:wgp>");
    }
    out.push_str("</a:graphicData></a:graphic>");
    out.push_str(if anchor.is_some() {
        "</wp:anchor></w:drawing>"
    } else {
        "</wp:inline></w:drawing>"
    });
    Some(out)
}

struct Shapes<'a> {
    own: Option<&'a TextBoxStory>,
    emit: EmitBlocks<'a>,
    out: &'a mut String,
}

impl Shapes<'_> {
    /// One shape at `frame`; a member of a group says which one it is.
    fn shape(&mut self, shape: &Shape, frame: &ShapeFrame, member: Option<usize>) {
        let blank = shape.text.is_none() && !shape.own_story && shape.geometry.is_rect();
        if let (ShapeFill::Picture { .. }, Some(id), true) = (&shape.fill, member, blank) {
            self.out.push_str(&format!(
                "<pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"Picture {id}\"/>\
                 <pic:cNvPicPr/></pic:nvPicPr>"
            ));
            fill_xml(&shape.fill, "pic:blipFill", self.out);
            self.out.push_str("<pic:spPr>");
            place_xml(frame, self.out);
            geometry_xml(&shape.geometry, self.out);
            line_xml(shape.line.as_ref(), self.out);
            shadow_xml(shape.shadow.as_deref(), self.out);
            self.out.push_str("</pic:spPr></pic:pic>");
            return;
        }
        self.out.push_str("<wps:wsp>");
        if let Some(id) = member {
            self.out
                .push_str(&format!("<wps:cNvPr id=\"{id}\" name=\"Shape {id}\"/>"));
        }
        self.out.push_str(if is_connector(&shape.geometry) {
            "<wps:cNvCnPr/>"
        } else if shape.own_story && shape.geometry.is_rect() {
            "<wps:cNvSpPr txBox=\"1\"/>"
        } else {
            "<wps:cNvSpPr/>"
        });
        self.out.push_str("<wps:spPr>");
        place_xml(frame, self.out);
        geometry_xml(&shape.geometry, self.out);
        fill_xml(&shape.fill, "a:blipFill", self.out);
        line_xml(shape.line.as_ref(), self.out);
        shadow_xml(shape.shadow.as_deref(), self.out);
        self.out.push_str("</wps:spPr>");
        if let Some(c) = shape.text_color {
            /* A style names all four; what the shape says itself wins. */
            let color = color_xml(c);
            self.out.push_str("<wps:style>");
            for part in ["lnRef", "fillRef", "effectRef"] {
                self.out
                    .push_str(&format!("<a:{part} idx=\"0\">{color}</a:{part}>"));
            }
            self.out.push_str(&format!(
                "<a:fontRef idx=\"minor\">{color}</a:fontRef></wps:style>"
            ));
        }
        let text = match (self.own.filter(|_| shape.own_story), &shape.text) {
            (Some(own), _) => Some((own, 0)),
            (None, Some(t)) => Some((&t.story, t.turn)),
            (None, None) => None,
        };
        match text {
            Some((story, turn)) => {
                self.out.push_str("<wps:txbx>");
                self.out.push_str(&story_element(&story.body, self.emit));
                self.out.push_str("</wps:txbx>");
                self.out.push_str(&body_pr_xml(story, turn));
            }
            None => self.out.push_str("<wps:bodyPr/>"),
        }
        self.out.push_str("</wps:wsp>");
    }
}

/// Issue #869 — what the `<pic:spPr>` of a picture made anew says behind its
/// place: the outline it is cut to, what lies behind it, its border and its
/// shadow. A picture behind the picture is not said again.
pub(crate) fn look_xml(look: Option<&Shape>) -> String {
    let Some(look) = look else {
        return "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".to_owned();
    };
    let mut out = String::new();
    geometry_xml(&look.geometry, &mut out);
    if !matches!(look.fill, ShapeFill::Picture { .. }) {
        fill_xml(&look.fill, "", &mut out);
    }
    line_xml(look.line.as_ref(), &mut out);
    shadow_xml(look.shadow.as_deref(), &mut out);
    out
}

/// `true` for the shapes that join two points.
pub(crate) fn is_connector(geometry: &ShapeGeometry) -> bool {
    const JOINING: [&str; 4] = [
        "line",
        "straightConnector",
        "bentConnector",
        "curvedConnector",
    ];
    matches!(geometry, ShapeGeometry::Preset { name, .. }
        if JOINING.iter().any(|j| name.starts_with(j) && *name != "lineInv"))
}

fn place_xml(f: &ShapeFrame, out: &mut String) {
    let turn = transform_attrs(&f.framing());
    out.push_str(&format!(
        "<a:xfrm{turn}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        f.x_emu, f.y_emu, f.width_emu, f.height_emu
    ));
}

fn geometry_xml(geometry: &ShapeGeometry, out: &mut String) {
    match geometry {
        ShapeGeometry::Preset { name, adjust } => {
            out.push_str("<a:prstGeom");
            attribute("prst", name, out);
            out.push_str("><a:avLst>");
            for (name, value) in adjust {
                out.push_str("<a:gd");
                attribute("name", name, out);
                out.push_str(&format!(" fmla=\"val {value}\"/>"));
            }
            out.push_str("</a:avLst></a:prstGeom>");
        }
        ShapeGeometry::Custom(outline) => custom_geometry_xml(outline, out),
    }
}

/// `<a:custGeom>` of an outline in the notation of `layout::shape_geometry`.
fn custom_geometry_xml(outline: &str, out: &mut String) {
    let (mut guides, mut rect, mut paths) = (String::new(), String::new(), String::new());
    let mut open = false;
    for line in outline.lines() {
        let words: Vec<&str> = line.split_ascii_whitespace().collect();
        match words.as_slice() {
            ["g", name, formula @ ..] => {
                guides.push_str("<a:gd");
                attribute("name", name, &mut guides);
                attribute("fmla", &formula.join(" "), &mut guides);
                guides.push_str("/>");
            }
            ["r", l, t, r, b] => {
                rect.push_str("<a:rect");
                for (k, v) in [("l", l), ("t", t), ("r", r), ("b", b)] {
                    attribute(k, v, &mut rect);
                }
                rect.push_str("/>");
            }
            ["p", attributes @ ..] => {
                paths.push_str(if open { "</a:path><a:path" } else { "<a:path" });
                open = true;
                for (k, v) in attributes.iter().filter_map(|a| a.split_once('=')) {
                    attribute(k, v, &mut paths);
                }
                paths.push('>');
            }
            _ if !open => {}
            ["Z"] => paths.push_str("<a:close/>"),
            ["A", w, h, start, swing] => {
                paths.push_str("<a:arcTo");
                for (k, v) in [("wR", w), ("hR", h), ("stAng", start), ("swAng", swing)] {
                    attribute(k, v, &mut paths);
                }
                paths.push_str("/>");
            }
            [command, points @ ..] => {
                let element = match *command {
                    "M" => "moveTo",
                    "L" => "lnTo",
                    "Q" => "quadBezTo",
                    "C" => "cubicBezTo",
                    _ => continue,
                };
                paths.push_str(&format!("<a:{element}>"));
                for point in points.chunks_exact(2) {
                    paths.push_str("<a:pt");
                    attribute("x", point[0], &mut paths);
                    attribute("y", point[1], &mut paths);
                    paths.push_str("/>");
                }
                paths.push_str(&format!("</a:{element}>"));
            }
            [] => {}
        }
    }
    if open {
        paths.push_str("</a:path>");
    }
    out.push_str(&format!(
        "<a:custGeom><a:avLst/><a:gdLst>{guides}</a:gdLst><a:ahLst/><a:cxnLst/>{rect}\
         <a:pathLst>{paths}</a:pathLst></a:custGeom>"
    ));
}

/// The fill element; a picture's is called `picture` (it depends on where it
/// stands).
fn fill_xml(fill: &ShapeFill, picture: &str, out: &mut String) {
    match fill {
        ShapeFill::None => out.push_str("<a:noFill/>"),
        ShapeFill::Solid(c) => {
            out.push_str(&format!("<a:solidFill>{}</a:solidFill>", color_xml(*c)));
        }
        ShapeFill::Gradient(gradient) => gradient_xml(gradient, out),
        ShapeFill::Picture { key, crop } => {
            out.push_str(&format!("<{picture}><a:blip"));
            attribute("r:embed", key, out);
            out.push_str("/>");
            if !crop.is_none() {
                out.push_str(&source_rect(crop));
            }
            out.push_str(&format!("<a:stretch><a:fillRect/></a:stretch></{picture}>"));
        }
    }
}

fn gradient_xml(ShapeGradient { stops, run }: &ShapeGradient, out: &mut String) {
    out.push_str("<a:gradFill rotWithShape=\"1\"><a:gsLst>");
    for (at, c) in stops {
        out.push_str(&format!("<a:gs pos=\"{at}\">{}</a:gs>", color_xml(*c)));
    }
    out.push_str("</a:gsLst>");
    match run {
        GradientRun::Linear { angle, scaled } => out.push_str(&format!(
            "<a:lin ang=\"{angle}\" scaled=\"{}\"/>",
            u8::from(*scaled)
        )),
        GradientRun::Radial { x, y } => out.push_str(&format!(
            "<a:path path=\"circle\"><a:fillToRect l=\"{x}\" t=\"{y}\" r=\"{}\" b=\"{}\"/></a:path>",
            FULL_SCALE - x,
            FULL_SCALE - y
        )),
    }
    out.push_str("</a:gradFill>");
}

/// Issue #942 — `<a:effectLst>` with the shadow; nothing without one.
fn shadow_xml(shadow: Option<&ShapeShadow>, out: &mut String) {
    let Some(s) = shadow else { return };
    let side = |at: i64, near: &'static str, far: &'static str| match at {
        0 => near,
        FULL_SCALE => far,
        _ => "",
    };
    let align = [side(s.align[1], "t", "b"), side(s.align[0], "l", "r")].concat();
    let align = if align.is_empty() { "ctr" } else { &align };
    out.push_str(&format!(
        "<a:effectLst><a:outerShdw blurRad=\"{}\" dist=\"{}\" dir=\"{}\" sx=\"{}\" sy=\"{}\" \
         kx=\"{}\" ky=\"{}\" algn=\"{align}\" rotWithShape=\"{}\">{}</a:outerShdw></a:effectLst>",
        s.blur_emu,
        s.distance_emu,
        s.direction,
        s.scale[0],
        s.scale[1],
        s.skew[0],
        s.skew[1],
        u8::from(s.turns),
        color_xml(s.color)
    ));
}

fn line_xml(line: Option<&ShapeLine>, out: &mut String) {
    let Some(ShapeLine {
        width_emu,
        paint,
        dash,
        cap,
        join,
        head,
        tail,
        stripes,
    }) = line
    else {
        out.push_str("<a:ln><a:noFill/></a:ln>");
        return;
    };
    let name = match cap {
        ShapeLineCap::Flat => "flat",
        ShapeLineCap::Round => "rnd",
        ShapeLineCap::Square => "sq",
    };
    out.push_str(&format!("<a:ln w=\"{width_emu}\" cap=\"{name}\""));
    if !stripes.is_one() {
        out.push_str(&format!(" cmpd=\"{}\"", stripes.token()));
    }
    out.push('>');
    fill_xml(paint, "a:blipFill", out);
    if let Some(name) = preset_dash_name(dash, *cap) {
        out.push_str(&format!("<a:prstDash val=\"{name}\"/>"));
    } else if !dash.is_empty() {
        /* The reader takes the caps off a dash and gives them to the gap. */
        let caps = if *cap == ShapeLineCap::Flat { 0 } else { 1_000 };
        out.push_str("<a:custDash>");
        for pair in dash.chunks(2) {
            let gap = pair.get(1).map_or(0, |gap| (gap - caps).max(0));
            out.push_str(&format!(
                "<a:ds d=\"{}\" sp=\"{}\"/>",
                (pair[0] + caps) * 100,
                gap * 100
            ));
        }
        out.push_str("</a:custDash>");
    }
    out.push_str(match join {
        ShapeLineJoin::Round => "<a:round/>",
        ShapeLineJoin::Bevel => "<a:bevel/>",
        ShapeLineJoin::Miter => "<a:miter lim=\"800000\"/>",
    });
    for (end, arrow) in [("headEnd", head), ("tailEnd", tail)] {
        let Some(ArrowHead {
            kind,
            width,
            length,
        }) = arrow
        else {
            continue;
        };
        let kind = match kind {
            ArrowKind::Triangle => "triangle",
            ArrowKind::Stealth => "stealth",
            ArrowKind::Diamond => "diamond",
            ArrowKind::Oval => "oval",
            ArrowKind::Arrow => "arrow",
        };
        let size = |s: &ArrowSize| match s {
            ArrowSize::Small => "sm",
            ArrowSize::Medium => "med",
            ArrowSize::Large => "lg",
        };
        out.push_str(&format!(
            "<a:{end} type=\"{kind}\" w=\"{}\" len=\"{}\"/>",
            size(width),
            size(length)
        ));
    }
    out.push_str("</a:ln>");
}

fn attribute(name: &str, value: &str, out: &mut String) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    push_escaped_attr(value, out);
    out.push('"');
}

#[cfg(test)]
#[path = "writer_drawing_tests.rs"]
pub(super) mod tests;
