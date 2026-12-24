//! Issue #858 — a paragraph's formulas, set for its layout.
//!
//! A formula stands in the text of its paragraph: it takes the size, colour
//! and families of the paragraph's style, and a display formula the width of
//! the line. The setting itself is `layout::math`.

use crate::{FontStack, RenderConfig, StyleContext, effective_layout_indents};
use layout::math::{MathBase, layout_formula};
use layout::paragraph::{InlineObjectInfo, InlineObjectInfoKind};
use std::cell::Cell;
use std::sync::Arc;

thread_local! {
    /// A formula was set in the text faces since [`take_face_wanted`].
    static FACE_WANTED: Cell<bool> = const { Cell::new(false) };
}

/// Whether a formula has been laid out without a math face since the last
/// call: the worker asks after every command and has the shell load one.
pub(crate) fn take_face_wanted() -> bool {
    FACE_WANTED.take()
}

/// The formula anchored at byte `at` of `para`, which is laid out
/// `max_width` wide.
#[inline(never)]
pub(crate) fn formula_info(
    at: u32,
    formula: &engine::math::MathFormula,
    para: &engine::Paragraph,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    max_width: f32,
    sctx: StyleContext,
) -> InlineObjectInfo {
    if fonts.math_face().is_none() {
        FACE_WANTED.set(true);
    }
    let base = sctx.run_base(para.style_id.as_deref());
    let style = sctx.text_style(&base, None);
    let (family, family_cs) = sctx.run_font_ids(&style, "");
    let (start, end, first, hanging) = effective_layout_indents(para, scale);
    /* The first line's: a display formula stands on a line of its own. */
    let width = max_width - start - end - (first - hanging).max(0.0);
    let set = layout_formula(
        formula,
        fonts,
        &MathBase {
            px_size: style.font_size.unwrap_or(cfg.px_size) * scale,
            color: style.resolve_color(sctx.theme).unwrap_or([0, 0, 0, 255]),
            family: family.as_deref(),
            family_cs: family_cs.as_deref(),
            scale,
            width: width.max(0.0),
        },
    );
    InlineObjectInfo {
        at,
        width_px: set.width,
        height_px: set.ascent + set.descent,
        kind: InlineObjectInfoKind::Math(Arc::new(set)),
    }
}

/// The part of `line` its display formulas leave empty: a cell is not as
/// wide as the line such a formula is offered.
pub(crate) fn line_slack(line: &layout::LineBox) -> f32 {
    line.runs
        .iter()
        .filter_map(|r| r.math.as_ref())
        .map(|m| m.slack)
        .sum()
}
