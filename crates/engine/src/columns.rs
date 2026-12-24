//! Issue #460 — a section's text columns: the `<w:sectPr><w:cols>` model
//! ([`ColumnSpec`]) and THE ONE resolution of "column `i`'s x and width"
//! ([`ColumnLayout`]).
//!
//! Every consumer that needs column geometry — the paginator's body flow,
//! the continuous-section balance pass, the trailing-note drop, floats
//! anchored to the column, the column separator line, the engine-wasm
//! hit-test click bands and the TOC's right tab — resolves it here. Never
//! re-derive `(content - gutters) / n` somewhere else.
//!
//! ECMA-376 §17.6.4 `cols`: `w:equalWidth` (default on) splits the text
//! area into `w:num` equal columns `w:space` apart; with `w:equalWidth="0"`
//! the `<w:col w:w w:space>` children give each column its own width and
//! the space after it (the last column's space is meaningless). §17.6.1
//! `bidi` on the section orders the columns right to left.

use serde::{Deserialize, Serialize};

/// Word's column limit (the Columns dialog stops at 45): THE bound of a
/// section's column count, equal or explicit (issue #729). Every door that
/// can set one holds it — the reader clamps `w:num` and keeps at most this
/// many `<w:col>` children (`DocxWarning::MeasureClamped`), `SetColumns`
/// and the `.doc` importer go through [`column_count_in_bound`] /
/// [`clamp_column_count`], a restored snapshot is repaired
/// (`bounds_repair`) and `first_point_field_beyond_bound` scans it. A
/// larger count cannot come from Word and would only make every column a
/// sliver.
pub const MAX_COLUMNS: usize = 45;

/// Issue #729 — a column count Word can hold: `1 ..= 45`.
pub fn column_count_in_bound(count: usize) -> bool {
    (1..=MAX_COLUMNS).contains(&count)
}

/// Issue #729 — `count` held to `1 ..= 45` (what the readers keep).
pub fn clamp_column_count(count: u64) -> u8 {
    count.clamp(1, MAX_COLUMNS as u64) as u8
}

/// Issue #929 — the space between columns of footnotes whose number the
/// section says itself: measured in Word (24 December 2026), whatever the
/// section's own columns are apart.
pub const NOTE_COLUMN_SPACE_PT: f32 = 36.0;

/// `<w15:footnoteColumns>` of nothing: the section does not say.
pub(crate) fn is_none(count: &u8) -> bool {
    *count == 0
}

impl crate::Section {
    /// Issue #929 — THE columns the footnotes of the section stand in: as many
    /// equal ones as it says (`<w15:footnoteColumns>`), else those of its text.
    pub fn footnote_columns(&self) -> std::borrow::Cow<'_, ColumnSpec> {
        match self.note_columns {
            0 => std::borrow::Cow::Borrowed(&self.columns),
            n => std::borrow::Cow::Owned(ColumnSpec::equal(n, NOTE_COLUMN_SPACE_PT)),
        }
    }

    /// How wide the notes of `kind` that stand in this section are, at `scale`
    /// units per point: as wide as a column, the narrowest of columns that
    /// differ (issue #1078). An endnote stands in those of the text.
    pub fn note_width(&self, kind: crate::NoteKind, scale: f32) -> f32 {
        let text = self.page_geometry().content_width() * scale;
        self.note_width_over(text, kind, scale)
    }

    /// The same where the text area of the page is `text` wide: it may be
    /// another section's (issue #235).
    pub fn note_width_over(&self, text: f32, kind: crate::NoteKind, scale: f32) -> f32 {
        let columns = match kind {
            crate::NoteKind::Footnote => self.footnote_columns(),
            crate::NoteKind::Endnote => std::borrow::Cow::Borrowed(&self.columns),
        };
        let columns = ColumnLayout::resolve(&columns, text, scale, self.bidi);
        let widths = columns.bands().iter().map(|b| b.width);
        widths.fold(text, f32::min)
    }
}

/// The `<w:cols w:space>` of a section that does not say: 720 twips, half
/// an inch (ECMA-376 §17.6.4) — also the space Word's column presets use.
pub const DEFAULT_COLUMN_SPACE_PT: f32 = 36.0;

/// One `<w:col>` child of `<w:cols w:equalWidth="0">`: the column's width
/// and the space between it and the next column, in points.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
#[serde(default)]
pub struct ColumnDef {
    pub width_pt: f32,
    pub space_pt: f32,
}

/// Audit gap A.H2 / issue #460 — the `<w:cols>` descriptor of a section.
/// `Default` is the implicit single-column body.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct ColumnSpec {
    /// `w:num` (with explicit widths: the number of `<w:col>` children).
    pub count: u8,
    /// `w:space` — the gap between equal columns, in points. Kept while
    /// there is no such gap (one column, columns with spaces of their own):
    /// the next equal columns of the section take it.
    pub gutter_pt: f32,
    /// `w:equalWidth` — `true` (the OOXML default) ignores [`Self::cols`].
    #[serde(skip_serializing_if = "is_true")]
    pub equal_width: bool,
    /// The `<w:col>` children, in reading order (first = the column text
    /// flows into first). Only read while `equal_width` is off.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cols: Vec<ColumnDef>,
    /// `w:sep` — a vertical line between the columns.
    #[serde(skip_serializing_if = "is_false")]
    pub separator: bool,
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl ColumnSpec {
    /// Word's stock single-column body: what a section without a
    /// `<w:cols>` has.
    pub const fn single() -> Self {
        Self {
            count: 1,
            gutter_pt: DEFAULT_COLUMN_SPACE_PT,
            equal_width: true,
            cols: Vec::new(),
            separator: false,
        }
    }

    /// Equal columns from raw twips. `<w:cols w:space>` defaults to 720
    /// twips (½ inch / 36 pt) per OOXML when absent; callers pass the
    /// parsed value through unchanged. `num == 0` collapses to single
    /// column — defensive against malformed files.
    pub fn from_twips(num: u8, space_twips: i32) -> Self {
        Self::equal(num, (space_twips as f32) / 20.0)
    }

    /// Equal columns `gutter_pt` apart (the `SetColumns` command's shape
    /// without a width list).
    pub fn equal(count: u8, gutter_pt: f32) -> Self {
        Self {
            count: clamp_column_count(u64::from(count)),
            gutter_pt,
            ..Self::single()
        }
    }

    /// Issue #705 — columns of their own widths, each followed by its own
    /// space (`SetColumns.cols`: Word's dialog with "Equal column width"
    /// off). `gutter_pt` is what `w:space` keeps beside the list. The space
    /// after the last column means nothing and is stored as 0, as the reader
    /// reads it back; a single column is the plain body.
    pub fn uneven(mut cols: Vec<ColumnDef>, gutter_pt: f32) -> Self {
        cols.truncate(MAX_COLUMNS);
        if cols.len() < 2 {
            return Self::equal(1, gutter_pt);
        }
        if let Some(last) = cols.last_mut() {
            last.space_pt = 0.0;
        }
        Self {
            count: cols.len() as u8,
            gutter_pt,
            equal_width: false,
            cols,
            separator: false,
        }
    }

    /// Issue #705 — hold the explicit widths to a text area `text_width_pt`
    /// wide: Word writes widths and spaces that add up to the text width, so
    /// a section whose text area changed (margins, orientation) or whose
    /// widths were set to another total stores them rescaled — every width
    /// and space by ONE factor, the proportions [`ColumnLayout::resolve`]
    /// lays out — and the saved `<w:col w:w>` list describes the columns the
    /// editor shows, whatever application reads it.
    ///
    /// Every measure is stored as a whole twip (what the file can say), the
    /// last column taking the rounding, so a saved and reopened section lays
    /// out identically. A list that already fills the text area only snaps;
    /// one with no usable width is left alone (it lays out as equal
    /// columns), and so are equal columns, which have no widths to store.
    pub fn fit_to(&mut self, text_width_pt: f32) {
        if !self.has_explicit_widths() {
            return;
        }
        let twips = |pt: f32| (f64::from(pt) * 20.0).round();
        let last = self.cols.len() - 1;
        let measures =
            |i: usize, c: &ColumnDef| [c.width_pt, if i < last { c.space_pt } else { 0.0 }];
        let total: f64 = self
            .cols
            .iter()
            .enumerate()
            .flat_map(|(i, c)| measures(i, c))
            .map(f64::from)
            .sum();
        let room = f64::from(text_width_pt);
        if !(total.is_finite() && total > 0.0 && room.is_finite() && room > 0.0) {
            return;
        }
        /* Half a twip per stored measure is rounding, not another total. */
        let rounding = 0.025 * (2 * self.cols.len()) as f64;
        let k = if (total - room).abs() <= rounding {
            1.0
        } else {
            room / total
        };
        let mut left = twips(text_width_pt);
        for (i, c) in self.cols.iter_mut().enumerate() {
            let snap = |pt: f32| (f64::from(pt) * k * 20.0).round();
            if i < last {
                let (w, s) = (snap(c.width_pt), snap(c.space_pt));
                left -= w + s;
                c.width_pt = (w / 20.0) as f32;
                c.space_pt = (s / 20.0) as f32;
            } else {
                c.width_pt = (left.max(0.0) / 20.0) as f32;
                c.space_pt = 0.0;
            }
        }
    }

    /// Issue #812 — `self` and `other` are the same columns in a text area
    /// `text_width_pt` wide: as many, all equal or all of their own width,
    /// with every resolved width and space within half a twip (a smaller
    /// difference cannot be saved) and the same line between them. What a
    /// dialog confirmed without a change sends back.
    pub fn lays_out_like(&self, other: &Self, text_width_pt: f32) -> bool {
        const HALF_TWIP_PT: f32 = 0.025;
        let near = |a: f32, b: f32| (a - b).abs() <= HALF_TWIP_PT;
        let resolve = |s: &Self| ColumnLayout::resolve(s, text_width_pt, 1.0, false);
        let (a, b) = (resolve(self), resolve(other));
        a.count() == b.count()
            && (!a.is_multi() || self.has_explicit_widths() == other.has_explicit_widths())
            && a.has_separator() == b.has_separator()
            && a.defs()
                .iter()
                .zip(b.defs())
                .all(|(x, y)| near(x.width_pt, y.width_pt) && near(x.space_pt, y.space_pt))
    }

    /// `true` when the explicit `<w:col>` widths are in force.
    pub fn has_explicit_widths(&self) -> bool {
        !self.equal_width && !self.cols.is_empty()
    }

    /// The number of columns the section lays out.
    pub fn column_count(&self) -> usize {
        if self.has_explicit_widths() {
            self.cols.len()
        } else {
            usize::from(self.count.max(1))
        }
    }

    pub fn is_multi(&self) -> bool {
        self.column_count() > 1
    }

    /// Is this [`Self::single`], down to the twip a file can say? Such a
    /// section needs no `<w:cols>`.
    pub fn is_implicit(&self) -> bool {
        !self.is_multi()
            && !self.separator
            && (self.gutter_pt - DEFAULT_COLUMN_SPACE_PT).abs() < 0.025
    }
}

impl Default for ColumnSpec {
    fn default() -> Self {
        Self::single()
    }
}

/// One resolved column: its leading PHYSICAL edge (left edge, whatever
/// the reading direction) measured from the text area's left edge, and
/// its width — both in the unit the [`ColumnLayout`] was resolved in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnBand {
    pub x: f32,
    pub width: f32,
}

impl ColumnBand {
    pub fn right(&self) -> f32 {
        self.x + self.width
    }
}

/// A section's columns resolved against one text-area width. Index `i`
/// is the LOGICAL column (the `i`-th the text flows into); in a
/// right-to-left section column 0 is the rightmost.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnLayout {
    bands: Vec<ColumnBand>,
    rtl: bool,
    separator: bool,
}

impl Default for ColumnLayout {
    /// A single column of zero width; [`Self::single`] gives it a width.
    fn default() -> Self {
        Self::single(0.0)
    }
}

impl ColumnLayout {
    /// The whole text area as one column.
    pub fn single(content_width: f32) -> Self {
        Self {
            bands: vec![ColumnBand {
                x: 0.0,
                width: content_width,
            }],
            rtl: false,
            separator: false,
        }
    }

    /// `count` equal columns `gutter` apart across `content_width` (all in
    /// one unit). The arithmetic is the pre-#460 paginator's, operation
    /// for operation, so every pinned multi-column geometry holds.
    pub fn equal(count: u8, gutter: f32, content_width: f32, rtl: bool) -> Self {
        let n = clamp_column_count(u64::from(count));
        let gutter = gutter.max(0.0);
        if n <= 1 {
            return Self {
                rtl,
                ..Self::single(content_width)
            };
        }
        let nf = n as f32;
        let gutters = (nf - 1.0) * gutter;
        let width = ((content_width - gutters) / nf).max(0.0);
        let bands = (0..n)
            .map(|i| {
                let ltr_x = (i as f32) * (width + gutter);
                ColumnBand {
                    x: if rtl {
                        content_width - ltr_x - width
                    } else {
                        ltr_x
                    },
                    width,
                }
            })
            .collect();
        Self {
            bands,
            rtl,
            separator: false,
        }
    }

    /// THE resolution of a section's `<w:cols>`: `spec`'s points times
    /// `scale` (the caller's unit per point) across `content_width` (in
    /// that unit), right to left when `rtl` (the section's `<w:bidi/>`).
    ///
    /// Explicit widths are fitted to the text area PROPORTIONALLY: Word
    /// writes them to sum (with the spaces) to the text width, and when
    /// they do not — the margins changed after the columns were set, or
    /// the file was hand-made — every width and space scales by the same
    /// factor, so the columns keep their proportions and never leave the
    /// text area. A list whose widths sum to nothing usable falls back to
    /// equal columns.
    pub fn resolve(spec: &ColumnSpec, content_width: f32, scale: f32, rtl: bool) -> Self {
        let mut out = if spec.has_explicit_widths() {
            Self::explicit(spec, content_width, scale, rtl).unwrap_or_else(|| {
                let n = spec.cols.len().min(MAX_COLUMNS) as u8;
                Self::equal(n, spec.gutter_pt * scale, content_width, rtl)
            })
        } else {
            Self::equal(spec.count, spec.gutter_pt * scale, content_width, rtl)
        };
        out.separator = spec.separator && out.is_multi();
        out
    }

    fn explicit(spec: &ColumnSpec, content_width: f32, scale: f32, rtl: bool) -> Option<Self> {
        let cols = &spec.cols[..spec.cols.len().min(MAX_COLUMNS)];
        let usable = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let widths: Vec<f32> = cols.iter().map(|c| usable(c.width_pt) * scale).collect();
        let spaces: Vec<f32> = cols
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if i + 1 < cols.len() {
                    usable(c.space_pt) * scale
                } else {
                    0.0
                }
            })
            .collect();
        let total: f32 = widths.iter().sum::<f32>() + spaces.iter().sum::<f32>();
        if !(total > 0.0 && total.is_finite()) || widths.iter().all(|w| *w <= 0.0) {
            return None;
        }
        let fit = content_width.max(0.0) / total;
        let mut bands = Vec::with_capacity(widths.len());
        let mut ltr_x = 0.0_f32;
        for (w, s) in widths.iter().zip(&spaces) {
            let width = w * fit;
            bands.push(ColumnBand {
                x: if rtl {
                    content_width - ltr_x - width
                } else {
                    ltr_x
                },
                width,
            });
            ltr_x += width + s * fit;
        }
        Some(Self {
            bands,
            rtl,
            separator: false,
        })
    }

    /// Number of columns (at least 1).
    pub fn count(&self) -> usize {
        self.bands.len()
    }

    pub fn is_multi(&self) -> bool {
        self.bands.len() > 1
    }

    /// Columns run right to left (the section's `<w:bidi/>`).
    pub fn is_rtl(&self) -> bool {
        self.rtl
    }

    /// `w:sep` — paint a line between the columns.
    pub fn has_separator(&self) -> bool {
        self.separator
    }

    /// Every column has the same width (bit for bit): a paragraph laid
    /// out for one fits every other.
    pub fn is_uniform(&self) -> bool {
        let w0 = self.bands[0].width.to_bits();
        self.bands.iter().all(|b| b.width.to_bits() == w0)
    }

    /// THE helper — logical column `i`'s physical x (from the text area's
    /// left edge) and width. An index past the last column answers the
    /// last one.
    pub fn column(&self, i: usize) -> ColumnBand {
        self.bands[i.min(self.bands.len() - 1)]
    }

    /// Every column in logical order.
    pub fn bands(&self) -> &[ColumnBand] {
        &self.bands
    }

    /// Issue #1003 — the same columns `dx` further right: those of a section
    /// on a page whose side margins are another section's.
    pub fn shifted(mut self, dx: f32) -> Self {
        for band in &mut self.bands {
            band.x += dx;
        }
        self
    }

    /// The text area the columns fill, from the leftmost edge to the
    /// rightmost.
    pub fn text_area(&self) -> ColumnBand {
        let edges = |b: &ColumnBand| (b.x, b.right());
        let (x, right) = self
            .bands
            .iter()
            .map(edges)
            .fold(edges(&self.bands[0]), |(x, right), (a, b)| {
                (x.min(a), right.max(b))
            });
        ColumnBand {
            x,
            width: right - x,
        }
    }

    /// Issue #705 — every column's width and the space after it, in logical
    /// order (0 after the last one): what the Columns dialog lists. Resolved
    /// at scale 1 the measures are points.
    pub fn defs(&self) -> Vec<ColumnDef> {
        let last = self.bands.len() - 1;
        (0..self.bands.len())
            .map(|i| ColumnDef {
                width_pt: self.bands[i].width,
                space_pt: if i == last {
                    0.0
                } else if self.rtl {
                    self.bands[i].x - self.bands[i + 1].right()
                } else {
                    self.bands[i + 1].x - self.bands[i].right()
                },
            })
            .collect()
    }

    /// The logical column a block placed at `origin_x` (its column's
    /// physical x plus the block's own placement offset already removed)
    /// flows in: the column whose leading physical edge is nearest. The
    /// paginator stamps exactly `column(i).x` (plus a table's
    /// `placement_dx`), so the nearest edge is the column it placed the
    /// block in.
    pub fn index_of_origin(&self, origin_x: f32) -> usize {
        let mut best = 0;
        let mut best_d = f32::INFINITY;
        for (i, b) in self.bands.iter().enumerate() {
            let d = (origin_x - b.x).abs();
            if d < best_d {
                best = i;
                best_d = d;
            }
        }
        best
    }

    /// The physical x of the separator line between logical columns `i`
    /// and `i + 1`, for every adjacent pair: the middle of the gap.
    pub fn separator_xs(&self) -> Vec<f32> {
        self.bands
            .windows(2)
            .map(|w| {
                let (a, b) = (w[0], w[1]);
                if self.rtl {
                    (b.right() + a.x) / 2.0
                } else {
                    (a.right() + b.x) / 2.0
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(cols: &[(f32, f32)]) -> ColumnSpec {
        ColumnSpec {
            count: cols.len() as u8,
            gutter_pt: 36.0,
            equal_width: false,
            cols: cols
                .iter()
                .map(|&(width_pt, space_pt)| ColumnDef { width_pt, space_pt })
                .collect(),
            separator: false,
        }
    }

    /// The equal split is the pre-#460 paginator arithmetic, bit for bit.
    #[test]
    fn equal_columns_match_the_legacy_arithmetic() {
        let (cw, g) = (451.3_f32, 12.0_f32);
        let l = ColumnLayout::equal(3, g, cw, false);
        let legacy_w = ((cw - 2.0 * g) / 3.0).max(0.0);
        for i in 0..3 {
            assert_eq!(l.column(i).width.to_bits(), legacy_w.to_bits());
            assert_eq!(
                l.column(i).x.to_bits(),
                ((i as f32) * (legacy_w + g)).to_bits()
            );
        }
        assert!(l.is_uniform());
        assert_eq!(l.column(7), l.column(2), "out of range = the last column");
        let one = ColumnLayout::equal(1, g, cw, false);
        assert_eq!(one.column(0), ColumnBand { x: 0.0, width: cw });
    }

    /// Word's "Left" preset: a narrow first column, a wide second one.
    #[test]
    fn explicit_widths_place_each_column_with_its_own_width_and_gap() {
        let l = ColumnLayout::resolve(&spec(&[(144.0, 36.0), (270.0, 0.0)]), 450.0, 1.0, false);
        assert_eq!(l.count(), 2);
        assert_eq!(
            l.column(0),
            ColumnBand {
                x: 0.0,
                width: 144.0
            }
        );
        assert_eq!(
            l.column(1),
            ColumnBand {
                x: 180.0,
                width: 270.0
            }
        );
        assert!(!l.is_uniform());
        assert_eq!(l.separator_xs(), vec![162.0]);
        /* Layout px: every measure scales. */
        let px = ColumnLayout::resolve(&spec(&[(144.0, 36.0), (270.0, 0.0)]), 900.0, 2.0, false);
        assert_eq!(
            px.column(1),
            ColumnBand {
                x: 360.0,
                width: 540.0
            }
        );
    }

    /// A right-to-left section: column 0 is the rightmost.
    #[test]
    fn rtl_columns_run_right_to_left() {
        let l = ColumnLayout::resolve(&spec(&[(144.0, 36.0), (270.0, 0.0)]), 450.0, 1.0, true);
        assert_eq!(
            l.column(0),
            ColumnBand {
                x: 306.0,
                width: 144.0
            }
        );
        assert_eq!(
            l.column(1),
            ColumnBand {
                x: 0.0,
                width: 270.0
            }
        );
        assert_eq!(l.separator_xs(), vec![288.0]);
        let eq = ColumnLayout::equal(2, 10.0, 210.0, true);
        assert_eq!(
            eq.column(0),
            ColumnBand {
                x: 110.0,
                width: 100.0
            }
        );
        assert_eq!(
            eq.column(1),
            ColumnBand {
                x: 0.0,
                width: 100.0
            }
        );
        assert_eq!(eq.index_of_origin(110.0), 0);
        assert_eq!(eq.index_of_origin(0.0), 1);
    }

    /// Widths that do not sum to the text area scale proportionally; an
    /// unusable list falls back to equal columns.
    #[test]
    fn explicit_widths_fit_the_text_area_proportionally() {
        let l = ColumnLayout::resolve(&spec(&[(100.0, 50.0), (100.0, 0.0)]), 500.0, 1.0, false);
        assert_eq!(
            l.column(0),
            ColumnBand {
                x: 0.0,
                width: 200.0
            }
        );
        assert_eq!(
            l.column(1),
            ColumnBand {
                x: 300.0,
                width: 200.0
            }
        );
        let bad = ColumnLayout::resolve(
            &spec(&[(0.0, 10.0), (f32::NAN, 0.0), (0.0, 0.0)]),
            300.0,
            1.0,
            false,
        );
        assert_eq!(bad, ColumnLayout::equal(3, 36.0, 300.0, false));
        /* `equalWidth` on: the children are ignored. */
        let mut on = spec(&[(100.0, 50.0), (300.0, 0.0)]);
        on.equal_width = true;
        assert_eq!(
            ColumnLayout::resolve(&on, 500.0, 1.0, false),
            ColumnLayout::equal(2, 36.0, 500.0, false)
        );
    }

    #[test]
    fn three_uneven_columns_and_the_separator() {
        let mut s = spec(&[(100.0, 20.0), (200.0, 30.0), (150.0, 99.0)]);
        s.separator = true;
        let l = ColumnLayout::resolve(&s, 500.0, 1.0, false);
        let xs: Vec<(f32, f32)> = l.bands().iter().map(|b| (b.x, b.width)).collect();
        assert_eq!(xs, vec![(0.0, 100.0), (120.0, 200.0), (350.0, 150.0)]);
        assert!(l.has_separator());
        assert_eq!(l.separator_xs(), vec![110.0, 335.0]);
        assert_eq!(l.index_of_origin(121.0), 1);
        assert_eq!(l.index_of_origin(352.0), 2);
        /* A single column never draws a separator. */
        let mut one = ColumnSpec::single();
        one.separator = true;
        assert!(!ColumnLayout::resolve(&one, 500.0, 1.0, false).has_separator());
    }
}
