//! Issue #455 — the paragraph decorations stamped onto a laid-out
//! [`ParagraphBox`] AFTER layout: `<w:pBdr>` strokes, `<w:shd>` fill, the
//! lines of bar tab stops (issue #880) and what tracked changes show beside
//! the text (the mark's pilcrow, the places that changed). The text layout
//! does not
//! depend on them, so the paragraph LRU key (`paragraph_layout_key`)
//! leaves them out and the cached box carries none; every consumer that
//! puts a paragraph on a page stamps them from the model through
//! [`stamp_paragraph_decor`] —
//! the body loop, the note / text-box story loop, the header / footer
//! band loop, the table-cell loop (before #455 the cell loop had no copy,
//! so a cell paragraph rendered bare; before #504 neither had the band
//! loop) and the post-pagination field reshape's swap
//! (`transplant_reshaped_paragraph`, issue #504: a PAGE paragraph lost its
//! rule and fill once its page number changed). A new decoration copies
//! here, nowhere else.
//!
//! Issue #648 — the borders are NOT paint-only: the stamp also grows the
//! box by their room (`layout::para_border`), so the paginator, the hit
//! bands, caret and selection see it. That still never reaches the LRU:
//! the room is added to the copy the stamp gets, and the part that depends
//! on the neighbours (a run of identically bordered paragraphs is one box)
//! is only known once the paragraph is stacked — every stacking loop runs
//! `layout::join_stacked`, the paginator joins at its cursor.
//!
//! The content-keyed table cache (issue #379) stores the STAMPED cell
//! paragraph boxes, so its key must see the decorations
//! ([`decor_key`]) and its verified hit must check them
//! ([`decor_matches`]); both read the same four fields as the stamp. The
//! colours of the theme (issue #1060) are the caller's: `paragraph_layout_key`
//! hashes them beside [`decor_key`].

use super::*;
use engine::DocumentTheme;
use std::hash::{Hash, Hasher};

/// Put `para`'s decorations on its laid-out box `pb` (laid out at `scale`):
/// a closed border box of its own with its room, the bars, the shading and
/// the review mark.
pub(crate) fn stamp_paragraph_decor(
    pb: &mut ParagraphBox,
    para: &engine::Paragraph,
    theme: Option<&DocumentTheme>,
    scale: f32,
) {
    pb.set_borders(borders_of(para, theme, pb.direction, scale));
    pb.bars = bars_of(para, scale);
    stamp_fill_and_marks(pb, para, theme, scale);
}

/// The `<w:shd>` fill of `para`, from indent to indent (issue #822).
fn fill_of(
    para: &engine::Paragraph,
    theme: Option<&DocumentTheme>,
    direction: ShapingDirection,
    scale: f32,
) -> Option<layout::ParagraphFill> {
    let shade = para.props.shade(theme)?;
    let indents: [f32; 4] = effective_layout_indents(para, scale).into();
    Some(layout::ParagraphFill::around_indents(
        shade, direction, indents, scale,
    ))
}

/// The `<w:pBdr>` of `para` around the text area its resolved indents
/// leave. `None` when nothing is drawn.
fn borders_of(
    para: &engine::Paragraph,
    theme: Option<&DocumentTheme>,
    direction: ShapingDirection,
    scale: f32,
) -> Option<Box<layout::ParagraphBorders>> {
    let strokes = para.props.borders.clone()?.in_theme(theme);
    let indents: [f32; 4] = effective_layout_indents(para, scale).into();
    layout::ParagraphBorders::around_indents(&strokes, direction, indents, scale)
}

/// Issue #923 — `below`, the next block the reader sees in the flow, goes on
/// with the border box of the laid-out paragraph `pb`: the paginator then
/// keeps no room to close it under `pb`.
pub(crate) fn note_follower(
    pb: &mut ParagraphBox,
    below: Option<&engine::Block>,
    theme: Option<&DocumentTheme>,
    direction: impl Fn(&engine::Paragraph) -> ShapingDirection,
    scale: f32,
) {
    if let Some(borders) = &mut pb.borders
        && let Some(next) = below.and_then(engine::Block::as_paragraph)
        && next.props.borders.is_some()
    {
        borders.goes_on = borders_of(next, theme, direction(next), scale)
            .is_some_and(|next| borders.one_box_with(&next));
    }
}

/// Issue #880 — where the bar tab stops of `para` stand, from its leading
/// margin like every stop.
fn bars_of(para: &engine::Paragraph, scale: f32) -> Vec<f32> {
    let stops = para.props.tab_stops.iter();
    stops
        .filter(|s| s.kind == engine::TabKind::Bar)
        .map(|s| s.position_pt * scale)
        .collect()
}

/// The paint-only half of [`stamp_paragraph_decor`].
pub(crate) fn stamp_fill_and_marks(
    pb: &mut ParagraphBox,
    para: &engine::Paragraph,
    theme: Option<&DocumentTheme>,
    scale: f32,
) {
    /* Sprint 6 (UI Edition) — `<w:shd>` paragraph shading. */
    pb.shading = fill_of(para, theme, pb.direction, scale);
    pb.review_mark = marks_of(para);
}

/// The pilcrow of a tracked mark (issue #262) and the places that changed
/// (issue #47).
fn marks_of(para: &engine::Paragraph) -> Option<Box<layout::ReviewMarks>> {
    layout::ReviewMarks::new(review_mark_color(para), para.changed_places())
}

/// A fingerprint of exactly what [`stamp_paragraph_decor`] reads, for a
/// cache key whose cached value carries the stamped box.
pub(crate) fn decor_key(para: &engine::Paragraph) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", para.props.borders).hash(&mut h);
    para.props.shading.hash(&mut h);
    para.props.shading_pattern.hash(&mut h);
    for at in bars_of(para, 1.0) {
        at.to_bits().hash(&mut h);
    }
    marks_of(para).hash(&mut h);
    h.finish()
}

/// Whether `pb` carries the decorations [`stamp_paragraph_decor`] would
/// stamp for `para` (the verified-hit check of a cached cell box). How the
/// box joins its neighbours' (issue #648) follows from the cell's other
/// paragraphs, which are in the table key and checked one by one.
pub(crate) fn decor_matches(
    pb: &ParagraphBox,
    para: &engine::Paragraph,
    theme: Option<&DocumentTheme>,
    scale: f32,
) -> bool {
    let same_borders = match (&pb.borders, borders_of(para, theme, pb.direction, scale)) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.strokes == b.strokes && a.inset == b.inset && a.lines == b.lines && a.scale == b.scale
        }
        _ => false,
    };
    same_borders
        && pb.shading == fill_of(para, theme, pb.direction, scale)
        && pb.bars == bars_of(para, scale)
        && pb.review_mark == marks_of(para)
}

/// Whether two adjoining body blocks may end up in one border box
/// (identical drawn `<w:pBdr>`s; the indents are left to the layout).
pub(crate) fn may_share_border_box(
    above: Option<&engine::Block>,
    below: Option<&engine::Block>,
) -> bool {
    let borders = |b: Option<&engine::Block>| {
        b.and_then(engine::Block::as_paragraph)
            .and_then(|p| p.props.borders.clone())
    };
    match (borders(above), borders(below)) {
        (Some(a), Some(b)) => a == b && layout::ParagraphBorders::new(&a, [0.0; 2], 1.0).is_some(),
        _ => false,
    }
}
