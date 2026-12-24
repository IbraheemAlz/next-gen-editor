//! Issue #856 — a drawing of the model (`engine::drawing`) laid out: its
//! shapes lowered to paths (`layout::shape`), the text of grouped shapes set
//! by the story pipeline, and the labelled box that stands in for what the
//! reader does not understand.
//!
//! It runs while the host paragraph is laid out, so the result lives in the
//! paragraph cache; the paragraph's key hashes the drawing
//! (`paragraph_cache_key::hash_inline_object`) and what its text depends on.

use crate::field_layout::LiveStory;
use crate::{
    FontStack, LayoutCache, RenderConfig, StyleContext, layout_story_blocks_cut, walk_block_texts,
};
use engine::drawing::{Drawing, Shape, ShapeFill, ShapeFrame, ShapeLine, ShapeText};
use layout::shape::{ShapePaint, TextPlace, fitted, paint_shape};
use layout::{DrawingBox, DrawingItem, DrawingText, Size};
use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// What a drawing is laid out with.
pub(crate) struct ShapeContext<'a> {
    pub fonts: &'a FontStack,
    pub cfg: &'a RenderConfig,
    pub scale: f32,
    pub sctx: StyleContext<'a>,
    /// Issue #1006 — what the fields in its texts say on a page; `None`
    /// shows the stored results.
    pub fields: Option<&'a engine::FieldEnv>,
}

impl ShapeContext<'_> {
    /// Layout px to the EMU.
    pub fn px(&self) -> f64 {
        f64::from(self.scale) / engine::EMU_PER_PT as f64
    }

    /// A size in layout px in EMU.
    pub fn emu(&self, size: Size) -> (i64, i64) {
        let emu = |px: f32| (f64::from(px) / self.px()).round() as i64;
        (emu(size.width), emu(size.height))
    }

    /// `drawing` for an object of `width_emu` x `height_emu`.
    pub fn drawing(&self, drawing: &Drawing, width_emu: i64, height_emu: i64) -> DrawingBox {
        let px = self.px();
        let size = |w: i64, h: i64| Size {
            width: (w as f64 * px) as f32,
            height: (h as f64 * px) as f32,
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (drawing, width_emu, height_emu, self.scale.to_bits()).hash(&mut h);
        if let Some(fields) = self.fields {
            format!("{fields:?}").hash(&mut h);
        }
        let mut out = DrawingBox {
            size: size(width_emu, height_emu),
            items: Vec::new(),
            key: 0,
            live: None,
        };
        if let Some(what) = drawing.unsupported {
            let label = drawing.label().unwrap_or_default();
            let labels = [label.as_str(), what.label()];
            self.placeholder(&labels, (width_emu, height_emu), &mut out.items);
        } else {
            for shape in fitted(drawing, width_emu, height_emu).iter() {
                self.shape(shape, &mut out.items);
            }
        }
        out.key = h.finish();
        out
    }

    fn shape(&self, shape: &Shape, items: &mut Vec<DrawingItem>) {
        let ShapePaint {
            items: paths, text, ..
        } = paint_shape(shape, self.px());
        for item in paths {
            match &item {
                DrawingItem::Image(im) if let Some(drawn) = self.grouped_picture(im) => {
                    items.extend(drawn);
                }
                _ => items.push(item),
            }
        }
        if let Some(t) = shape.text.as_deref() {
            items.extend(self.text(t, text, shape).map(DrawingItem::Text));
        }
    }

    /// The text of a shape in its place.
    fn text(&self, text: &ShapeText, place: TextPlace, shape: &Shape) -> Option<DrawingText> {
        let ShapeText {
            story,
            frame: _,
            turn: _,
        } = text;
        let px = |emu: i64| (emu as f64 * self.px()) as f32;
        let (left, top) = (px(story.inset_left_emu), px(story.inset_top_emu));
        let width = place.size.width - left - px(story.inset_right_emu);
        let height = place.size.height - top - px(story.inset_bottom_emu);
        let defaults = text_defaults(self.sctx, shape.text_color);
        let sctx = StyleContext {
            run_defaults: defaults.as_ref().unwrap_or(self.sctx.run_defaults),
            ..self.sctx.on(shape.ground())
        };
        let live = LiveStory::of(&story.body, sctx, self.fields);
        let mut blocks = layout_story_blocks_cut(
            live.blocks(),
            width.max(1.0),
            self.fonts,
            self.cfg,
            self.scale,
            sctx,
            &mut LayoutCache::new(),
            &layout::WrapPlan::new(),
        );
        live.address_stored(&mut blocks, &mut []);
        let used = blocks
            .iter()
            .map(|b| b.origin().y + b.size().height)
            .fold(0.0_f32, f32::max);
        /* Centred or bottom text may stand out of its shape at both sides,
        as in Word. */
        let down = match story.v_align {
            engine::TextBoxVAlign::Top => 0.0,
            engine::TextBoxVAlign::Center => (height - used) / 2.0,
            engine::TextBoxVAlign::Bottom => height - used,
        };
        for b in &mut blocks {
            let mut o = b.origin();
            o.x += left;
            o.y += top + down;
            b.set_origin(o);
        }
        let mut texts = Vec::new();
        for b in &story.body {
            walk_block_texts(b, &mut texts);
        }
        let texts: Vec<String> = texts.into_iter().map(str::to_string).collect();
        crate::pdf_semantics::number_blocks(&mut blocks, &story.body, &mut 0);
        (!blocks.is_empty()).then_some(DrawingText {
            blocks,
            texts,
            transform: place.transform,
        })
    }

    /// A light box that says what stands here: the first of `labels` it has the
    /// room for (the long one can name a file, issue #225).
    pub fn placeholder(
        &self,
        labels: &[&str],
        (width_emu, height_emu): (i64, i64),
        items: &mut Vec<DrawingItem>,
    ) {
        let mut shape = Shape {
            frame: ShapeFrame {
                width_emu,
                height_emu,
                ..Default::default()
            },
            fill: ShapeFill::Solid([0xF7, 0xF7, 0xF7, 255]),
            line: Some(ShapeLine {
                width_emu: 6_350,
                paint: ShapeFill::Solid([0xBF, 0xBF, 0xBF, 255]),
                ..Default::default()
            }),
            ..Default::default()
        };
        if width_emu >= 635_000 && height_emu >= 190_500 {
            let mut labels = labels.iter().copied().map(placeholder_text);
            shape.text = labels.find(|l| self.fits(l, &shape)).map(Box::new);
        }
        self.shape(&shape, items);
    }

    /// Whether `text` is no taller than `shape`.
    fn fits(&self, text: &ShapeText, shape: &Shape) -> bool {
        let place = paint_shape(shape, self.px()).text;
        let room = place.size.height;
        let set = self.text(text, place, shape);
        set.is_none_or(|t| t.blocks.iter().map(|b| b.size().height).sum::<f32>() <= room)
    }
}

/// A label in the middle of its box, small and grey, its last line as high as
/// the others.
fn placeholder_text(label: &str) -> ShapeText {
    let style = engine::SpanStyle {
        font_size: Some(9.0),
        color: Some([0x60, 0x60, 0x60, 255]),
        ..Default::default()
    }
    .with_cs_twins();
    let mut line = engine::Paragraph {
        text: label.into(),
        mark_style: Some(Box::new(style.clone())),
        spans: vec![engine::StyleRun {
            start: 0,
            end: label.len() as u32,
            style,
        }],
        ..Default::default()
    };
    line.props.alignment = Some(engine::Alignment::Center);
    ShapeText {
        story: engine::TextBoxStory {
            v_align: engine::TextBoxVAlign::Center,
            body: vec![engine::Block::Paragraph(line.with_typed_marks())],
            ..Default::default()
        },
        ..Default::default()
    }
}

/// What `drawing` is laid out from, where a text in it has fields.
pub(crate) fn live(
    drawing: &Arc<Drawing>,
    width_emu: i64,
    height_emu: i64,
) -> Option<layout::LiveDrawing> {
    let mut fields = false;
    for story in drawing.stories() {
        engine::for_each_paragraph_nested(&story.body, &mut |_, p| fields |= !p.fields.is_empty());
    }
    fields.then(|| layout::LiveDrawing {
        drawing: Arc::clone(drawing),
        width_emu,
        height_emu,
    })
}

/// Issue #1006 — let the drawings of `page` say the values `shapes` knows of
/// it: in the text and beside it and in text boxes; those of a header or a
/// footer what `of_bands` knows (issue #1317).
pub(crate) fn show_values(
    page: &mut layout::PageBox,
    shapes: &ShapeContext<'_>,
    of_bands: &ShapeContext<'_>,
) {
    fn beside(float: &mut layout::FloatBox, shapes: &ShapeContext<'_>) {
        if let Some(drawing) = &mut float.drawing {
            again(drawing, shapes);
        }
        if let Some(frame) = float.text_box.as_deref_mut() {
            let mut text = |p: &mut layout::ParagraphBox| in_text(p, shapes);
            layout::boxes::for_each_paragraph_in_blocks_mut(&mut frame.blocks, &mut text);
            for inner in &mut frame.floats {
                beside(inner, shapes);
            }
        }
    }
    let mut text = |p: &mut layout::ParagraphBox| in_text(p, shapes);
    layout::boxes::for_each_paragraph_in_blocks_mut(&mut page.blocks, &mut text);
    for notes in [&mut page.footnotes, &mut page.endnotes] {
        notes.for_each_paragraph_mut(&mut text);
    }
    for band in [&mut page.header, &mut page.footer].into_iter().flatten() {
        show_values_in_band(band, of_bands);
    }
    for float in &mut page.floats {
        let shapes = match float.anchor {
            layout::FloatAnchorRef::Body { .. } => shapes,
            _ => of_bands,
        };
        beside(float, shapes);
    }
}

/// [`show_values`] of a header or a footer alone: of what stands in its text.
pub(crate) fn show_values_in_band(band: &mut layout::HeaderFooterBox, shapes: &ShapeContext<'_>) {
    band.for_each_paragraph_mut(&mut |p| in_text(p, shapes));
}

fn in_text(p: &mut layout::ParagraphBox, shapes: &ShapeContext<'_>) {
    let runs = p.lines.iter_mut().flat_map(|line| &mut line.runs);
    for glyph in runs.flat_map(|run| &mut run.glyphs) {
        if let Some(layout::InlinePicture::Drawing(drawing)) = &mut glyph.inline_picture {
            again(drawing, shapes);
        }
    }
}

fn again(drawing: &mut Arc<DrawingBox>, shapes: &ShapeContext<'_>) {
    if let Some(live) = drawing.live.clone() {
        let (width, height) = (live.width_emu, live.height_emu);
        let mut drawn = shapes.drawing(&live.drawing, width, height);
        drawn.live = Some(live);
        *drawing = Arc::new(drawn);
    }
}

/// The drawing of an object as it is shown. The story of a text box is laid
/// out, clicked and typed into upright (issue #166): with text in it the
/// shape around it stands upright too, or the text would be outside.
pub(crate) fn shown<'a>(drawing: &'a Drawing, kind: &engine::InlineKind) -> Cow<'a, Drawing> {
    let engine::InlineKind::TextBox { story, .. } = kind else {
        return Cow::Borrowed(drawing);
    };
    let blank = |b: &engine::Block| match b {
        engine::Block::Paragraph(p) => p.text.trim().is_empty(),
        engine::Block::Table(_) => false,
    };
    let turned = |s: &Shape| s.own_story && s.frame.rotation != 0;
    if story.body.iter().all(blank) || !drawing.shapes.iter().any(turned) {
        return Cow::Borrowed(drawing);
    }
    let mut upright = drawing.clone();
    for s in upright.shapes.iter_mut().filter(|s| turned(s)) {
        s.frame.rotation = 0;
    }
    Cow::Owned(upright)
}

/// Issue #856 — the text of a text box inside the rectangle its shape's
/// outline leaves for it; the shape itself is painted by the box's drawing,
/// of which it may be one of several.
pub(crate) fn fit_text_box(
    glyph: &mut layout::TextBoxGlyph,
    drawing: &Drawing,
    width_emu: i64,
    height_emu: i64,
    scale: f32,
) {
    glyph.fill = None;
    glyph.outline = None;
    let shapes = fitted(drawing, width_emu, height_emu);
    let Some(shape) = shapes.iter().find(|s| s.own_story) else {
        return;
    };
    let taken = text_insets(shape, width_emu, height_emu, scale);
    for (inset, by) in glyph.insets.iter_mut().zip(taken) {
        *inset += by;
    }
    glyph.text_color = shape.text_color;
    glyph.ground = shape.ground();
}

/// What the outline of `shape` takes of an object of `width_emu` x
/// `height_emu` beside the shape's text: left, top, right, bottom in px.
fn text_insets(shape: &Shape, width_emu: i64, height_emu: i64, scale: f32) -> [f32; 4] {
    let px = f64::from(scale) / engine::EMU_PER_PT as f64;
    let [l, t, r, b] = paint_shape(shape, px).text_rect;
    let (w, h) = (
        (width_emu as f64 * px) as f32,
        (height_emu as f64 * px) as f32,
    );
    [l, t, w - r, h - b].map(|by| by.max(0.0))
}

/// [`text_insets`] of the shape whose text is the text box's story.
pub(crate) fn own_text_insets(
    drawing: &Drawing,
    width_emu: i64,
    height_emu: i64,
    scale: f32,
) -> [f32; 4] {
    let shapes = fitted(drawing, width_emu, height_emu);
    let own = shapes.iter().find(|s| s.own_story);
    own.map_or([0.0; 4], |s| text_insets(s, width_emu, height_emu, scale))
}

/// The document's run defaults with the colour a shape's style gives its
/// text; `None` when it gives none.
pub(crate) fn text_defaults(
    sctx: StyleContext,
    color: Option<[u8; 4]>,
) -> Option<engine::SpanStyle> {
    color.map(|c| engine::SpanStyle {
        color: Some(c),
        ..sctx.run_defaults.clone()
    })
}
