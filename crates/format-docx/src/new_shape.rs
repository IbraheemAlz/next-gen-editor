//! Issue #1305 - Insert > Shapes: Word's own markup of a new shape, and a
//! shape that gets a text.
//!
//! A new shape is its bytes from the first moment, the ones a save writes. The
//! view (`engine::Drawing`) is what the reader makes of them: the page shows
//! what the file will say.

use std::collections::HashMap;
use std::sync::Arc;

use engine::drawing::{Drawing, Shape, ShapeFrame, ShapeGeometry};
use engine::theme_palette::palette_color;
use engine::{Block, FloatAnchor, InlineKind, InlineObject, Paragraph, TextBoxStory};

use crate::parts::{shape_tree, shape_vml, textbox};
use crate::schema::drawing_patch::{Edits, taken};
use crate::schema::vml_patch::is_vml;
use crate::schema::wp_anchor::emit_anchor_open;
use crate::shape_look::{LookTheme, Parent, each_branch, look_of, markup, own_shape, prefix};
use crate::writer::{NAMESPACES, SHAPE_URI};

/// The shapes the menu has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewShape {
    Line,
    Arrow,
    Rectangle,
    RoundedRectangle,
    Ellipse,
    SpeechBubble,
}

/// The palette's column of the first accent, what Word paints a shape with.
const ACCENT_1: usize = 4;

impl NewShape {
    /// Its preset, and what Word names one.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            NewShape::Line => ("line", "Straight Connector"),
            NewShape::Arrow => ("straightConnector1", "Straight Arrow Connector"),
            NewShape::Rectangle => ("rect", "Rectangle"),
            NewShape::RoundedRectangle => ("roundRect", "Rectangle: Rounded Corners"),
            NewShape::Ellipse => ("ellipse", "Oval"),
            NewShape::SpeechBubble => ("wedgeRectCallout", "Speech Bubble: Rectangle"),
        }
    }

    fn is_line(self) -> bool {
        matches!(self, NewShape::Line | NewShape::Arrow)
    }

    /// The object, `size` EMU large, floating at `anchor`; `id` is its number
    /// among the drawings of the document.
    pub fn object(
        self,
        size: (i64, i64),
        anchor: FloatAnchor,
        id: u32,
        theme: &LookTheme,
    ) -> Option<InlineObject> {
        let (preset, name) = self.names();
        let anchor = FloatAnchor {
            doc_pr_xml: Some(format!("<wp:docPr id=\"{id}\" name=\"{name} {id}\"/>")),
            ..anchor
        };
        let xml = self.xml(preset, size, &anchor, theme);
        let top = shape_tree::parse(xml.as_bytes());
        let wsp = own_shape(top.first()?)?;
        let (fill, line) = theme.shapes.paint(wsp, &HashMap::new(), None);
        let (width_emu, height_emu) = size;
        let font = wsp.at(&["style", "fontRef"]);
        let shape = Shape {
            frame: ShapeFrame {
                width_emu,
                height_emu,
                ..Default::default()
            },
            geometry: ShapeGeometry::preset(preset),
            fill,
            line,
            text_color: font.and_then(|r| theme.shapes.color(r, None)),
            ..Default::default()
        };
        let mut drawing = Drawing {
            width_emu,
            height_emu,
            shapes: vec![shape],
            ..Default::default()
        };
        drawing.repair_bounds();
        Some(InlineObject {
            at: 0,
            kind: InlineKind::Image {
                rel_id: String::new(),
                width_emu,
                height_emu,
                media_key: None,
                framing: Default::default(),
            },
            anchor: Some(Box::new(anchor)),
            source_xml: Some(xml.into_bytes()),
            drawing: Some(Arc::new(drawing)),
            look: None,
        })
    }

    /// Word's `<w:drawing>` of a shape just drawn. The colours are its
    /// style's, the theme's first accent; a document without a theme gets them
    /// spelled out, because every program has another theme in mind then.
    fn xml(self, preset: &str, (cx, cy): (i64, i64), a: &FloatAnchor, theme: &LookTheme) -> String {
        let own = |inside: &str| match theme.is_there {
            true => String::new(),
            false => {
                let ([r, g, b], _) = palette_color(None, ACCENT_1, 0);
                format!(
                    "<a:solidFill><a:srgbClr val=\"{r:02X}{g:02X}{b:02X}\">{inside}\
                     </a:srgbClr></a:solidFill>"
                )
            }
        };
        const DARK: &str = "<a:shade val=\"15000\"/>";
        const ACCENT: &str = "<a:schemeClr val=\"accent1\"/>";
        let head = match self {
            NewShape::Arrow => "<a:tailEnd type=\"triangle\"/>",
            _ => "",
        };
        let (kind, fill, line, style) = if self.is_line() {
            let style = format!(
                "<a:lnRef idx=\"1\">{ACCENT}</a:lnRef><a:fillRef idx=\"0\">{ACCENT}</a:fillRef>\
                 <a:effectRef idx=\"0\">{ACCENT}</a:effectRef>\
                 <a:fontRef idx=\"minor\"><a:schemeClr val=\"tx1\"/></a:fontRef>"
            );
            ("<wps:cNvCnPr/>", String::new(), own(""), style)
        } else {
            let style = format!(
                "<a:lnRef idx=\"2\"><a:schemeClr val=\"accent1\">{DARK}</a:schemeClr></a:lnRef>\
                 <a:fillRef idx=\"1\">{ACCENT}</a:fillRef>\
                 <a:effectRef idx=\"0\">{ACCENT}</a:effectRef>\
                 <a:fontRef idx=\"minor\"><a:schemeClr val=\"lt1\"/></a:fontRef>"
            );
            ("<wps:cNvSpPr/>", own(""), own(DARK), style)
        };
        let line = match line.len() + head.len() {
            0 => String::new(),
            _ => format!("<a:ln>{line}{head}</a:ln>"),
        };
        let mut out = format!("<w:drawing{NAMESPACES}>");
        emit_anchor_open(a, cx, cy, (0, 0), &mut out);
        out.push_str(&format!(
            "<wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri=\"{SHAPE_URI}\"><wps:wsp>{kind}\
             <wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
             <a:prstGeom prst=\"{preset}\"><a:avLst/></a:prstGeom>{fill}{line}</wps:spPr>\
             <wps:style>{style}</wps:style><wps:bodyPr rot=\"0\" vert=\"horz\" wrap=\"square\" \
             lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" anchor=\"ctr\" \
             anchorCtr=\"0\"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic>\
             </wp:anchor></w:drawing>"
        ));
        out
    }
}

/// `true` when the shape `io` can get a text ([`with_text`]).
pub fn takes_text(io: &InlineObject) -> bool {
    let empty = |s: &Shape| {
        /* A text does not turn with its shape yet (#166). */
        s.text.is_none() && !s.own_story && s.frame.framing().is_identity()
    };
    let lone = io.drawing.as_deref().and_then(Drawing::lone_shape);
    matches!(io.kind, InlineKind::Image { .. })
        && lone.is_some_and(empty)
        && look_of(io).is_some_and(|l| l.can_fill)
}

/// The shape `io` as a text box with the one paragraph `text`: Word's "Add
/// Text". `None` where a shape takes none: a line, a group, a turned one.
pub fn with_text(io: &InlineObject, text: Paragraph) -> Option<InlineObject> {
    if !takes_text(io) {
        return None;
    }
    let InlineKind::Image {
        width_emu,
        height_emu,
        ..
    } = io.kind
    else {
        return None;
    };
    let xml = each_branch(&markup(io)?, &room_for_text)?;
    let mut story = TextBoxStory {
        body: vec![Block::Paragraph(text)],
        dirty: true,
        ..TextBoxStory::default()
    };
    place_of_text(xml.get(taken(xml.as_bytes())?)?, &mut story)?;
    story.story_ranges = textbox::element_ranges(xml.as_bytes(), b"w:txbxContent")
        .into_iter()
        .map(|(from, to)| Some((u32::try_from(from).ok()?, u32::try_from(to).ok()?)))
        .collect::<Option<_>>()?;
    story.source_xml = Some(xml);
    let mut drawing = Drawing::clone(io.drawing.as_deref()?);
    drawing.shapes.first_mut()?.own_story = true;
    Some(InlineObject {
        kind: InlineKind::TextBox {
            width_emu,
            height_emu,
            story: Box::new(story),
        },
        source_xml: None,
        drawing: Some(Arc::new(drawing)),
        look: None,
        ..io.clone()
    })
}

/// Where in the shape `src` its text stands, and what the box is painted with.
fn place_of_text(src: &str, story: &mut TextBoxStory) -> Option<()> {
    let top = shape_tree::parse(src.as_bytes());
    if is_vml(src.as_bytes()) {
        shape_vml::apply_text_place(shape_vml::first_shape(top.first()?)?, story);
        return Some(());
    }
    let shape = own_shape(top.first()?)?;
    let body = shape.child("bodyPr")?;
    textbox::apply_body_pr(&body.start, story);
    story.auto_fit = body.child("spAutoFit").is_some();
    let look = shape.child("spPr")?.range.clone();
    textbox::apply_sp_pr(src.get(look)?.as_bytes(), story);
    Some(())
}

/// One branch of the object with an empty text in its shape.
fn room_for_text(src: &str) -> Option<String> {
    const TEXT: &str = "<w:txbxContent><w:p/></w:txbxContent>";
    let top = shape_tree::parse(src.as_bytes());
    let mut edits = Edits::of(src);
    if is_vml(src.as_bytes()) {
        let shape = shape_vml::first_shape(top.first()?)?;
        let v = prefix(shape);
        let mut own = Parent::of(src, shape)?;
        own.put(&mut edits, None, format!("<{v}textbox>{TEXT}</{v}textbox>"));
        own.done(&mut edits)?;
    } else {
        let shape = own_shape(top.first()?)?;
        let wps = prefix(shape);
        let before = shape.child("bodyPr")?.range.start;
        edits.insert(before, format!("<{wps}txbx>{TEXT}</{wps}txbx>"));
    }
    edits.apply()
}
