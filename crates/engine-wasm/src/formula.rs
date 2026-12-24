//! Issue #858 — a paragraph's formulas, set for its layout.
//!
//! A formula stands in the text of its paragraph: it takes the families of the
//! paragraph's style, and its size and colour from the text around it, by the
//! span over it (issue #1027). The setting itself is `layout::math`; the width
//! of a display formula is its line's (`layout::line_fill`).

use crate::{FontStack, RenderConfig, StyleContext, effective_layout_indents, revision_color};
use layout::math::{MathBase, MathBox, layout_formula};
use std::cell::Cell;
use std::sync::Arc;

thread_local! {
    /// [`want_face`] was called since [`take_face_wanted`].
    static FACE_WANTED: Cell<bool> = const { Cell::new(false) };
}

/// Whether a formula was opened or laid out without a math face since the
/// last call: the worker asks after every command and has the shell load one.
pub(crate) fn take_face_wanted() -> bool {
    FACE_WANTED.take()
}

/// The document holds a formula and no loaded face is made for formulas.
pub(crate) fn want_face() {
    FACE_WANTED.set(true);
}

/// A formula and the byte of `para` it stands at, laid out `max_width` wide.
#[inline(never)]
pub(crate) fn set_formula(
    (formula, at): (&engine::math::MathFormula, u32),
    para: &engine::Paragraph,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    max_width: f32,
    sctx: StyleContext,
) -> Arc<MathBox> {
    if fonts.math_face().is_none() {
        want_face();
    }
    let base = sctx.run_base(para.style_id.as_deref());
    let over = para.style_at(at).of_formula();
    let style = sctx.text_style(&base, Some(&over));
    let family = sctx.font_id(&style, engine::FontClass::Latin);
    let family_cs = sctx.font_id(&style, engine::FontClass::ComplexScript);
    let (start, end, first, hanging) = effective_layout_indents(para, scale);
    /* Issue #899 — a tracked change tints it as it tints a text
    ([`crate::tint`]). */
    let mut changes = para.revisions.iter();
    let tint = changes.find_map(|r| match r.start <= at && at < r.end {
        true => revision_color(r.kind),
        false => None,
    });
    let color = style.resolve_color(sctx.theme);
    let color = match tint {
        Some(tint) if color.is_none_or(|c| c == [0, 0, 0, 255]) => tint,
        _ => color.unwrap_or_else(|| sctx.automatic_color(para)),
    };
    /* The first line's: what a formula goes over several lines for, and what
    an equation array that fills its line is set in. */
    let width = max_width - start - end - (first - hanging).max(0.0);
    Arc::new(layout_formula(
        &formula.in_look(&over),
        fonts,
        &MathBase {
            px_size: style.font_size.unwrap_or(cfg.px_size) * scale,
            color,
            family: family.as_deref(),
            family_cs: family_cs.as_deref(),
            scale,
            width: width.max(0.0),
        },
    ))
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
