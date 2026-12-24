//! Issue #856 — a drawing of the model (`engine::drawing`) laid out: its
//! shapes lowered to paths (`layout::shape`), the text of grouped shapes set
//! by the story pipeline, a horizontal line fitted to its line of text, and
//! the labelled box that stands in for what the reader does not understand.
//!
//! It runs while the host paragraph is laid out, so the result lives in the
//! paragraph cache; the paragraph's key hashes the drawing
//! (`paragraph_cache_key::hash_inline_object`) and what its text depends on.

use crate::{
    FontStack, LayoutCache, RenderConfig, StyleContext, layout_story_blocks_cut,
    stamp_block_texts, walk_block_texts,
};
use engine::drawing::{
    Drawing, FULL_SCALE, HorizontalRule, RuleAlign, RuleWidth, Shape, ShapeFill, ShapeFrame,
    ShapeLine, ShapeText, UnsupportedDrawing,
};
use layout::shape::{ShapePaint, TextPlace, fitted, paint_shape};
use layout::{DrawingBox, DrawingItem, DrawingText, Size};
use std::hash::{Hash, Hasher};

/// What a drawing is laid out with.
pub(crate) struct ShapeContext<'a> {
    pub fonts: &'a FontStack,
    pub cfg: &'a RenderConfig,
    pub scale: f32,
    pub sctx: StyleContext<'a>,
    /// The text width of the paragraph: how wide a horizontal line is.
    pub line_width: f32,
}

impl ShapeContext<'_> {
    /// Layout px to the EMU.
    fn px(&self) -> f64 {
        f64::from(self.scale) / engine::EMU_PER_PT as f64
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
        let mut out = DrawingBox {
            size: size(width_emu, height_emu),
            items: Vec::new(),
            key: 0,
        };
        if let Some(rule) = drawing.rule {
            self.line_width.to_bits().hash(&mut h);
            out.size.width = self.line_width.max(0.0);
            self.rule(&rule, drawing, height_emu, &mut out.items);
        } else if let Some(what) = drawing.unsupported {
            self.placeholder(what, width_emu, height_emu, &mut out.items);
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
        items.extend(paths);
        if let Some(t) = shape.text.as_deref() {
            items.extend(
                self.text(t, text, shape.text_color)
                    .map(DrawingItem::Text),
            );
        }
    }

    /// The text of a shape in its place.
    fn text(
        &self,
        text: &ShapeText,
        place: TextPlace,
        color: Option<[u8; 4]>,
    ) -> Option<DrawingText> {
        let ShapeText {
            story,
            frame: _,
            turn: _,
        } = text;
        let px = |emu: i64| (emu as f64 * self.px()) as f32;
        let (left, top) = (px(story.inset_left_emu), px(story.inset_top_emu));
        let width = place.size.width - left - px(story.inset_right_emu);
        let height = place.size.height - top - px(story.inset_bottom_emu);
        let defaults = text_defaults(self.sctx, color);
        let sctx = StyleContext {
            run_defaults: defaults.as_ref().unwrap_or(self.sctx.run_defaults),
            ..self.sctx
        };
        let mut blocks = layout_story_blocks_cut(
            &story.body,
            width.max(1.0),
            self.fonts,
            self.cfg,
            self.scale,
            sctx,
            &mut LayoutCache::new(),
            None,
            &layout::WrapPlan::new(),
        );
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
        stamp_block_texts(&mut blocks, 0);
        (!blocks.is_empty()).then_some(DrawingText {
            blocks,
            texts,
            transform: place.transform,
        })
    }

    /// Word's horizontal line: the bar inside the full width its glyph takes.
    fn rule(
        &self,
        rule: &HorizontalRule,
        drawing: &Drawing,
        height_emu: i64,
        items: &mut Vec<DrawingItem>,
    ) {
        let whole = (f64::from(self.line_width.max(0.0)) / self.px()) as i64;
        let width = match rule.width {
            RuleWidth::Emu(w) => w.min(whole),
            RuleWidth::Share(s) => (whole as f64 * s as f64 / FULL_SCALE as f64) as i64,
        };
        let x = match rule.align {
            RuleAlign::Left => 0,
            RuleAlign::Center => (whole - width) / 2,
            RuleAlign::Right => whole - width,
        };
        for shape in &drawing.shapes {
            let frame = ShapeFrame {
                x_emu: x,
                y_emu: 0,
                width_emu: width,
                height_emu,
                ..Default::default()
            };
            self.shape(
                &Shape {
                    frame,
                    ..shape.clone()
                },
                items,
            );
        }
    }

    /// A light box that says what stands here.
    fn placeholder(
        &self,
        what: UnsupportedDrawing,
        width_emu: i64,
        height_emu: i64,
        items: &mut Vec<DrawingItem>,
    ) {
        let label = what.label();
        let mut story = engine::TextBoxStory {
            v_align: engine::TextBoxVAlign::Center,
            ..Default::default()
        };
        let mut line = engine::Paragraph {
            text: label.into(),
            spans: vec![engine::StyleRun {
                start: 0,
                end: label.len() as u32,
                style: engine::SpanStyle {
                    font_size: Some(9.0),
                    color: Some([0x60, 0x60, 0x60, 255]),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        line.props.alignment = Some(engine::Alignment::Center);
        story.body = vec![engine::Block::Paragraph(line)];
        self.shape(
            &Shape {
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
                /* A label needs room for itself. */
                text: (width_emu >= 635_000 && height_emu >= 190_500).then(|| {
                    Box::new(ShapeText {
                        story,
                        ..Default::default()
                    })
                }),
                ..Default::default()
            },
            items,
        );
    }
}

/// Issue #856 — the text of a text box inside the rectangle its shape's
/// outline leaves for it; the shape itself is the box's drawing.
pub(crate) fn fit_text_box(
    glyph: &mut layout::TextBoxGlyph,
    shape: &Shape,
    width_emu: i64,
    height_emu: i64,
    scale: f32,
) {
    let frame = ShapeFrame {
        x_emu: 0,
        y_emu: 0,
        width_emu,
        height_emu,
        ..shape.frame
    };
    let px = f64::from(scale) / engine::EMU_PER_PT as f64;
    let [l, t, r, b] = paint_shape(
        &Shape {
            frame,
            ..shape.clone()
        },
        px,
    )
    .text_rect;
    let (w, h) = ((width_emu as f64 * px) as f32, (height_emu as f64 * px) as f32);
    for (inset, by) in glyph.insets.iter_mut().zip([l, t, w - r, h - b]) {
        *inset += by.max(0.0);
    }
    glyph.fill = None;
    glyph.outline = None;
    glyph.text_color = shape.text_color;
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
