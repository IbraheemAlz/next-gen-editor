//! Issue #163 - how high a text box is that fits its text (Word's "Resize
//! shape to fit text", [`engine::InlineObject::fits_its_text`]).
//!
//! It is measured where the paragraph the box hangs on is laid out
//! ([`height_emu`], asked by `build_inline_object_infos`), so the text around
//! the box, its frame, the painters and the handles read ONE height, in the
//! body as in a cell, a header, a note or another box. The layout caches ask
//! for the same height ([`keyed`]): what a box takes from the styles, the
//! theme or the fonts is in its height, never in a list of its own.
//!
//! No command writes the height, or its effect would depend on a layout. A
//! save does ([`Engine::with_fitted_boxes`]).

use super::*;
use engine::MAX_DRAWING_EMU;

/// Word gives a box a height in whole twips.
const EMU_PER_TWIP: i64 = engine::EMU_PER_PT / 20;

/// The text rectangle of a shape that is no rectangle depends on the shape's
/// height (an ellipse leaves its text 71 % of it), so the two are found
/// together. A rectangle takes two passes and any other outline three or four;
/// more only where the height changes the width, and with it the lines.
const PASSES: usize = 12;

/// What the measured paragraphs may take before they are dropped.
const MEASURED_BYTES: u64 = 4 << 20;

/// The faces the paragraphs were measured with, and the paragraphs.
type Measured = Option<(u64, LayoutCache)>;

thread_local! {
    /// The paragraphs measured last, for each level of boxes inside boxes: a
    /// paragraph is measured on every pass that places it. Keyed by content,
    /// like every layout cache.
    static MEASURED: RefCell<[Measured; MAX_TEXT_BOX_LAYOUT_DEPTH as usize]> =
        const { RefCell::new([None, None]) };
}

#[cfg(test)]
pub(crate) fn forget_measured() {
    MEASURED.with_borrow_mut(|m| *m = [None, None]);
}

/// The height of `io`, anchored in a paragraph of `sctx`, by the text in it.
/// `None` for any other object: its height is its own.
///
/// A box nobody changed here has the height Word gave it; it is only made
/// higher, when the faces here need more room than Word's did. One that was
/// changed is exactly as high as its text, so it shrinks with it too.
pub(crate) fn height_emu(
    io: &engine::InlineObject,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
) -> Option<i64> {
    let engine::InlineKind::TextBox {
        width_emu,
        height_emu,
        story,
    } = &io.kind
    else {
        return None;
    };
    if !io.fits_its_text() || sctx.boxes >= MAX_TEXT_BOX_LAYOUT_DEPTH || scale <= 0.0 {
        return None;
    }
    let px = |emu: i64| engine::emu_to_pt(emu) * scale;
    let drawing = io.drawing.as_deref();
    /* Word's gallery box is 110.6 pt high for six lines of Calibri 11 at 1.15
    (92.65 pt), 10 pt behind them, insets of 7.2 pt and a line of 0.75 pt. */
    let line = match drawing {
        Some(d) => d
            .shapes
            .iter()
            .find_map(|s| s.line.as_ref()?.width_emu.into()),
        None => story.outline.map(|o| o.width_emu),
    };
    let line = px(line.unwrap_or(0));
    let least = if story.dirty { 1 } else { *height_emu };
    let mut height = *height_emu;
    let mut flowed: Option<(f32, f32)> = None;
    let mut last: Option<(f64, f64)> = None;
    for _ in 0..PASSES {
        let mut insets = [
            story.inset_left_emu,
            story.inset_top_emu,
            story.inset_right_emu,
            story.inset_bottom_emu,
        ]
        .map(px);
        if let Some(d) = drawing {
            let taken = shape_layout::own_text_insets(d, *width_emu, height, scale);
            insets.iter_mut().zip(taken).for_each(|(i, by)| *i += by);
        }
        let [l, t, r, b] = insets;
        let size = layout::Size {
            width: (px(*width_emu) - l - r).max(1.0),
            height: (px(height) - t - b).max(0.0),
        };
        let text = match flowed {
            Some((width, text)) if width == size.width => text,
            _ => text_height(story, size, fonts, cfg, scale, sctx),
        };
        flowed = Some((size.width, text));
        let given = height as f64 / EMU_PER_TWIP as f64;
        let needed = f64::from(text + t + b + line) / f64::from(scale) * 20.0;
        /* What the outline takes of each further twip. */
        let share = last.map_or(0.0, |(g, n)| ((needed - n) / (given - g)).clamp(0.0, 0.9));
        last = Some((given, needed));
        let twips = (needed - share * given) / (1.0 - share);
        let next = (twips.round() as i64 * EMU_PER_TWIP).clamp(least, MAX_DRAWING_EMU.max(least));
        if next == height {
            break;
        }
        height = next;
    }
    Some(height)
}

/// The height in EMU of a fitted box laid out `px` high.
pub(crate) fn shown_height_emu(px: f32, scale: f32) -> i64 {
    let twips = px / scale.max(f32::MIN_POSITIVE) * 20.0;
    twips.round() as i64 * EMU_PER_TWIP
}

/// How high `story` stands in a rectangle of `size`, the space after its last
/// paragraph included.
fn text_height(
    story: &engine::TextBoxStory,
    size: layout::Size,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
) -> f32 {
    let level = sctx.boxes as usize;
    let faces = fonts.fingerprint();
    let mut cache = MEASURED
        .with_borrow_mut(|m| m.get_mut(level).and_then(Option::take))
        .filter(|(with, _)| *with == faces)
        .map_or_else(LayoutCache::new, |(_, cache)| cache);
    let ctx = TextBoxLayoutCtx {
        fonts,
        cfg,
        scale,
        sctx: sctx.in_box(None),
        page_number: 1,
        fields: None,
    };
    /* What this layout could not do is said by the one that is shown. */
    let (blocks, _) = flow_box_story(story, size, None, &ctx, &mut cache, &mut Vec::new());
    let held = cache.observed();
    if held.paragraph_bytes + held.table_bytes <= MEASURED_BYTES {
        MEASURED.with_borrow_mut(|m| {
            if let Some(slot) = m.get_mut(level) {
                *slot = Some((faces, cache));
            }
        });
    }
    layout::stacked_height(&blocks)
}

/// `key`, the cache key of `para`, with the heights its boxes have by their
/// text; `key` itself for a paragraph without such a box.
pub(crate) fn keyed(
    key: u64,
    para: &engine::Paragraph,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let boxes = para.inline_objects.iter();
    let heights: Vec<i64> = boxes
        .filter_map(|io| height_emu(io, fonts, cfg, scale, sctx))
        .collect();
    if heights.is_empty() {
        return key;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (key, heights).hash(&mut h);
    h.finish()
}

impl Engine {
    /// `doc` as it is written: every box that fits its text and was changed
    /// here has the height it is shown with, whatever the zoom.
    pub(crate) fn with_fitted_boxes(&self, doc: DocumentTree) -> DocumentTree {
        let Some(cfg) = &self.layout_cfg else {
            return doc;
        };
        let doc = doc.as_printed();
        let fonts = self.font_stack(&cfg.font_id);
        let markers = doc.note_markers();
        let sctx = StyleContext::of(&doc).with_note_markers(&markers);
        let shown = doc.with_text_box_heights(&mut |io, boxes| {
            height_emu(io, &fonts, cfg, 1.0, StyleContext { boxes, ..sctx })
        });
        shown.unwrap_or(doc)
    }
}
