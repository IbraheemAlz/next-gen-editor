//! Issue #856 — drawings that are no picture (shapes, lines, groups,
//! canvases, SmartArt, VML shapes) lowered from
//! their source bytes to [`engine::drawing::Drawing`].
//!
//! One pass over the finished document ([`lower_part`], once per part that
//! holds stories) fills [`engine::InlineObject::drawing`]; the source bytes
//! stay what a save writes. It runs last because it needs what the parts
//! before it say: the theme's colours and format scheme, the part's
//! relationships, the numbering of the lists inside a shape.
//!
//! **A group is flattened here.** Its children stand in the drawing's own
//! space afterwards: [`Space`] carries a child box through the group's child
//! coordinates, mirroring and turn. A line's width is not scaled with it.

use super::external_picture::ExternalPictures;
use super::shape_color::{ShapeTheme, percent};
use super::shape_tree::{Node, parse};
use super::shape_vml::{self, VmlTypes};
use super::textbox;
use crate::opc::archive::resolve_hyperlinks;
use crate::schema::grab_bag::NamespaceScope;
use crate::schema::measure::{EMU_EXTENT, MeasureSpec, attr_angle, attr_emu};
use crate::style_resolver::StyleResolver;
use engine::drawing::{
    Drawing, MAX_SHAPES, OnResize, Shape, ShapeFill, ShapeFrame, ShapeGeometry, ShapeLine,
    ShapeText, Turns, UnsupportedDrawing,
};
use engine::numbering::{NumberingDefinitions, resolve_story_markers};
use engine::{Block, InlineKind, InlineObject, TextBoxStory};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

/// The largest `ST_Coordinate`.
const MAX_COORDINATE: f64 = 27_273_042_316_900.0;

/// `ST_Coordinate` and `ST_PositiveCoordinate` among the children of a group:
/// its own units, any number of them to the EMU. Only what comes out in the
/// drawing's space has to fit a page ([`Drawing::repair_bounds`]).
const GROUP_COORD: MeasureSpec = MeasureSpec {
    signed: true,
    min: -MAX_COORDINATE,
    max: MAX_COORDINATE,
};
const GROUP_EXTENT: MeasureSpec = MeasureSpec {
    signed: false,
    min: 0.0,
    max: MAX_COORDINATE,
};

/// See [`PartScope::again`]: what a document may read again beyond the size
/// of its package.
pub(crate) const MAX_READ_AGAIN: usize = 32 << 20;

/// What the shapes of one part are read with.
pub(crate) struct PartScope<'a> {
    pub resolver: &'a StyleResolver<'a>,
    pub theme: &'a ShapeTheme,
    pub numbering: &'a NumberingDefinitions,
    /// `r:embed` → media key, of the part the shapes are in.
    pub media: &'a HashMap<String, String>,
    /// The pictures that part only links to.
    pub external: &'a ExternalPictures,
    /// That part's relationships: where the links in its texts lead.
    pub rels: &'a HashMap<String, String>,
    /// Relationship id → the bytes of a SmartArt drawing part with its own
    /// media keys.
    pub diagram: &'a dyn Fn(&str) -> Option<DiagramPart>,
    /// The bytes the DOCUMENT may still read of what it wrote once: a VML
    /// shape type is read for every shape that names it, a SmartArt part for
    /// every object that shows it. A small file could ask for gigabytes.
    pub again: &'a Cell<usize>,
}

/// The `dsp:` drawing Word saved beside a SmartArt object.
pub(crate) struct DiagramPart {
    pub xml: Vec<u8>,
    pub media: HashMap<String, String>,
}

/// The relationship id of the drawing a SmartArt data model (`dgm:dataModel`)
/// points to in its extension list.
pub(crate) fn diagram_drawing(data: &[u8]) -> Option<String> {
    parse(data)
        .iter()
        .find_map(|m| m.child("extLst")?.find("dataModelExt")?.attr("relId"))
}

/// Fill the drawings of a part's stories, those inside them included. In the
/// order of the part: a VML shape type is defined where it is first used.
pub(crate) fn lower_part<'b>(
    stories: impl IntoIterator<Item = &'b mut [Block]>,
    scope: &PartScope<'_>,
) {
    let mut types = VmlTypes::default();
    for blocks in stories {
        lower_blocks(blocks, scope, &mut types);
    }
}

fn lower_blocks(blocks: &mut [Block], scope: &PartScope<'_>, types: &mut VmlTypes) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for io in &mut p.inline_objects {
                    lower_object(io, scope, types);
                    /* As deep as the reader of the text itself goes: what is
                    nested deeper has no text, or no snapshot of the document
                    could be restored (`nesting_excess`). */
                    textbox::inside_a_story(|| {
                        for story in io.stories_mut() {
                            lower_blocks(&mut story.body, scope, types);
                        }
                    });
                }
            }
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    lower_blocks(&mut cell.blocks, scope, types);
                }
            }
        }
    }
}

fn lower_object(io: &mut InlineObject, scope: &PartScope<'_>, types: &mut VmlTypes) {
    let source = match &io.kind {
        InlineKind::TextBox { story, .. } => story.source_xml.as_deref().map(str::as_bytes),
        InlineKind::Image { .. } => io.source_xml.as_deref(),
        /* Word's horizontal line and a watermark too: objects of their own
        (issue #860). */
        _ => None,
    };
    /* Issue #225 — a picture without a file, where the part links to some. */
    let maybe_external = !scope.external.is_empty()
        && matches!(
            io.kind,
            InlineKind::Image {
                media_key: None,
                ..
            }
        );
    let is_picture = matches!(&io.kind, InlineKind::Image { rel_id, .. } if !rel_id.is_empty());
    let Some(source) = source
        .filter(|s| maybe_external || may_hold_a_shape(s) || (is_picture && may_have_a_look(s)))
    else {
        return;
    };
    let top = parse(source);
    let Some(object) = top.first() else { return };
    /* A group of several text boxes is no text box: its texts are painted in
    their places, and it is saved from its bytes. (The story writer puts one
    story into every `<w:txbxContent>` of its object.) */
    let stories = texts(object);
    let text_box = matches!(io.kind, InlineKind::TextBox { .. }) && stories.len() == 1;
    let reader = Reader {
        scope,
        source,
        text_box,
    };
    let lowered = if object.is("drawing") {
        reader.drawing(object)
    } else {
        shape_vml::lower(object, source, scope, types, text_box)
    };
    let Some(mut lowered) = lowered else {
        let look = match object.is("drawing") {
            _ if !is_picture => None,
            true => reader.look(object),
            false => shape_vml::picture_look(object, source, scope, types),
        };
        if maybe_external && let Some(file) = external_file(object, scope) {
            show_as_external(io, file.clone());
        } else {
            io.look = look.map(Arc::new);
        }
        return;
    };
    if let InlineKind::TextBox {
        width_emu,
        height_emu,
        story,
    } = &mut io.kind
    {
        if !text_box {
            io.source_xml = story.source_xml.take().map(String::into_bytes);
            io.kind = InlineKind::Image {
                rel_id: String::new(),
                width_emu: *width_emu,
                height_emu: *height_emu,
                media_key: None,
                framing: Default::default(),
            };
        } else if lowered.drawing.shapes.len() > 1 {
            /* The scan of the bytes took the last body properties of the
            group for the story's. */
            let TextBoxStory {
                inset_left_emu,
                inset_top_emu,
                inset_right_emu,
                inset_bottom_emu,
                v_align,
                ..
            } = TextBoxStory::default();
            (story.inset_left_emu, story.inset_top_emu) = (inset_left_emu, inset_top_emu);
            (story.inset_right_emu, story.inset_bottom_emu) = (inset_right_emu, inset_bottom_emu);
            story.v_align = v_align;
            if let Some(shape) = stories.first() {
                match shape.child("bodyPr") {
                    Some(b) => textbox::apply_body_pr(&b.start, story),
                    None => shape_vml::apply_text_place(shape, story),
                }
            }
        }
    }
    let plain = matches!(
        &io.kind,
        InlineKind::TextBox { story, .. } if is_plain_box(&lowered.drawing, story)
    );
    /* The scan of a VML element's bytes took the size and the place of the
    first shape that has them: inside a group, those of a member (#990). */
    let whole = lowered.extent;
    match &mut io.kind {
        InlineKind::Image {
            rel_id,
            media_key,
            width_emu,
            height_emu,
            ..
        } => {
            /* A picture that only the fallback branch holds stands in for a
            drawing the reader does not understand. */
            if lowered.drawing.unsupported.is_some() && !rel_id.is_empty() {
                return;
            }
            /* The scan of the bytes takes the first picture inside a group
            for the object's own. */
            if !rel_id.is_empty() {
                rel_id.clear();
                *media_key = None;
            }
            if let Some((w, h)) = whole {
                (*width_emu, *height_emu) = (w, h);
            }
        }
        InlineKind::TextBox {
            width_emu,
            height_emu,
            ..
        } => {
            /* A side the style does not name keeps the scan's default. */
            let (w, h) = whole.unwrap_or_default();
            if w > 0 {
                *width_emu = w;
            }
            if h > 0 {
                *height_emu = h;
            }
        }
        _ => {}
    }
    if whole.is_some() {
        io.anchor = lowered.anchor.take();
    }
    if !plain {
        lowered.drawing.repair_bounds();
        io.drawing = Some(Arc::new(lowered.drawing));
    }
}

/// Issue #225 — the file of the one picture `object` is, when it is only
/// linked to: its name, as far as the address says one.
fn external_file<'a>(object: &Node, scope: &PartScope<'a>) -> Option<&'a Option<String>> {
    let ids = if object.is("drawing") {
        let place = object.child("inline").or_else(|| object.child("anchor"))?;
        let blip = place.at(&["graphic", "graphicData", "pic", "blipFill", "blip"])?;
        [blip.attr("r:embed"), blip.attr("r:link")]
    } else {
        let image = object.children.iter().find_map(|c| c.child("imagedata"))?;
        [image.attr("r:id"), image.attr("r:href")]
    };
    let mut ids = ids.iter().flatten();
    ids.find_map(|id| scope.external.get(id))
}

/// The frame that stands for a picture whose `file` is not in the document. It
/// is saved from its bytes, like every object the page does not draw.
fn show_as_external(io: &mut InlineObject, file: Option<String>) {
    let InlineKind::Image {
        rel_id,
        width_emu,
        height_emu,
        ..
    } = &mut io.kind
    else {
        return;
    };
    rel_id.clear();
    let mut drawing = Drawing {
        file,
        ..Drawing::unsupported(UnsupportedDrawing::LinkedPicture, *width_emu, *height_emu)
    };
    drawing.repair_bounds();
    io.drawing = Some(Arc::new(drawing));
}

/// A picture in a group that has no file here (issue #225): its box.
pub(crate) fn frame_without_picture(shape: &mut Shape) {
    if !matches!(shape.fill, ShapeFill::Picture { .. }) && shape.line.is_none() {
        shape.line = Some(placeholder_line());
    }
}

/// The shapes that carry a `<w:txbxContent>`.
fn texts(object: &Node) -> Vec<&Node> {
    let mut out = Vec::new();
    let mut open = vec![object];
    while let Some(n) = open.pop() {
        if n.at(&["txbx", "txbxContent"]).is_some() || n.at(&["textbox", "txbxContent"]).is_some() {
            out.push(n);
        }
        open.extend(&n.children);
    }
    out
}

/// A cheap look at the bytes: a plain picture is not parsed again.
fn may_hold_a_shape(source: &[u8]) -> bool {
    const MARKS: [&[u8]; 8] = [
        b"<wps:",
        b"<wpg:",
        b"<wpc:",
        b"<v:",
        b":relIds",
        b":chart",
        b":contentPart",
        b":lockedCanvas",
    ];
    let has = |mark: &[u8]| source.windows(mark.len()).any(|w| w == mark);
    MARKS.iter().any(|m| has(m)) || has(b"<w:object")
}

/// Issue #1338 — the same for a picture that is more than its file: a border,
/// something behind it, another outline than its rectangle, a shadow.
fn may_have_a_look(source: &[u8]) -> bool {
    const MARKS: [&[u8]; 6] = [
        b":ln",
        b":style",
        b":solidFill",
        b":gradFill",
        b":custGeom",
        b":outerShdw",
    ];
    let has = |mark: &[u8]| source.windows(mark.len()).any(|w| w == mark);
    MARKS.iter().any(|m| has(m)) || (has(b":prstGeom") && !has(b"prst=\"rect\""))
}

/// `true` when a text box looks exactly like the rectangle the text-box
/// painter draws on its own, as large as the object.
pub fn is_plain_box(drawing: &Drawing, story: &TextBoxStory) -> bool {
    let [shape] = drawing.shapes.as_slice() else {
        return false;
    };
    let f = &shape.frame;
    if (f.x_emu, f.y_emu, f.width_emu, f.height_emu)
        != (0, 0, drawing.width_emu, drawing.height_emu)
    {
        return false;
    }
    let fill = match &shape.fill {
        ShapeFill::None => None,
        ShapeFill::Solid(c) => Some(*c),
        _ => return false,
    };
    let outline = match &shape.line {
        None => None,
        Some(ShapeLine {
            width_emu,
            paint: ShapeFill::Solid(color),
            dash,
            stripes,
            ..
        }) if dash.is_empty() && stripes.is_one() => Some((*color, *width_emu)),
        Some(_) => return false,
    };
    shape.geometry.is_rect()
        && shape.frame.rotation == 0
        && shape.text_color.is_none()
        && shape.shadow.is_none()
        && fill == story.fill
        && outline == story.outline.map(|o| (o.color, o.width_emu))
}

/// A drawing with what its object did not know yet.
pub(crate) struct Lowered {
    pub drawing: Drawing,
    /// What only the element as a whole can tell of a VML object: its
    /// extent, and [`Self::anchor`]. `None` for DrawingML, whose
    /// `<wp:inline>` / `<wp:anchor>` the scan of the bytes reads.
    pub extent: Option<(i64, i64)>,
    /// Where a VML object floats.
    pub anchor: Option<Box<engine::FloatAnchor>>,
}

impl From<Drawing> for Lowered {
    fn from(drawing: Drawing) -> Self {
        Lowered {
            drawing,
            extent: None,
            anchor: None,
        }
    }
}

/// A group's place in the drawing and the space its children stand in.
#[derive(Debug, Clone, Copy)]
pub struct Space {
    /// The group itself, in the drawing's space.
    pub frame: ShapeFrame,
    /// `<a:chOff>` and `<a:chExt>`.
    pub origin: (i64, i64),
    pub extent: (i64, i64),
}

impl Space {
    /// The drawing itself: one unit is one EMU.
    pub fn whole(width_emu: i64, height_emu: i64) -> Self {
        Space {
            frame: ShapeFrame {
                width_emu,
                height_emu,
                ..Default::default()
            },
            origin: (0, 0),
            extent: (width_emu, height_emu),
        }
    }

    /// The drawing's EMU to one unit of the children, along x and y.
    pub fn scale(&self) -> (f64, f64) {
        let by = |to: i64, from: i64| {
            if from > 0 {
                to as f64 / from as f64
            } else {
                1.0
            }
        };
        (
            by(self.frame.width_emu, self.extent.0),
            by(self.frame.height_emu, self.extent.1),
        )
    }

    /// A child's box in the drawing's space.
    pub fn place(&self, child: ShapeFrame) -> ShapeFrame {
        let g = &self.frame;
        let (sx, sy) = self.scale();
        let f = ShapeFrame {
            x_emu: child.x_emu.saturating_sub(self.origin.0),
            y_emu: child.y_emu.saturating_sub(self.origin.1),
            ..child
        }
        .stretched(sx, sy)
        .carried(&g.framing(), (g.width_emu, g.height_emu));
        ShapeFrame {
            x_emu: f.x_emu.saturating_add(g.x_emu),
            y_emu: f.y_emu.saturating_add(g.y_emu),
            ..f
        }
    }
}

struct Reader<'a> {
    scope: &'a PartScope<'a>,
    source: &'a [u8],
    /// The object is a text box: the shape around its one
    /// `<w:txbxContent>` holds the object's own story.
    text_box: bool,
}

impl Reader<'_> {
    fn drawing(&self, object: &Node) -> Option<Lowered> {
        let place = object.child("inline").or_else(|| object.child("anchor"))?;
        let extent = place.child("extent");
        let side = |k: &[u8]| {
            extent
                .and_then(|e| attr_emu(&e.start, k, EMU_EXTENT))
                .unwrap_or(0)
        };
        let (w, h) = (side(b"cx"), side(b"cy"));
        let content = place.at(&["graphic", "graphicData"])?.children.first()?;
        let whole = Space::whole(w, h);
        let mut shapes = Vec::new();
        let mut on_resize = OnResize::Stretch;
        let mut group = None;
        let mut turns = Turns::AsDrawn;
        if content.is("pic") {
            return None;
        } else if content.is("wsp") {
            shapes.push(self.shape(
                content,
                ShapeFrame {
                    x_emu: 0,
                    y_emu: 0,
                    width_emu: w,
                    height_emu: h,
                    ..own_frame(content)
                },
                None,
            ));
        } else if content.is("wgp") || content.is("lockedCanvas") {
            if content.is("wgp") {
                group = Some(group_frame(content).framing());
            } else {
                turns = Turns::Not;
            }
            self.group(content, &whole, true, None, &mut shapes);
        } else if content.is("wpc") {
            let fill = content
                .child("bg")
                .and_then(|b| self.fill(b, None))
                .unwrap_or_default();
            let line = content
                .at(&["whole", "ln"])
                .and_then(|l| self.scope.theme.line(Some(l), None, self.scope.media));
            /* The canvas itself, painted or not. */
            on_resize = OnResize::Canvas;
            shapes.push(Shape {
                frame: whole.frame,
                fill,
                line,
                ..Default::default()
            });
            self.members(content, &whole, None, &mut shapes);
        } else if content.is("relIds") {
            return Some(self.diagram(content, w, h).into());
        } else {
            let what = if content.is("chart") {
                UnsupportedDrawing::Chart
            } else if content.is("contentPart") {
                UnsupportedDrawing::Ink
            } else {
                UnsupportedDrawing::Other
            };
            return Some(Drawing::unsupported(what, w, h).into());
        }
        let drawing = Drawing {
            width_emu: w,
            height_emu: h,
            shapes,
            on_resize,
            turns,
            ..Default::default()
        };
        Some(match group {
            Some(turn) => drawing.into_group(turn).into(),
            None => drawing.into(),
        })
    }

    fn fill(&self, parent: &Node, group: Option<&ShapeFill>) -> Option<ShapeFill> {
        self.scope.theme.fill(parent, None, self.scope.media, group)
    }

    /// A group's shapes, in the space `parent`. The outermost one of a
    /// drawing takes the drawing's extent (`whole`), whatever its own says.
    fn group(
        &self,
        g: &Node,
        parent: &Space,
        whole: bool,
        fill: Option<&ShapeFill>,
        out: &mut Vec<Shape>,
    ) {
        let props = g.child("grpSpPr");
        let xfrm = props.and_then(|p| p.child("xfrm"));
        let own = xfrm.map(frame).unwrap_or_default();
        let point = |name: &str, x: &[u8], y: &[u8]| {
            let e = xfrm?.child(name)?;
            Some((
                attr_emu(&e.start, x, GROUP_COORD)?,
                attr_emu(&e.start, y, GROUP_COORD)?,
            ))
        };
        let extent = point("chExt", b"cx", b"cy").filter(|(w, h)| *w > 0 || *h > 0);
        let placed = if whole {
            ShapeFrame {
                x_emu: 0,
                y_emu: 0,
                width_emu: parent.frame.width_emu,
                height_emu: parent.frame.height_emu,
                ..own
            }
        } else {
            parent.place(own)
        };
        let space = Space {
            frame: placed,
            origin: point("chOff", b"x", b"y").unwrap_or((own.x_emu, own.y_emu)),
            extent: extent.unwrap_or(if own.width_emu > 0 || own.height_emu > 0 {
                (own.width_emu, own.height_emu)
            } else {
                (placed.width_emu, placed.height_emu)
            }),
        };
        let own_fill = props.and_then(|p| self.fill(p, fill));
        self.members(g, &space, own_fill.as_ref().or(fill), out);
    }

    fn members(&self, g: &Node, space: &Space, fill: Option<&ShapeFill>, out: &mut Vec<Shape>) {
        for c in &g.children {
            if out.len() >= MAX_SHAPES {
                return;
            }
            if c.is("wsp") || c.is("sp") || c.is("cxnSp") {
                out.push(self.shape(c, space.place(own_frame(c)), fill));
            } else if c.is("pic") {
                let mut shape = self.shape(c, space.place(own_frame(c)), fill);
                if let Some(blip) = self.fill(c, None) {
                    shape.fill = blip;
                }
                frame_without_picture(&mut shape);
                out.push(shape);
            } else if c.is("grpSp") || c.is("wgp") {
                self.group(c, space, false, fill, out);
            } else if c.is("graphicFrame") {
                /* A chart or a table inside a group: its box. */
                out.push(Shape {
                    frame: space.place(c.child("xfrm").map(frame).unwrap_or_default()),
                    line: Some(placeholder_line()),
                    ..Default::default()
                });
            }
        }
    }

    /// Issue #1338 — [`InlineObject::look`] of the picture in `object`.
    fn look(&self, object: &Node) -> Option<Shape> {
        let place = object.child("inline").or_else(|| object.child("anchor"))?;
        let pic = place.at(&["graphic", "graphicData", "pic"])?;
        let mut look = Shape {
            text: None,
            text_color: None,
            ..self.shape(pic, ShapeFrame::default(), None)
        };
        look.repair_bounds();
        (look != Shape::default()).then_some(look)
    }

    /// One `<wps:wsp>`, `<a:sp>`, `<dsp:sp>`, `<wps:cxnSp>` or `<pic:pic>`
    /// standing at `frame`.
    fn shape(&self, sp: &Node, frame: ShapeFrame, group: Option<&ShapeFill>) -> Shape {
        let theme = self.scope.theme;
        let props = sp.child("spPr");
        let style = sp.child("style");
        let reference = |name: &str| style.and_then(|s| s.child(name));
        let own_story = self.text_box && sp.at(&["txbx", "txbxContent"]).is_some();
        let (fill, line) = theme.paint(sp, self.scope.media, group);
        Shape {
            frame,
            geometry: props.map(geometry).unwrap_or_default(),
            fill,
            line,
            shadow: props.and_then(|p| theme.shadow(p)),
            text: if own_story { None } else { self.text(sp) },
            text_color: reference("fontRef").and_then(|r| theme.color(r, None)),
            own_story,
        }
    }

    /// The text of a shape that is a part of its drawing.
    fn text(&self, sp: &Node) -> Option<Box<ShapeText>> {
        if !textbox::may_nest() {
            return None;
        }
        let mut story = TextBoxStory::default();
        let body = match (sp.at(&["txbx", "txbxContent"]), sp.child("txBody")) {
            (Some(content), _) => {
                let bytes = self.source.get(content.range.clone()).unwrap_or_default();
                story.body = self.scope.story(bytes);
                sp.child("bodyPr")
            }
            (None, Some(body)) => {
                story.body = super::shape_text::paragraphs(body, self.scope.theme);
                story.unstyled = true;
                body.child("bodyPr")
            }
            (None, None) => return None,
        };
        /* A story nobody can type into need not lay out its one empty
        paragraph. */
        if story.body.iter().all(|b| match b {
            Block::Paragraph(p) => p.text.is_empty(),
            Block::Table(_) => false,
        }) {
            return None;
        }
        let mut turn = 0;
        if let Some(b) = body {
            textbox::apply_body_pr(&b.start, &mut story);
            turn = text_turn(b);
        }
        Some(Box::new(ShapeText {
            story,
            frame: sp.child("txXfrm").map(self::frame),
            turn,
        }))
    }

    /// SmartArt: Word stores the picture of the diagram as shapes in a part
    /// of their own.
    fn diagram(&self, ids: &Node, w: i64, h: i64) -> Drawing {
        let unknown = || Drawing::unsupported(UnsupportedDrawing::SmartArt, w, h);
        let part = ids
            .attr("r:dm")
            .filter(|_| self.scope.may_read_again())
            .and_then(|rid| (self.scope.diagram)(&rid));
        let Some(part) = part else { return unknown() };
        self.scope.read_again(part.xml.len());
        let top = parse(&part.xml);
        let Some(tree) = top.iter().find_map(|d| d.child("spTree")) else {
            return unknown();
        };
        let scope = PartScope {
            media: &part.media,
            external: &HashMap::new(),
            diagram: &|_| None,
            ..*self.scope
        };
        let mut shapes = Vec::new();
        Reader {
            scope: &scope,
            source: &part.xml,
            text_box: false,
        }
        .members(tree, &Space::whole(w, h), None, &mut shapes);
        if shapes.is_empty() {
            return unknown();
        }
        Drawing {
            width_emu: w,
            height_emu: h,
            shapes,
            on_resize: OnResize::Keep,
            ..Default::default()
        }
    }
}

impl PartScope<'_> {
    pub fn may_read_again(&self) -> bool {
        self.again.get() > 0
    }

    /// Count `bytes` against [`Self::again`].
    pub fn read_again(&self, bytes: usize) {
        self.again.set(self.again.get().saturating_sub(bytes));
    }

    /// The blocks of a `<w:txbxContent>` that is only painted: with its list
    /// markers and picture keys, no source ties.
    pub fn story(&self, content: &[u8]) -> Vec<Block> {
        let mut blocks = textbox::parse_story(content, self.resolver, &NamespaceScope::default())
            .unwrap_or_default();
        if !self.numbering.num_instances.is_empty() {
            resolve_story_markers(&mut blocks, self.numbering, |_| Default::default());
        }
        resolve_hyperlinks(&mut blocks, self.rels);
        engine::for_each_image_mut(&mut blocks, &mut |kind| {
            if let InlineKind::Image {
                rel_id, media_key, ..
            } = kind
            {
                *media_key = self.media.get(rel_id.as_str()).cloned();
            }
        });
        blocks
    }
}

/// The frame of a shape as its own `spPr` writes it.
fn own_frame(sp: &Node) -> ShapeFrame {
    sp.at(&["spPr", "xfrm"]).map(frame).unwrap_or_default()
}

/// The frame a group says it has.
fn group_frame(g: &Node) -> ShapeFrame {
    g.at(&["grpSpPr", "xfrm"]).map(frame).unwrap_or_default()
}

/// Issue #1099 — how the shape or the group of a `<w:drawing>` says it is
/// turned and mirrored: what [`Drawing::turn`] of it is read from. `None` for
/// everything else.
pub(crate) fn turn_of(src: &[u8]) -> Option<engine::ImageFraming> {
    let top = parse(src);
    let object = top.first()?;
    let place = object.child("inline").or_else(|| object.child("anchor"))?;
    let content = place.at(&["graphic", "graphicData"])?.children.first()?;
    let said = if content.is("wsp") {
        own_frame(content)
    } else if content.is("wgp") {
        group_frame(content)
    } else {
        return None;
    };
    Some(said.framing())
}

/// `<a:xfrm>` / `<dsp:txXfrm>`.
fn frame(x: &Node) -> ShapeFrame {
    let of = |child: &str, k: &[u8], spec| {
        x.child(child)
            .and_then(|c| attr_emu(&c.start, k, spec))
            .unwrap_or(0)
    };
    ShapeFrame {
        x_emu: of("off", b"x", GROUP_COORD),
        y_emu: of("off", b"y", GROUP_COORD),
        width_emu: of("ext", b"cx", GROUP_EXTENT),
        height_emu: of("ext", b"cy", GROUP_EXTENT),
        rotation: attr_angle(&x.start, b"rot"),
        flip_h: x.on("flipH"),
        flip_v: x.on("flipV"),
    }
}

/// The quarter turn of a body's lines.
fn text_turn(body: &Node) -> i32 {
    match body.attr("vert").as_deref() {
        Some("vert" | "eaVert" | "wordArtVert" | "mongolianVert" | "wordArtVertRtl") => 5_400_000,
        Some("vert270") => 16_200_000,
        _ => 0,
    }
}

/// The outline of something the reader does not draw: a hairline box.
pub(crate) fn placeholder_line() -> ShapeLine {
    ShapeLine {
        width_emu: 6_350,
        paint: ShapeFill::Solid([0xA0, 0xA0, 0xA0, 255]),
        ..Default::default()
    }
}

/// `<a:prstGeom>` or `<a:custGeom>`.
fn geometry(props: &Node) -> ShapeGeometry {
    if let Some(c) = props.child("custGeom") {
        return ShapeGeometry::Custom(custom_geometry(c));
    }
    let Some(p) = props.child("prstGeom") else {
        return ShapeGeometry::default();
    };
    ShapeGeometry::Preset {
        name: p.attr("prst").unwrap_or_else(|| "rect".into()),
        adjust: p.child("avLst").map_or_else(Vec::new, |l| {
            l.children
                .iter()
                .take(64)
                .filter_map(|g| {
                    let formula = g.attr("fmla")?;
                    let value = formula.trim().strip_prefix("val")?.trim().parse::<f64>();
                    Some((
                        g.attr("name")?,
                        value.ok().filter(|v| v.is_finite())? as i64,
                    ))
                })
                .collect()
        }),
    }
}

/// A custom geometry in the notation of `layout::shape_geometry`.
fn custom_geometry(c: &Node) -> String {
    let mut out = String::new();
    let words = |v: Option<String>| -> String {
        let v = v.unwrap_or_default();
        v.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
    };
    let mut line = |parts: &[&str]| {
        out.push_str(&parts.join(" "));
        out.push('\n');
    };
    for list in ["avLst", "gdLst"] {
        for g in c.child(list).iter().flat_map(|l| &l.children) {
            /* A name is one word: nothing could refer to another. */
            let name = words(g.attr("name")).replace(' ', "_");
            if !name.is_empty() {
                line(&["g", &name, &words(g.attr("fmla"))]);
            }
        }
    }
    if let Some(r) = c.child("rect") {
        let side = |k: &str| Some(words(r.attr(k))).filter(|v| !v.is_empty());
        if let (Some(l), Some(t), Some(r), Some(b)) = (side("l"), side("t"), side("r"), side("b")) {
            line(&["r", &l, &t, &r, &b]);
        }
    }
    for p in c.child("pathLst").iter().flat_map(|l| &l.children) {
        let mut head = vec!["p".to_string()];
        for k in ["w", "h", "fill", "stroke"] {
            if let Some(v) = p.attr(k) {
                head.push(format!("{k}={}", words(Some(v)).replace(' ', "")));
            }
        }
        line(&[&head.join(" ")]);
        for command in &p.children {
            let mut parts: Vec<String> = Vec::new();
            for pt in command.children.iter().filter(|c| c.is("pt")) {
                parts.push(words(pt.attr("x")));
                parts.push(words(pt.attr("y")));
            }
            let letter = if command.is("moveTo") {
                "M"
            } else if command.is("lnTo") {
                "L"
            } else if command.is("quadBezTo") {
                "Q"
            } else if command.is("cubicBezTo") {
                "C"
            } else if command.is("arcTo") {
                parts = ["wR", "hR", "stAng", "swAng"]
                    .map(|k| words(command.attr(k)))
                    .to_vec();
                "A"
            } else if command.is("close") {
                "Z"
            } else {
                continue;
            };
            line(&[letter, &parts.join(" ")]);
        }
    }
    out
}

/// The share a `bodyPr`'s `normAutofit fontScale` leaves of a font size.
pub(crate) fn font_scale(body: &Node) -> f64 {
    body.child("normAutofit")
        .and_then(|n| percent(&n.attr("fontScale")?))
        .filter(|v| (0.01..=1.0).contains(v))
        .unwrap_or(1.0)
}

#[cfg(test)]
#[path = "shape_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "picture_look_tests.rs"]
mod look_tests;
