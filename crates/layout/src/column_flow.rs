//! Issue #460 — a paragraph fragment re-laid at another column's width.
//!
//! In a section whose columns have different widths (`<w:cols
//! w:equalWidth="0">`), a paragraph that runs from one column into the
//! next must wrap its continuation to the NEXT column's width, as Word
//! does — the lines laid out for the narrow column would leave the wide
//! one half empty, and lines laid out for the wide column would run over
//! the narrow one into the gutter. The paginator owns the flow but not the
//! shaping pipeline, so it asks its [`ColumnReflow`] (engine-wasm's body
//! loop) for the fragment's bytes at the new width and carries the
//! fragment's placement stamps over ([`refit_fragment`]).
//!
//! The re-layout is a *prediction* checked before use (render rules,
//! "verified fast paths"): the new box must cover exactly the fragment's
//! bytes, else the fragment keeps the lines it had. Equal-width columns
//! never ask (every fragment already has its column's width), so their
//! geometry is untouched.

use crate::boxes::{LineBox, ParagraphBox, Size};
use crate::wrap::WrapCutout;
use engine::NoteAnchor;
use std::ops::Range;

/// Lays out body paragraph text for the paginator at a column width.
pub trait ColumnReflow {
    /// Bytes `range` of the body paragraph the paginator knows as
    /// `source_paragraph_id`, laid out at `width` as a bare box (no
    /// placement stamps; lines whose runs carry paragraph-absolute source
    /// ranges — [`crate::layout_paragraph_fragment`]). `None` when this
    /// paragraph cannot be re-laid (an IME preview, float wrap cutouts, a
    /// drop cap, an id the reflow does not know): the fragment then keeps
    /// the lines it has.
    fn relayout(
        &self,
        source_paragraph_id: u32,
        range: Range<usize>,
        width: f32,
    ) -> Option<ParagraphBox>;

    /// Issue #1360 — whether [`Self::relayout_beside`] knows the paragraph:
    /// its nominal line height and how far its text may stand out of its
    /// column, as [`crate::cuts_meet`] asks for them.
    fn measures(&self, _source_paragraph_id: u32) -> Option<(f32, f32)> {
        None
    }

    /// Issue #1360 — [`Self::relayout`] around `cuts`, which are in the space
    /// of the fragment's lines, and around what the wrap plan cuts out of the
    /// paragraph, whose fragment begins `from_row` down.
    fn relayout_beside(
        &self,
        _source_paragraph_id: u32,
        _range: Range<usize>,
        _width: f32,
        _from_row: f32,
        _cuts: &[WrapCutout],
    ) -> Option<ParagraphBox> {
        None
    }

    /// The nominal line height a wrap polygon is cut into slabs of.
    fn slab_height(&self) -> f32 {
        12.0
    }

    /// The same of paragraph `block` of a note (issue #235).
    fn relayout_note(
        &self,
        _note: NoteAnchor,
        _block: u32,
        _range: Range<usize>,
        _width: f32,
    ) -> Option<ParagraphBox> {
        None
    }
}

/// The source bytes one line covers: its first run's start to its last
/// run's end, or the empty range at `source_start` for a runless line.
fn line_range(line: &LineBox) -> (usize, usize) {
    let start = line
        .runs
        .iter()
        .map(|r| r.source_range.start)
        .min()
        .unwrap_or(line.source_start);
    let end = line
        .runs
        .iter()
        .map(|r| r.source_range.end)
        .max()
        .unwrap_or(line.source_start);
    (start as usize, (end as usize).max(start as usize))
}

/// The bytes a fragment's lines cover: its first line's start to its last
/// line's end. `None` for a box without lines.
pub fn fragment_range(fragment: &ParagraphBox) -> Option<Range<usize>> {
    let (start, _) = line_range(fragment.lines.first()?);
    let (_, end) = line_range(fragment.lines.last()?);
    Some(start..end.max(start))
}

/// `fragment` re-laid at `width` through `reflow`, every placement stamp
/// carried over: the source id, fields, decorations, keep / flow flags and
/// the review mark ride unchanged; the lines, the height and the width are
/// the new layout's; the list marker stays only on a fragment that had one
/// (the paragraph's first); `page_break_after_line` is re-indexed onto the
/// new lines by the byte each forced break ends at. `None` when the reflow
/// declines or its box does not cover exactly the fragment's bytes — the
/// caller keeps the fragment as it was.
pub fn refit_fragment(
    fragment: &ParagraphBox,
    width: f32,
    reflow: &dyn ColumnReflow,
) -> Option<ParagraphBox> {
    let id = fragment.source_paragraph_id;
    if id == ParagraphBox::NO_SOURCE_ID {
        return None;
    }
    refit_with(fragment, width, |range| reflow.relayout(id, range, width))
}

/// [`refit_fragment`] where `lay` lays the bytes of the fragment out.
pub(crate) fn refit_with(
    fragment: &ParagraphBox,
    width: f32,
    lay: impl FnOnce(Range<usize>) -> Option<ParagraphBox>,
) -> Option<ParagraphBox> {
    let range = fragment_range(fragment)?;
    let fresh = lay(range.clone())?;
    if fresh.lines.is_empty() || fragment_range(&fresh) != Some(range) {
        return None;
    }
    /* Exhaustive: a new `ParagraphBox` field must be classified here (new
    layout, or a stamp the fragment keeps). */
    let ParagraphBox {
        origin,
        size: _,
        lines: old_lines,
        direction,
        marker,
        source_paragraph_id,
        fields,
        page_break_after_line,
        borders,
        shading,
        bars,
        keep_next,
        flow,
        review_mark,
        source,
    } = fragment;
    let page_break_after_line = page_break_after_line
        .iter()
        .filter_map(|&k| {
            let (_, at) = line_range(old_lines.get(k)?);
            fresh.lines.iter().position(|l| line_range(l).1 >= at)
        })
        .collect();
    let mut fitted = ParagraphBox {
        origin: *origin,
        size: Size {
            width,
            height: fresh.size.height,
        },
        direction: *direction,
        marker: if marker.is_some() { fresh.marker } else { None },
        lines: fresh.lines,
        source_paragraph_id: *source_paragraph_id,
        fields: fields.clone(),
        page_break_after_line,
        borders: None,
        shading: *shading,
        bars: bars.clone(),
        keep_next: *keep_next,
        flow: *flow,
        review_mark: review_mark.clone(),
        source: source.clone(),
    };
    /* Issue #648 — the new lines take the fragment's border room. */
    fitted.set_borders(borders.clone());
    Some(fitted)
}
