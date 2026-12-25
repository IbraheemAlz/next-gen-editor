//! Issue #856 — drawings (shapes, groups, charts, SmartArt) on a PDF page.
//!
//! The items of a [`DrawingBox`] are layout's: paths with their fill, line
//! and transform, pictures and laid-out text, y down, relative to the
//! drawing's top-left corner. Each path is written in its OWN space under one
//! `cm` that places it and turns y over, so its points, its pen and its
//! dashes are the numbers `render` hands the canvas.
//!
//! Colours that are not opaque blend through an `ExtGState`: `/ca` / `/CA`
//! for one alpha, a luminosity soft mask for a gradient whose stops differ.
//! PDF/A-1b and PDF/X-3 forbid transparency altogether: there a paint is
//! mixed with the paper's colour, and the export report counts those that hide
//! something by it ([`PdfWarning::TransparencyFlattened`]).
//!
//! [`DrawingResources`] collects what the pages' resource dictionaries must
//! name while the contents are built, and writes it once they are final. A
//! document without drawings adds no object and no key.
//!
//! [`PdfWarning::TransparencyFlattened`]: crate::PdfWarning::TransparencyFlattened

use crate::Res;
use layout::{
    DrawingBox, DrawingImage, DrawingItem, DrawingText, GradientStop, LineCap, LineJoin, PathItem,
    PathSeg, Point, Transform, VectorPaint, VectorPath, VectorStroke,
};
use pdf_writer::types::{FunctionShadingType, LineCapStyle, LineJoinStyle, MaskType};
use pdf_writer::writers::Resources;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};
use std::collections::{BTreeSet, HashMap};
use text_pipeline::{LoadedFont, OutlineCmd};

/// One entry of a page's resource dictionary, by its place in the lists of
/// [`DrawingResources`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Used {
    State(usize),
    Pattern(usize),
    Letter(usize),
}

/// A letter as a shape, its em [`LETTER_EM`] units high.
#[derive(Debug, Clone, PartialEq)]
struct Letter {
    outline: Vec<OutlineCmd>,
    /// Filled and gone round with a line, or filled only.
    bold: bool,
}

pub(crate) const LETTER_EM: f32 = 1000.0;

/// A glyph of a font, bold or not.
pub(crate) type LetterKey = (String, u16, bool);

/// An `ExtGState`.
#[derive(Debug, Clone, PartialEq)]
enum State {
    /// Constant alpha of fills and of lines.
    Alpha { fill: u8, stroke: u8 },
    /// The luminosity mask of a gradient's alpha.
    Mask { alpha: Gradient, bbox: [f32; 4] },
}

/// A gradient in the terms of a PDF shading.
#[derive(Debug, Clone, PartialEq)]
struct Gradient {
    /// Four numbers of an axial shading, six of a radial one.
    coords: Vec<f32>,
    /// Shading space to its parent's: a page's default space for a pattern,
    /// the path's own for a mask.
    matrix: Transform,
    /// Offsets never fall, from 0 to 1. Three components, or one (a mask).
    stops: Vec<(f32, Vec<f32>)>,
}

/// What the drawings of an export need besides their content operators.
pub(crate) struct DrawingResources {
    /// PDF/A-1b and PDF/X-3: no transparency.
    flatten: bool,
    page: usize,
    /// Issue #860 — the page's colour; `None` is white.
    paper: Option<[u8; 3]>,
    /// What the text a drawing stands in is turned by. A pattern is placed on
    /// the page and not by the current matrix, so its own takes this in.
    pub(crate) outer: Transform,
    states: Vec<State>,
    patterns: Vec<Gradient>,
    letters: Vec<Letter>,
    /// Where each asked for stands among them; `None`: there is nothing of it
    /// to see.
    known_letters: HashMap<LetterKey, Option<usize>>,
    pages: Vec<BTreeSet<Used>>,
    /// Paints made opaque that now hide something.
    flattened: usize,
    /// Issue #1021 — what the page's behind-text objects have painted over so
    /// far, in page space. Elsewhere the paper is bare, and a colour mixed
    /// with the paper is what the page shows. `None` from the first text on:
    /// anything may lie under a paint.
    covered: Option<Vec<[f32; 4]>>,
}

/// Past this many rects a paint counts as over one of them.
const MAX_COVERED: usize = 512;

fn unit(v: u8) -> f32 {
    f32::from(v) / 255.0
}

fn rgb([r, g, b, _]: [u8; 4]) -> [f32; 3] {
    [unit(r), unit(g), unit(b)]
}

/// `c` over the paper (issue #860: of the page's colour, else white).
fn on_paper([r, g, b, a]: [u8; 4], paper: Option<[u8; 3]>) -> [u8; 4] {
    let [pr, pg, pb] = paper.unwrap_or([255; 3]);
    let mix = |v: u8, p: u8| {
        let a = u32::from(a);
        ((u32::from(v) * a + u32::from(p) * (255 - a) + 127) / 255) as u8
    };
    [mix(r, pr), mix(g, pg), mix(b, pb), 255]
}

/// The stops of a shading function: they start at 0 and end at 1.
fn full_range(stops: &[GradientStop], comps: impl Fn([u8; 4]) -> Vec<f32>) -> Vec<(f32, Vec<f32>)> {
    let mut out: Vec<(f32, Vec<f32>)> = stops.iter().map(|s| (s.offset, comps(s.color))).collect();
    if let Some((at, c)) = out.first().cloned()
        && at > 0.0
    {
        out.insert(0, (0.0, c));
    }
    if let Some((at, c)) = out.last().cloned()
        && at < 1.0
    {
        out.push((1.0, c));
    }
    out
}

impl Gradient {
    /// `None` for a paint of one colour.
    fn new(
        paint: &VectorPaint,
        matrix: Transform,
        comps: impl Fn([u8; 4]) -> Vec<f32>,
    ) -> Option<Self> {
        let stops = full_range(paint.stops()?, comps);
        match paint {
            VectorPaint::Solid(_) => None,
            VectorPaint::Linear { from, to, .. } => Some(Gradient {
                coords: vec![from.x, from.y, to.x, to.y],
                matrix,
                stops,
            }),
            VectorPaint::Radial { center, radii, .. } => {
                /* An ellipse is a circle, stretched about its centre. */
                let stretch = Transform::translate(-center.x, -center.y)
                    .then(Transform::scale(1.0, radii.height / radii.width))
                    .then(Transform::translate(center.x, center.y));
                Some(Gradient {
                    coords: vec![center.x, center.y, 0.0, center.x, center.y, radii.width],
                    matrix: stretch.then(matrix),
                    stops,
                })
            }
        }
    }

    fn write_shading(&self, mut s: pdf_writer::writers::FunctionShading<'_>, function: Ref) {
        s.shading_type(if self.coords.len() == 4 {
            FunctionShadingType::Axial
        } else {
            FunctionShadingType::Radial
        });
        if self.stops.first().is_some_and(|(_, c)| c.len() == 1) {
            s.color_space().device_gray();
        } else {
            s.color_space().device_rgb();
        }
        s.coords(self.coords.iter().copied());
        s.extend([true, true]);
        s.function(function);
    }

    /// Write the colour function and answer its id: one straight blend, or
    /// one per pair of stops, stitched.
    fn write_function(&self, pdf: &mut Pdf, alloc: &mut dyn FnMut() -> Ref) -> Ref {
        let mut parts: Vec<(f32, Ref)> = Vec::new();
        for pair in self.stops.windows(2) {
            let [(a, c0), (b, c1)] = pair else { continue };
            /* Two stops at one offset are a hard change: nothing between. */
            if b <= a {
                continue;
            }
            let id = alloc();
            pdf.exponential_function(id)
                .domain([0.0, 1.0])
                .c0(c0.iter().copied())
                .c1(c1.iter().copied())
                .n(1.0);
            parts.push((*b, id));
        }
        if let [(_, only)] = parts[..] {
            return only;
        }
        let id = alloc();
        let mut f = pdf.stitching_function(id);
        f.domain([0.0, 1.0]);
        f.functions(parts.iter().map(|(_, id)| *id));
        f.bounds(
            parts
                .iter()
                .take(parts.len().saturating_sub(1))
                .map(|(b, _)| *b),
        );
        f.encode(parts.iter().flat_map(|_| [0.0, 1.0]));
        id
    }
}

impl DrawingResources {
    pub(crate) fn new(flatten: bool) -> Self {
        Self {
            flatten,
            page: 0,
            paper: None,
            outer: Transform::IDENTITY,
            states: Vec::new(),
            patterns: Vec::new(),
            letters: Vec::new(),
            known_letters: HashMap::new(),
            pages: Vec::new(),
            flattened: 0,
            covered: None,
        }
    }

    /// The page opens with its behind-text objects.
    pub(crate) fn begin_page(&mut self, page: usize, paper: Option<[u8; 3]>) {
        self.page = page;
        self.paper = paper;
        self.covered = self.flatten.then(Vec::new);
    }

    /// From here on text may lie under what is painted.
    pub(crate) fn begin_text(&mut self) {
        self.covered = None;
    }

    /// `rect` (page space) has been painted over.
    pub(crate) fn cover(&mut self, rect: [f32; 4]) {
        match &mut self.covered {
            Some(c) if c.len() < MAX_COVERED => c.push(rect),
            _ => self.covered = None,
        }
    }

    fn is_covered(&self, [x0, y0, x1, y1]: [f32; 4]) -> bool {
        self.covered.as_ref().is_none_or(|c| {
            c.iter()
                .any(|r| r[0] < x1 && x0 < r[2] && r[1] < y1 && y0 < r[3])
        })
    }

    /// The colour the page is filled with first.
    pub(crate) fn paper(&self) -> Option<[u8; 3]> {
        self.paper
    }

    /// How many semi-transparent paints were made opaque over something.
    pub(crate) fn flattened(&self) -> usize {
        self.flattened
    }

    fn note(&mut self, used: Used) {
        if self.pages.len() <= self.page {
            self.pages.resize_with(self.page + 1, BTreeSet::new);
        }
        self.pages[self.page].insert(used);
    }

    fn state(&mut self, state: State) -> String {
        let i = match self.states.iter().position(|s| *s == state) {
            Some(i) => i,
            None => {
                self.states.push(state);
                self.states.len() - 1
            }
        };
        self.note(Used::State(i));
        format!("Gs{i}")
    }

    fn pattern(&mut self, g: Gradient) -> String {
        let i = match self.patterns.iter().position(|p| *p == g) {
            Some(i) => i,
            None => {
                self.patterns.push(g);
                self.patterns.len() - 1
            }
        };
        self.note(Used::Pattern(i));
        format!("Pt{i}")
    }

    /// The name on this page of the shape of a letter, in the colour the page
    /// paints it with. `None` for one without ink.
    pub(crate) fn letter(&mut self, key: &LetterKey, face: &LoadedFont) -> Option<String> {
        let i = match self.known_letters.get(key) {
            Some(known) => *known,
            None => {
                let outline = face.glyph_outline(key.1, LETTER_EM).unwrap_or_default();
                let i = (!outline.is_empty()).then_some(self.letters.len());
                self.letters.extend(i.map(|_| Letter {
                    outline,
                    bold: key.2,
                }));
                self.known_letters.insert(key.clone(), i);
                i
            }
        }?;
        self.note(Used::Letter(i));
        Some(format!("Lt{i}"))
    }

    /// Allocate and write every object, and answer the ids the pages name.
    pub(crate) fn write(&self, pdf: &mut Pdf, alloc: &mut dyn FnMut() -> Ref) -> WrittenResources {
        let mut out = WrittenResources {
            states: Vec::with_capacity(self.states.len()),
            patterns: Vec::with_capacity(self.patterns.len()),
            letters: Vec::with_capacity(self.letters.len()),
        };
        for state in &self.states {
            let id = alloc();
            out.states.push(id);
            match state {
                State::Alpha { fill, stroke } => {
                    pdf.ext_graphics(id)
                        .non_stroking_alpha(unit(*fill))
                        .stroking_alpha(unit(*stroke));
                }
                State::Mask { alpha, bbox } => {
                    let group = write_mask(pdf, alloc, alpha, *bbox);
                    let mut gs = pdf.ext_graphics(id);
                    gs.soft_mask().subtype(MaskType::Luminosity).group(group);
                }
            }
        }
        for g in &self.patterns {
            let id = alloc();
            out.patterns.push(id);
            let function = g.write_function(pdf, alloc);
            let mut p = pdf.shading_pattern(id);
            p.matrix(g.matrix.0);
            g.write_shading(p.function_shading(), function);
        }
        for letter in &self.letters {
            let id = alloc();
            out.letters.push(id);
            letter.write(pdf, id);
        }
        out
    }

    /// The letters page `page` shows as shapes, among its XObjects.
    pub(crate) fn letters_of(&self, page: usize, written: &WrittenResources) -> Vec<(String, Ref)> {
        let used = self.pages.get(page).into_iter().flatten();
        used.filter_map(|u| match *u {
            Used::Letter(i) => Some((format!("Lt{i}"), written.letters[i])),
            _ => None,
        })
        .collect()
    }

    /// Name what page `page` uses in its resource dictionary, but for
    /// [`Self::letters_of`].
    pub(crate) fn write_page(
        &self,
        page: usize,
        written: &WrittenResources,
        resources: &mut Resources<'_>,
    ) {
        let Some(used) = self.pages.get(page) else {
            return;
        };
        let mut states = Vec::new();
        let mut patterns = Vec::new();
        for u in used {
            match *u {
                Used::State(i) => states.push((format!("Gs{i}"), written.states[i])),
                Used::Pattern(i) => patterns.push((format!("Pt{i}"), written.patterns[i])),
                Used::Letter(_) => {}
            }
        }
        if !states.is_empty() {
            resources
                .ext_g_states()
                .pairs(states.iter().map(|(n, id)| (Name(n.as_bytes()), *id)));
        }
        if !patterns.is_empty() {
            resources
                .patterns()
                .pairs(patterns.iter().map(|(n, id)| (Name(n.as_bytes()), *id)));
        }
    }
}

/// The ids of [`DrawingResources`]' objects, in the order of its lists.
pub(crate) struct WrittenResources {
    states: Vec<Ref>,
    patterns: Vec<Ref>,
    letters: Vec<Ref>,
}

impl Letter {
    /// A form without a colour of its own.
    fn write(&self, pdf: &mut Pdf, id: Ref) {
        let mut content = Content::new();
        let (mut pen, mut start) = ([0.0_f32; 2], [0.0_f32; 2]);
        let mut sides = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut at = |p: [f32; 2]| {
            let [x, y] = p.map(|v| (v * 10.0).round() / 10.0);
            let [x0, y0, x1, y1] = sides;
            sides = [x0.min(x), y0.min(y), x1.max(x), y1.max(y)];
            [x, y]
        };
        for cmd in &self.outline {
            match *cmd {
                OutlineCmd::MoveTo(p) => {
                    let [x, y] = at(p);
                    content.move_to(x, y);
                    (pen, start) = (p, p);
                }
                OutlineCmd::LineTo(p) => {
                    let [x, y] = at(p);
                    content.line_to(x, y);
                    pen = p;
                }
                OutlineCmd::QuadTo(c, p) => {
                    /* PDF knows cubics only. */
                    let toward = |q: [f32; 2]| [0, 1].map(|i| q[i] + (c[i] - q[i]) * 2.0 / 3.0);
                    let [a, b, [x, y]] = [toward(pen), toward(p), p].map(&mut at);
                    content.cubic_to(a[0], a[1], b[0], b[1], x, y);
                    pen = p;
                }
                OutlineCmd::CurveTo(c, d, p) => {
                    let [a, b, [x, y]] = [c, d, p].map(&mut at);
                    content.cubic_to(a[0], a[1], b[0], b[1], x, y);
                    pen = p;
                }
                OutlineCmd::Close => {
                    content.close_path();
                    pen = start;
                }
            }
        }
        if self.bold {
            content.fill_nonzero_and_stroke();
        } else {
            content.fill_nonzero();
        }
        let z = crate::deflate(&content.finish());
        let mut form = pdf.form_xobject(id, &z);
        form.filter(Filter::FlateDecode);
        /* With room for the line that makes it bold. */
        let [x0, y0, x1, y1] = sides;
        let room = LETTER_EM / 10.0;
        form.bbox(Rect::new(x0 - room, y0 - room, x1 + room, y1 + room));
        form.resources();
    }
}

/// The transparency group of a soft mask: the gradient's alpha as grey, over
/// the path's box.
fn write_mask(
    pdf: &mut Pdf,
    alloc: &mut dyn FnMut() -> Ref,
    alpha: &Gradient,
    [x0, y0, x1, y1]: [f32; 4],
) -> Ref {
    let (group, shading) = (alloc(), alloc());
    let function = alpha.write_function(pdf, alloc);
    alpha.write_shading(pdf.function_shading(shading), function);
    let mut content = Content::new();
    content.transform(alpha.matrix.0);
    content.shading(Name(b"Sh"));
    let z = crate::deflate(&content.finish());
    let mut form = pdf.form_xobject(group, &z);
    form.filter(Filter::FlateDecode);
    form.bbox(Rect::new(x0, y0, x1, y1));
    form.group()
        .transparency()
        .isolated(true)
        .color_space()
        .device_gray();
    form.resources().shadings().pair(Name(b"Sh"), shading);
    form.finish();
    group
}

/// Page space (y up) from layout space (y down).
pub(crate) fn flip(page_h: f32) -> Transform {
    Transform([1.0, 0.0, 0.0, -1.0, 0.0, page_h])
}

/// Paint `drawing` with its top-left corner at the layout point `(x, y)`.
/// The caller has opened the figure or artifact it belongs to; nothing in
/// here marks content of its own.
pub(crate) fn emit_drawing(
    content: &mut Content,
    page_h: f32,
    drawing: &DrawingBox,
    x: f32,
    y: f32,
    res: &Res<'_>,
) {
    if !(x.is_finite() && y.is_finite()) {
        res.notes.borrow_mut().non_finite += drawing.items.len();
        return;
    }
    let at = Transform::translate(x, y);
    for item in &drawing.items {
        match item {
            DrawingItem::Path(p) => emit_path(content, page_h, p, at, res),
            DrawingItem::Image(im) => emit_drawing_image(content, page_h, im, at, res),
            DrawingItem::Text(t) => emit_drawing_text(content, page_h, t, at, res),
            DrawingItem::Clip([x0, y0, x1, y1]) => {
                content.save_state();
                clip_to(content, page_h, [x + x0, y + y0, x1 - x0, y1 - y0]);
            }
            DrawingItem::ClipPath(p) => {
                content.save_state();
                clip_inside(content, page_h, p, at);
            }
            DrawingItem::Unclip => {
                content.restore_state();
            }
            DrawingItem::Shadow(fills) => emit_shadow(content, page_h, fills, at, res),
            DrawingItem::Rule(rect, color) => {
                emit_path(content, page_h, &layout::rule_path(*rect, *color), at, res);
            }
        }
    }
}

/// Cut what follows to the layout rect `[x, top, w, h]`; the caller has saved
/// the graphics state.
fn clip_to(content: &mut Content, page_h: f32, [x, top, w, h]: [f32; 4]) {
    content.rect(x, page_h - (top + h), w, h);
    content.clip_nonzero();
    content.end_path();
}

/// Issue #942 — a shadow. Where nothing may be transparent each of its fills
/// has the colour they all have together there, on the paper; what is hardly to
/// be seen is left out, or it would hide the text beside the shape. For the
/// report they are one paint.
fn emit_shadow(
    content: &mut Content,
    page_h: f32,
    fills: &[std::sync::Arc<PathItem>],
    at: Transform,
    res: &Res<'_>,
) {
    const HARDLY: f32 = 0.05;
    if !res.drawings.borrow().flatten {
        for fill in fills {
            emit_path(content, page_h, fill, at, res);
        }
        return;
    }
    let mut light = 1.0;
    let mut hidden = None;
    for fill in fills {
        let mut whole = PathItem::clone(fill);
        let own = match &mut whole.stroke {
            Some(stroke) => Some(&mut stroke.paint),
            None => whole.fill.as_mut(),
        };
        if let Some(VectorPaint::Solid(color)) = own {
            light *= 1.0 - f32::from(color[3]) / 255.0;
            if light > 1.0 - HARDLY {
                continue;
            }
            color[3] = ((1.0 - light) * 255.0).round() as u8;
        }
        emit_path(content, page_h, &whole, at, res);
        let mut drawings = res.drawings.borrow_mut();
        drawings.flattened = *hidden.get_or_insert(drawings.flattened);
    }
}

/// Issue #869 — cut what follows to the inside of an outline; the caller has
/// saved the graphics state.
fn clip_inside(content: &mut Content, page_h: f32, item: &PathItem, at: Transform) {
    if item.path.is_empty() || !item.is_finite() {
        return;
    }
    let placed = item.transform.then(at).then(flip(page_h));
    trace(content, &item.path.transformed(placed));
    if item.even_odd {
        content.clip_even_odd();
    } else {
        content.clip_nonzero();
    }
    content.end_path();
}

/// Issue #1082 — [`emit_drawing`] for one that stands for a picture: in the
/// picture's frame `[x, top, w, h]`, turned, mirrored and cut like a bitmap.
pub(crate) fn emit_framed(
    content: &mut Content,
    page_h: f32,
    drawing: &DrawingBox,
    [x, top, w, h]: [f32; 4],
    framing: &engine::ImageFraming,
    res: &Res<'_>,
) {
    let size = layout::Size {
        width: w,
        height: h,
    };
    let Some([dx, dy, _, _]) = layout::whole_picture(size, &framing.crop) else {
        return;
    };
    let (at_x, at_y) = (x + dx, top + dy);
    if framing.is_identity() || ![x, top, w, h].iter().all(|v| v.is_finite()) {
        emit_drawing(content, page_h, drawing, at_x, at_y, res);
        return;
    }
    let before = res.drawings.borrow().outer;
    content.save_state();
    if !framing.is_upright() {
        let [a, b, c, d] = framing.matrix_y_down().map(|v| v as f32);
        let (cx, cy) = (x + w / 2.0, top + h / 2.0);
        let turned = flip(page_h)
            .then(Transform::translate(-cx, -cy))
            .then(Transform([a, b, c, d, cx, cy]))
            .then(flip(page_h));
        content.transform(turned.0);
        res.drawings.borrow_mut().outer = turned.then(before);
    }
    if !framing.crop.is_none() {
        clip_to(content, page_h, [x, top, w, h]);
    }
    emit_drawing(content, page_h, drawing, at_x, at_y, res);
    content.restore_state();
    res.drawings.borrow_mut().outer = before;
}

fn emit_path(content: &mut Content, page_h: f32, item: &PathItem, at: Transform, res: &Res<'_>) {
    let (fill, stroke) = (item.visible_fill(), item.visible_stroke());
    if item.path.is_empty() || (fill.is_none() && stroke.is_none()) {
        return;
    }
    if !item.is_finite() {
        res.notes.borrow_mut().non_finite += 1;
        return;
    }
    let placed = item.transform.then(at).then(flip(page_h));
    let cover = || {
        let mut drawings = res.drawings.borrow_mut();
        if let Some(b) = item.own_bounds() {
            let on_page = placed.then(drawings.outer);
            drawings.cover(on_page.map_rect(b));
        }
    };
    content.save_state();
    content.transform(placed.0);
    let opaque = |p: &VectorPaint| match p.stops() {
        Some(stops) => stops.iter().all(|s| s.color[3] == 255),
        None => p.as_solid().is_some_and(|c| c[3] == 255),
    };
    match (fill, stroke) {
        /* One path, both paints: what most shapes are. */
        (Some(f), Some(s)) if opaque(f) && opaque(&s.paint) => {
            set_paint(content, f, false, item, placed, res);
            set_paint(content, &s.paint, true, item, placed, res);
            set_pen(content, item, s);
            trace(content, &item.path);
            if item.even_odd {
                content.fill_even_odd_and_stroke();
            } else {
                content.fill_nonzero_and_stroke();
            }
        }
        (fill, stroke) => {
            if let Some(f) = fill {
                content.save_state();
                set_paint(content, f, false, item, placed, res);
                trace(content, &item.path);
                if item.even_odd {
                    content.fill_even_odd();
                } else {
                    content.fill_nonzero();
                }
                content.restore_state();
                cover();
            }
            if let Some(s) = stroke {
                set_paint(content, &s.paint, true, item, placed, res);
                set_pen(content, item, s);
                trace(content, &item.path);
                content.stroke();
            }
        }
    }
    content.restore_state();
    cover();
}

/// Issue #1060 — a `<w:shd>` over `area` (layout space): its colour, and the
/// lines of its pattern, as `render::scene` paints them.
pub(crate) fn emit_shade(
    content: &mut Content,
    page_h: f32,
    area: [f32; 4],
    shade: engine::Shade,
    units: layout::BorderUnits<'_>,
) {
    let color = |content: &mut Content, [r, g, b, _]: [u8; 4]| {
        let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
        content.set_fill_rgb(r, g, b);
    };
    let fill = layout::shade_fill(area.map(f64::from), shade, units);
    let [x0, y0, x1, y1] = area;
    color(content, fill.rgba);
    content.rect(x0, page_h - y1, x1 - x0, y1 - y0);
    content.fill_nonzero();
    if let Some(lines) = fill.lines
        && let Some(ink) = lines.fill.as_ref().and_then(|f| f.as_solid())
    {
        content.save_state();
        content.transform(flip(page_h).0);
        color(content, ink);
        trace(content, &lines.path);
        content.fill_nonzero();
        content.restore_state();
    }
}

/// Issue #1342 — a line or a shape at letters, placed on the page already and
/// opaque.
pub(crate) fn emit_line_art(content: &mut Content, page_h: f32, item: &PathItem) {
    if !item.is_finite() {
        return;
    }
    let solid = |p: &VectorPaint| p.as_solid().map(|c| c.map(|v| f32::from(v) / 255.0));
    content.save_state();
    content.transform(flip(page_h).0);
    if let Some([r, g, b, _]) = item.visible_fill().and_then(solid) {
        content.set_fill_rgb(r, g, b);
        trace(content, &item.path);
        content.fill_nonzero();
    }
    if let Some(s) = item.visible_stroke()
        && let Some([r, g, b, _]) = solid(&s.paint)
    {
        content.set_stroke_rgb(r, g, b);
        set_pen(content, item, s);
        trace(content, &item.path);
        content.stroke();
    }
    content.restore_state();
}

fn trace(content: &mut Content, path: &VectorPath) {
    let mut pen = Point::default();
    let mut start = pen;
    for seg in path.segs() {
        match *seg {
            PathSeg::MoveTo(p) => {
                content.move_to(p.x, p.y);
                (pen, start) = (p, p);
            }
            PathSeg::LineTo(p) => {
                content.line_to(p.x, p.y);
                pen = p;
            }
            PathSeg::QuadTo(c, p) => {
                /* PDF knows cubics only. */
                let toward =
                    |q: Point| (q.x + (c.x - q.x) * 2.0 / 3.0, q.y + (c.y - q.y) * 2.0 / 3.0);
                let ((ax, ay), (bx, by)) = (toward(pen), toward(p));
                content.cubic_to(ax, ay, bx, by, p.x, p.y);
                pen = p;
            }
            PathSeg::CubicTo(a, b, p) => {
                content.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y);
                pen = p;
            }
            PathSeg::Close => {
                content.close_path();
                pen = start;
            }
        }
    }
}

fn set_pen(content: &mut Content, item: &PathItem, s: &VectorStroke) {
    content.set_line_width(s.width);
    match s.cap {
        LineCap::Butt => {}
        LineCap::Round => {
            content.set_line_cap(LineCapStyle::RoundCap);
        }
        LineCap::Square => {
            content.set_line_cap(LineCapStyle::ProjectingSquareCap);
        }
    }
    match s.join {
        LineJoin::Miter => {
            /* PDF refuses a limit under 1, which is a bevel anyway. */
            content.set_miter_limit(s.miter_limit.max(1.0));
        }
        LineJoin::Round => {
            content.set_line_join(LineJoinStyle::RoundJoin);
        }
        LineJoin::Bevel => {
            content.set_line_join(LineJoinStyle::BevelJoin);
        }
    }
    let dash = item.dash_pattern();
    if !dash.is_empty() {
        content.set_dash_pattern(dash.iter().copied(), 0.0);
    }
}

/// Select `paint` for fills (or lines), its alpha included.
fn set_paint(
    content: &mut Content,
    paint: &VectorPaint,
    stroke: bool,
    item: &PathItem,
    placed: Transform,
    res: &Res<'_>,
) {
    let mut drawings = res.drawings.borrow_mut();
    let flatten = drawings.flatten;
    let paper = drawings.paper;
    let color = |c: [u8; 4]| rgb(if flatten { on_paper(c, paper) } else { c });
    let alphas: Vec<u8> = match (paint.as_solid(), paint.stops()) {
        (Some(c), _) => vec![c[3]],
        (None, Some(stops)) => stops.iter().map(|s| s.color[3]).collect(),
        (None, None) => Vec::new(),
    };
    let first = alphas.first().copied().unwrap_or(255);
    let uniform = alphas.iter().all(|a| *a == first);
    let on_page = placed.then(drawings.outer);
    if uniform && first == 255 {
        /* Opaque. */
    } else if flatten {
        let hides = item
            .own_bounds()
            .is_some_and(|b| drawings.is_covered(on_page.map_rect(b)));
        drawings.flattened += usize::from(hides);
    } else if uniform {
        let state = State::Alpha {
            fill: first,
            stroke: first,
        };
        let name = drawings.state(state);
        content.set_parameters(Name(name.as_bytes()));
    } else if let Some(alpha) = Gradient::new(paint, Transform::IDENTITY, |c| vec![unit(c[3])]) {
        let bbox = item.own_bounds().unwrap_or_default();
        let name = drawings.state(State::Mask { alpha, bbox });
        content.set_parameters(Name(name.as_bytes()));
    }
    if let Some(c) = paint.as_solid() {
        let [r, g, b] = color(c);
        if stroke {
            content.set_stroke_rgb(r, g, b);
        } else {
            content.set_fill_rgb(r, g, b);
        }
        return;
    }
    let Some(g) = Gradient::new(paint, on_page, |c| color(c).to_vec()) else {
        return;
    };
    let name = drawings.pattern(g);
    if stroke {
        content.set_stroke_color_space(pdf_writer::types::ColorSpaceOperand::Pattern);
        content.set_stroke_pattern(None, Name(name.as_bytes()));
    } else {
        content.set_fill_color_space(pdf_writer::types::ColorSpaceOperand::Pattern);
        content.set_fill_pattern(None, Name(name.as_bytes()));
    }
}

/// A picture of the drawing, wherever its transform puts it.
fn emit_drawing_image(
    content: &mut Content,
    page_h: f32,
    im: &DrawingImage,
    at: Transform,
    res: &Res<'_>,
) {
    let key = crate::image_key(&im.media_key, im.washout);
    let Some(name) = res.images.get(key.as_ref()) else {
        return;
    };
    let [x0, y0, x1, y1] = im.rect;
    /* The image's unit square stands on its bottom edge. */
    let unit_square = Transform([x1 - x0, 0.0, 0.0, -(y1 - y0), x0, y1]);
    let placed = unit_square.then(im.transform).then(at).then(flip(page_h));
    if !placed.is_finite() || x1 <= x0 || y1 <= y0 {
        return;
    }
    content.save_state();
    content.transform(placed.0);
    crate::show_cropped(content, name, &im.crop);
    content.restore_state();
    let mut drawings = res.drawings.borrow_mut();
    let on_page = placed.then(drawings.outer);
    drawings.cover(on_page.map_rect([0.0, 0.0, 1.0, 1.0]));
}

/// Laid-out text of the drawing: a label, a grouped shape's text. It reads
/// as part of the figure, so no structure of its own; its glyphs map to the
/// drawing's own source text.
fn emit_drawing_text(
    content: &mut Content,
    page_h: f32,
    t: &DrawingText,
    at: Transform,
    res: &Res<'_>,
) {
    let placed = t.transform.then(at);
    if !placed.is_finite() {
        res.notes.borrow_mut().non_finite += 1;
        return;
    }
    res.drawings.borrow_mut().begin_text();
    let texts: Vec<&str> = t.texts.iter().map(String::as_str).collect();
    let inner = Res {
        sem: None,
        para_texts: &texts,
        ..*res
    };
    if let Some((x, y)) = placed.as_translation() {
        crate::emit_band_blocks(content, page_h, x, y, &t.blocks, &inner);
        return;
    }
    /* The emitters write page coordinates: turn those. */
    let turned = flip(page_h).then(placed).then(flip(page_h));
    let before = res.drawings.borrow().outer;
    res.drawings.borrow_mut().outer = turned.then(before);
    content.save_state();
    content.transform(turned.0);
    crate::emit_band_blocks(content, page_h, 0.0, 0.0, &t.blocks, &inner);
    content.restore_state();
    res.drawings.borrow_mut().outer = before;
}
