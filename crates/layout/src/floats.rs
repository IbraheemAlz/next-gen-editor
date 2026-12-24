//! Issue #69 — floating-object placement (`<wp:anchor>`).
//!
//! A floating image is anchored to a byte in a paragraph (the U+FFFC
//! sentinel glyph carries a [`FloatGlyph`]) but positioned against a
//! *reference frame* on the page: the page itself, the margins, the text
//! column, the anchor paragraph, the anchor line or the anchor character
//! (ECMA-376 §20.4.3.4 / §20.4.3.5). This module resolves every float on
//! a finished page into page-relative [`FloatBox`]es.
//!
//! **Pure, single pass.** A float's position is a function of the
//! already-placed blocks — this resolver never iterates. Text wrap (issue
//! #82) lives *around* it: `crate::wrap` turns the resolved boxes into
//! per-paragraph cutouts for the next layout pass and `WrapConvergence`
//! drives the anchor→position→wrap→reflow loop to a fixpoint with its own
//! termination rules and `DegradeReason`s (render-rules self-defense
//! doctrine). The wrap contract rides each box (`FloatBox::wrap`).

use crate::boxes::{
    CellAnchorRef, CellStep, FloatAnchorRef, FloatBox, FloatGlyph, FloatOffsetPx, LayoutBlock,
    MAX_TABLE_LAYOUT_DEPTH, PageBox, ParagraphBox, Point, Size, TableBox,
};
use engine::{FloatAlign, HRelativeFrom, VRelativeFrom};

/// Where the anchor glyph of a float sits, in page-relative px, plus the
/// frames derived from its paragraph / line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AnchorSite {
    /// Left edge of the anchor glyph.
    pub glyph_x: f32,
    /// Top edge and height of the anchor line.
    pub line_top: f32,
    pub line_height: f32,
    /// Its baseline, and where on it a text box in line with the text stands
    /// ([`crate::boxes::PositionedGlyph::x_offset`]).
    pub baseline: f32,
    pub foot: Point,
    /// Top edge and height of the anchor paragraph box.
    pub para_top: f32,
    pub para_height: f32,
    /// Left edge and width of the block the paragraph lays in — the
    /// column for body paragraphs, the cell content box inside a table.
    pub column_x: f32,
    pub column_w: f32,
}

/// Resolve every float anchored on `page` into positioned boxes. Pure:
/// reads the page's blocks + bands, never mutates them. Output order is
/// anchor order (blocks first, then header, then footer); the renderer
/// sorts by `z_order` itself.
///
/// Issue #460 — the `relativeFrom="column"` frame of a body paragraph is
/// the column it flows in, from the page's own column regions
/// ([`PageBox::column_band_of`]; a page without regions is one column).
pub fn resolve_page_floats(page: &PageBox) -> Vec<FloatBox> {
    let mut out: Vec<FloatBox> = Vec::new();
    let content_x = page.margins.left;
    let content_y = page.margins.top;
    let content_w = page.size.width - page.margins.left - page.margins.right;

    for (block_idx, block) in page.blocks.iter().enumerate() {
        match block {
            LayoutBlock::Paragraph(p) => {
                let band = page.column_band_of(block_idx);
                let (column_x, column_w) = (content_x + band.x, band.width);
                collect_paragraph_floats(
                    page,
                    p,
                    content_x,
                    content_y,
                    column_x,
                    column_w,
                    &|| FloatAnchorRef::Body {
                        block: block_idx,
                        cell: None,
                    },
                    &mut out,
                );
            }
            LayoutBlock::Table(t) => {
                let anchor = |cell| FloatAnchorRef::Body {
                    block: block_idx,
                    cell: Some(cell),
                };
                let origin = (content_x, content_y);
                collect_table_floats(page, t, origin, &mut Vec::new(), &anchor, &mut out);
            }
        }
    }
    type InBand = fn(usize, Option<CellAnchorRef>) -> FloatAnchorRef;
    let bands: [(_, _, InBand); 2] = [
        (&page.header, page.header_band_top(), |block, cell| {
            FloatAnchorRef::Header { block, cell }
        }),
        (&page.footer, page.footer_band_top(), |block, cell| {
            FloatAnchorRef::Footer { block, cell }
        }),
    ];
    for (band, band_top, anchor) in bands {
        let Some(band) = band else {
            continue;
        };
        for (i, b) in band.blocks.iter().enumerate() {
            match b {
                LayoutBlock::Paragraph(p) => collect_paragraph_floats(
                    page,
                    p,
                    content_x,
                    band_top,
                    content_x,
                    content_w,
                    &|| anchor(i, None),
                    &mut out,
                ),
                /* Issue #137 — a letterhead is often a table. */
                LayoutBlock::Table(t) => collect_table_floats(
                    page,
                    t,
                    (content_x, band_top),
                    &mut Vec::new(),
                    &|cell| anchor(i, Some(cell)),
                    &mut out,
                ),
            }
        }
    }
    out
}

/// Issue #141 — the region of a page a body float must stay clear of:
/// the footnote band, its separator gap included. Page-relative px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteBandKeepOut {
    /// Horizontal extent of the band (the content area).
    pub x0: f32,
    pub x1: f32,
    /// The body limit: the band's top minus its separator gap — the
    /// lowest edge a float's rect may reach.
    pub top: f32,
    /// The band's bottom edge (an object entirely below it, in the
    /// bottom margin, does not overlap the band).
    pub bottom: f32,
    /// The body area's top: a clamped float never moves above it (one
    /// that already starts higher keeps its own top).
    pub floor: f32,
}

/// Issue #141 — keep body floats clear of the page's footnote band.
/// Word keeps a floating object inside the body area unless it sits
/// behind the text, so a painted, in-front, body-anchored object whose
/// resolved rect reaches into the band (horizontally overlapping it,
/// vertically between `top` and `bottom`) moves UP until its bottom
/// edge meets `top`. `behindDoc` objects paint under the text by design;
/// header / footer objects belong to their bands — both are untouched.
///
/// Pure and single-pass: the paginator reserves the band line by line
/// before the page flushes, so the band is final when floats resolve
/// (a band that grows on a later wrap pass is clamped against afresh on
/// that pass — `WrapConvergence` bounds the passes). An object taller
/// than the room between `floor` and `top` cannot clear the band: it is
/// pinned at `floor` (painted, never dropped) and counted in the return
/// value — the caller reports `DegradeReason::FloatClampedByNotes`.
pub fn clamp_floats_above_band(floats: &mut [FloatBox], band: NoteBandKeepOut) -> usize {
    let mut stuck = 0;
    for f in floats.iter_mut() {
        if f.behind_doc || f.hidden || !matches!(f.anchor, FloatAnchorRef::Body { .. }) {
            continue;
        }
        /* Issue #191 — what a turned picture covers, not its frame. */
        let (at, size) = f.painted_rect();
        let (x0, x1) = (at.x, at.x + size.width);
        let (y0, y1) = (at.y, at.y + size.height);
        let overlaps = x1 > band.x0 && x0 < band.x1 && y1 > band.top && y0 < band.bottom;
        if !overlaps {
            continue;
        }
        let floor = band.floor.min(y0);
        let y = (band.top - size.height).max(floor);
        /* The frame moves with the rect it paints (the same number for
        everything upright). */
        f.origin.y = if f.framing.rotation == 0 {
            y
        } else {
            f.origin.y + (y - y0)
        };
        if y + size.height > band.top {
            stuck += 1;
        }
    }
    stuck
}

/// Issue #165 — a text box's content rect as a margin-less pseudo page:
/// `size` is the content rect, `blocks` the laid-out story (origins
/// relative to the content rect). Feeding it to [`resolve_page_floats`]
/// places the boxes nested in the story against the PARENT box — the
/// page / margin / column frames all collapse onto the content rect,
/// and paragraph / line / character frames follow the story text — and
/// feeding it to `crate::wrap` (`derive_plan` / `WrapConvergence`)
/// wraps the story around them with the body's own bounded loop.
/// `page_number` keeps inside / outside parity with the real page.
pub fn story_frame_page(blocks: Vec<LayoutBlock>, size: Size, page_number: u32) -> PageBox {
    PageBox {
        size,
        margins: crate::page::Margins {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        },
        scale: 1.0,
        blocks,
        header: None,
        footer: None,
        header_offset: 0.0,
        footer_offset: 0.0,
        footnotes: Default::default(),
        endnotes: Default::default(),
        hf_role: crate::boxes::HeaderRole::Default,
        page_number,
        floats: Vec::new(),
        decor: Default::default(),
    }
}

/// Floats anchored in a table's cell paragraphs, those of the tables in its
/// cells too (issue #1100). The cell content box stands in for the "column"
/// frame (Word's `layoutInCell` semantics); page / margin frames are
/// unchanged. `(base_x, base_y)` is the origin of the blocks the table stands
/// among, `within` the way to it, `anchor` names a paragraph. The cells of the
/// last level that is a grid may hold a deeper table's paragraphs, which have
/// no address of their own (#318): nothing in them floats.
fn collect_table_floats(
    page: &PageBox,
    table: &TableBox,
    (base_x, base_y): (f32, f32),
    within: &mut Vec<CellStep>,
    anchor: &dyn Fn(CellAnchorRef) -> FloatAnchorRef,
    out: &mut Vec<FloatBox>,
) {
    if within.len() + 1 >= MAX_TABLE_LAYOUT_DEPTH as usize {
        return;
    }
    let tx = base_x + table.origin.x;
    let ty = base_y + table.origin.y;
    for (r, row) in table.rows.iter().enumerate() {
        if !row.cells.facts().floats {
            continue;
        }
        let row_x = tx + row.origin.x;
        let row_y = ty + row.origin.y;
        for (c, cell) in row.cells.iter().enumerate() {
            if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            let cell_x = row_x + cell.origin.x + cell.padding_left;
            let cell_y = row_y + cell.origin.y + cell.padding_top;
            let cell_w = (cell.size.width - cell.padding_left - cell.padding_right).max(0.0);
            let (source_row, source_col) = row.source_cell(c);
            for (inner, content) in cell.content.iter().enumerate() {
                within.push(CellStep {
                    row: r,
                    col: c,
                    inner,
                    source: (source_row, source_col, cell.content_offset + inner as u32),
                });
                match content {
                    LayoutBlock::Paragraph(p) => {
                        let here = || anchor(CellAnchorRef(within.as_slice().into()));
                        collect_paragraph_floats(
                            page, p, cell_x, cell_y, cell_x, cell_w, &here, out,
                        );
                    }
                    LayoutBlock::Table(t) => {
                        collect_table_floats(page, t, (cell_x, cell_y), within, anchor, out);
                    }
                }
                within.pop();
            }
        }
    }
}

/// Scan a paragraph's glyphs for float sentinels and resolve each one.
/// `base_x` / `base_y` is the paragraph's container origin in
/// page-relative px (content area for body blocks, band top for header /
/// footer paragraphs, cell content box for cell paragraphs).
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_paragraph_floats(
    page: &PageBox,
    para: &ParagraphBox,
    base_x: f32,
    base_y: f32,
    column_x: f32,
    column_w: f32,
    anchor: &dyn Fn() -> FloatAnchorRef,
    out: &mut Vec<FloatBox>,
) {
    let para_x = base_x + para.origin.x;
    let para_y = base_y + para.origin.y;
    for line in &para.lines {
        let line_x = para_x + line.origin.x;
        let mut pen = 0.0_f32;
        for run in &line.runs {
            for g in &run.glyphs {
                if let Some(f) = g.float.as_deref() {
                    let site = AnchorSite {
                        glyph_x: line_x + pen,
                        line_top: para_y + line.origin.y,
                        line_height: line.height,
                        baseline: para_y + line.origin.y + line.baseline,
                        foot: Point {
                            x: g.x_offset,
                            y: g.y_offset,
                        },
                        /* Issue #648 — the paragraph frame is its text:
                        a border's room is outside it. */
                        para_top: para_y + para.text_top(),
                        para_height: para.text_height(),
                        column_x,
                        column_w,
                    };
                    let at = run.source_range.start + g.cluster;
                    out.push(place_float(page, f, &site, at, anchor()));
                }
                pen += g.x_advance;
            }
        }
    }
}

/// `true` for a right-hand (odd-numbered) page — the side `inside` /
/// `outside` frames and alignments resolve against.
fn is_odd_page(page: &PageBox) -> bool {
    page.page_number % 2 == 1
}

/// Resolve one float against its reference frames. Every frame is a
/// `(start, extent)` pair along its axis in page-relative px; the offset
/// mode then picks the object's edge inside it.
pub(crate) fn place_float(
    page: &PageBox,
    f: &FloatGlyph,
    site: &AnchorSite,
    at: u32,
    anchor: FloatAnchorRef,
) -> FloatBox {
    let odd = is_odd_page(page);
    let pw = page.size.width;
    let ph = page.size.height;
    /* Issue #1003 — a section on a page it shares has its own margins. */
    let (ml, mr) = match anchor {
        FloatAnchorRef::Body { block, .. } => page.side_margins_of(block),
        _ => (page.margins.left, page.margins.right),
    };
    let mt = page.margins.top;
    let mb = page.margins.bottom;
    /* Issue #1327 — the page and its margins as the text has them: moved
    down with it. A band's objects stay. */
    let top = match anchor {
        FloatAnchorRef::Body { .. } => page.decor.text_down,
        _ => 0.0,
    };

    let (fx, fw) = match f.spec.h_frame {
        HRelativeFrom::Page => (0.0, pw),
        HRelativeFrom::Margin => (ml, pw - ml - mr),
        HRelativeFrom::LeftMargin => (0.0, ml),
        HRelativeFrom::RightMargin => (pw - mr, mr),
        HRelativeFrom::InsideMargin => {
            if odd {
                (0.0, ml)
            } else {
                (pw - mr, mr)
            }
        }
        HRelativeFrom::OutsideMargin => {
            if odd {
                (pw - mr, mr)
            } else {
                (0.0, ml)
            }
        }
        HRelativeFrom::Column => (site.column_x, site.column_w),
        HRelativeFrom::Character => (site.glyph_x, 0.0),
    };
    let (fy, fh) = match f.spec.v_frame {
        VRelativeFrom::Page => (top, ph),
        VRelativeFrom::Margin => (top + mt, ph - mt - mb),
        VRelativeFrom::TopMargin => (top, mt),
        VRelativeFrom::BottomMargin => (top + ph - mb, mb),
        /* Vertical inside / outside: Word treats them as the top margin
        on the page side that binds and the bottom margin otherwise —
        approximated as top / bottom here. */
        VRelativeFrom::InsideMargin => (top, mt),
        VRelativeFrom::OutsideMargin => (top + ph - mb, mb),
        VRelativeFrom::Paragraph => (site.para_top, site.para_height),
        VRelativeFrom::Line => (site.line_top, site.line_height),
    };

    /* Issue #191 — a fixed offset places the unrotated frame
    (`<wp:extent>`, "the size of the actual DrawingML object"); a keyword
    aligns what is SEEN: a picture lying on its side and aligned right
    touches the right edge (LibreOffice black-box, 2026-12). */
    let (bw, bh) = f.framing.bounds(f64::from(f.width), f64::from(f.height));
    let place = |start: f32, extent: f32, frame: f32, painted: f64, offset: FloatOffsetPx| {
        if f.framing.rotation == 0 || !matches!(offset, FloatOffsetPx::Align(_)) {
            return resolve_axis(start, extent, frame, offset, odd);
        }
        let painted = painted as f32;
        resolve_axis(start, extent, painted, offset, odd) + (painted - frame) / 2.0
    };
    let x = place(fx, fw, f.width, bw, f.spec.h_offset);
    let y = place(fy, fh, f.height, bh, f.spec.v_offset);
    let (origin, frame_origin) = match f.spec.simple_pos {
        Some(Point { x, y }) => (Point { x, y: top + y }, Point { x: 0.0, y: top }),
        None => (Point { x, y }, Point { x: fx, y: fy }),
    };
    /* Issue #167 — a text box in the line of text stands at its character, on
    the baseline like a picture; what it is measured from once it floats is its
    column and its paragraph, as for a picture. */
    let in_line = f.text_box.as_ref().is_some_and(|tb| tb.inline);
    let (origin, frame_origin) = match in_line {
        true => (
            Point {
                x: site.glyph_x + site.foot.x,
                y: site.baseline - site.foot.y - f.height,
            },
            Point {
                x: site.column_x,
                y: site.para_top,
            },
        ),
        false => (origin, frame_origin),
    };
    FloatBox {
        origin,
        size: Size {
            width: f.width,
            height: f.height,
        },
        framing: f.framing,
        rel_id: f.rel_id.clone(),
        at,
        anchor,
        z_order: f.spec.z_order,
        behind_doc: f.spec.behind_doc,
        hidden: f.spec.hidden,
        frame_origin,
        wrap: f.wrap.clone(),
        /* Issue #83 — the story is laid out after pagination (engine-
        wasm), once the box's page and width are final. */
        text_box: f.text_box.as_ref().map(|tb| {
            Box::new(crate::boxes::TextBoxFrame {
                source: (**tb).clone(),
                blocks: Vec::new(),
                floats: Vec::new(),
            })
        }),
        drawing: f.drawing.clone(),
    }
}

/// Edge of the object along one axis, given the frame `(start, extent)`,
/// the object's own extent and the offset mode. `Left` / `Top` both mean
/// the frame start and `Right` / `Bottom` the far edge, so a keyword
/// from the other axis degrades gracefully instead of erroring.
fn resolve_axis(start: f32, extent: f32, object: f32, offset: FloatOffsetPx, odd: bool) -> f32 {
    match offset {
        FloatOffsetPx::Px(o) => start + o,
        FloatOffsetPx::Fraction(p) => start + p * extent,
        FloatOffsetPx::Align(a) => {
            let far = start + extent - object;
            let centre = start + (extent - object) / 2.0;
            match a {
                FloatAlign::Left | FloatAlign::Top => start,
                FloatAlign::Right | FloatAlign::Bottom => far,
                FloatAlign::Center => centre,
                /* Inside = the binding edge: the frame start (left /
                top) on odd pages, the far edge on even pages; outside
                is the mirror. Both axes follow the same page parity. */
                FloatAlign::Inside => {
                    if odd {
                        start
                    } else {
                        far
                    }
                }
                FloatAlign::Outside => {
                    if odd {
                        far
                    } else {
                        start
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::{FloatSpec, LineBox, PositionedGlyph, TextAttrs, VisualRun};
    use crate::page::Margins;
    use text_pipeline::{Alignment, ShapingDirection};

    fn attrs() -> TextAttrs {
        TextAttrs {
            px_size: 12.0,
            color: [0, 0, 0, 255],
            faux_bold: false,
            faux_italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            baseline_shift_px: 0.0,
            fx: Default::default(),
        }
    }

    fn glyph(cluster: u32, adv: f32, float: Option<FloatGlyph>) -> PositionedGlyph {
        PositionedGlyph {
            id: 1,
            cluster,
            x_advance: adv,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: false,
            inline_picture: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            float: float.map(Box::new),
            leader: None,
        }
    }

    fn spec(h: HRelativeFrom, ho: FloatOffsetPx, v: VRelativeFrom, vo: FloatOffsetPx) -> FloatSpec {
        FloatSpec {
            h_frame: h,
            h_offset: ho,
            v_frame: v,
            v_offset: vo,
            simple_pos: None,
            z_order: 7,
            behind_doc: false,
            hidden: false,
        }
    }

    /// One paragraph with two 10-px glyphs and a float sentinel between
    /// them; the paragraph sits at `origin` in the content area.
    fn para_with_float(origin: Point, spec: FloatSpec) -> ParagraphBox {
        let fg = FloatGlyph {
            rel_id: "rId9".into(),
            width: 100.0,
            height: 50.0,
            framing: engine::ImageFraming::default(),
            spec,
            wrap: crate::boxes::FloatWrap::default(),
            text_box: None,
            drawing: None,
        };
        let line = LineBox {
            origin: Point { x: 0.0, y: 0.0 },
            baseline: 12.0,
            height: 16.0,
            spare: 0.0,
            width: 20.0,
            runs: vec![VisualRun {
                glyphs: vec![
                    glyph(0, 10.0, None),
                    glyph(1, 0.0, Some(fg)),
                    glyph(4, 10.0, None),
                ],
                font: "f".into(),
                direction: ShapingDirection::Ltr,
                source_range: 0..5,
                attrs: attrs(),
                metrics_font: None,
                reads_as: None,
                math: None,
            }]
            .into(),
            alignment: Alignment::Start,
            source_start: 0,
            segments: Vec::new(),
            segment: 0,
            hyphen: crate::boxes::LineHyphen::None,
        };
        ParagraphBox {
            origin,
            size: Size {
                width: 400.0,
                height: 40.0,
            },
            lines: vec![line],
            direction: ShapingDirection::Ltr,
            marker: None,
            source_paragraph_id: 0,
            fields: Vec::new(),
            page_break_after_line: Vec::new(),
            borders: None,
            shading: None,
            bars: Vec::new(),
            keep_next: false,
            flow: crate::boxes::ParaFlow::default(),
            review_mark: None,
            source: None,
        }
    }

    fn page(blocks: Vec<LayoutBlock>, page_number: u32) -> PageBox {
        PageBox {
            size: Size {
                width: 600.0,
                height: 800.0,
            },
            margins: Margins {
                top: 50.0,
                right: 60.0,
                bottom: 70.0,
                left: 80.0,
            },
            scale: 1.0,
            blocks,
            header: None,
            footer: None,
            header_offset: 20.0,
            footer_offset: 20.0,
            footnotes: Default::default(),
            endnotes: Default::default(),
            hf_role: crate::boxes::HeaderRole::Default,
            page_number,
            floats: Vec::new(),
            decor: Default::default(),
        }
    }

    #[test]
    fn column_and_paragraph_offsets_resolve_from_the_anchor_block() {
        let s = spec(
            HRelativeFrom::Column,
            FloatOffsetPx::Px(30.0),
            VRelativeFrom::Paragraph,
            FloatOffsetPx::Px(5.0),
        );
        let p = para_with_float(Point { x: 0.0, y: 100.0 }, s);
        let pg = page(vec![LayoutBlock::Paragraph(p)], 1);
        let floats = resolve_page_floats(&pg);
        assert_eq!(floats.len(), 1);
        let f = &floats[0];
        /* column = content area: x0 = 80; paragraph top = 50 + 100. */
        assert_eq!(f.origin, Point { x: 110.0, y: 155.0 });
        assert_eq!(f.frame_origin, Point { x: 80.0, y: 150.0 });
        assert_eq!(
            f.size,
            Size {
                width: 100.0,
                height: 50.0
            }
        );
        assert_eq!(f.at, 1, "sentinel byte offset");
        assert_eq!(f.rel_id, "rId9");
        assert_eq!(f.z_order, 7);
        assert_eq!(
            f.anchor,
            FloatAnchorRef::Body {
                block: 0,
                cell: None
            }
        );
    }

    #[test]
    fn page_and_margin_alignments_use_page_geometry_and_parity() {
        let s = spec(
            HRelativeFrom::Page,
            FloatOffsetPx::Align(FloatAlign::Right),
            VRelativeFrom::Margin,
            FloatOffsetPx::Align(FloatAlign::Bottom),
        );
        let p = para_with_float(Point { x: 0.0, y: 0.0 }, s);
        let pg = page(vec![LayoutBlock::Paragraph(p)], 1);
        let f = &resolve_page_floats(&pg)[0];
        /* right of page: 600 - 100; bottom of margin box: 800 - 70 - 50. */
        assert_eq!(f.origin, Point { x: 500.0, y: 680.0 });

        /* Inside on an odd page = left margin edge; on an even page it is
        the right side. */
        let inside = spec(
            HRelativeFrom::Margin,
            FloatOffsetPx::Align(FloatAlign::Inside),
            VRelativeFrom::Page,
            FloatOffsetPx::Fraction(0.5),
        );
        let odd = page(
            vec![LayoutBlock::Paragraph(para_with_float(
                Point::default(),
                inside,
            ))],
            1,
        );
        let even = page(
            vec![LayoutBlock::Paragraph(para_with_float(
                Point::default(),
                inside,
            ))],
            2,
        );
        let fo = &resolve_page_floats(&odd)[0];
        let fe = &resolve_page_floats(&even)[0];
        assert_eq!(fo.origin.x, 80.0);
        assert_eq!(fe.origin.x, 600.0 - 60.0 - 100.0);
        assert_eq!(fo.origin.y, 400.0, "50 % of the page height");
    }

    #[test]
    fn character_and_line_frames_follow_the_sentinel_glyph() {
        let s = spec(
            HRelativeFrom::Character,
            FloatOffsetPx::Px(2.0),
            VRelativeFrom::Line,
            FloatOffsetPx::Align(FloatAlign::Bottom),
        );
        let p = para_with_float(Point { x: 10.0, y: 20.0 }, s);
        let pg = page(vec![LayoutBlock::Paragraph(p)], 1);
        let f = &resolve_page_floats(&pg)[0];
        /* glyph x = 80 + 10 + 10 (one 10-px glyph before the sentinel). */
        assert_eq!(f.origin.x, 102.0);
        /* line: top 50 + 20, height 16 → bottom-aligned 50-px object. */
        assert_eq!(f.origin.y, 70.0 + 16.0 - 50.0);
    }

    #[test]
    fn simple_pos_overrides_both_axes() {
        let mut s = spec(
            HRelativeFrom::Page,
            FloatOffsetPx::Px(999.0),
            VRelativeFrom::Page,
            FloatOffsetPx::Px(999.0),
        );
        s.simple_pos = Some(Point { x: 12.0, y: 34.0 });
        let p = para_with_float(Point::default(), s);
        let pg = page(vec![LayoutBlock::Paragraph(p)], 1);
        let f = &resolve_page_floats(&pg)[0];
        assert_eq!(f.origin, Point { x: 12.0, y: 34.0 });
        assert_eq!(f.frame_origin, Point::default());
    }

    /// Issue #1327 — text that stands in the middle or at the foot of its
    /// page takes along what is placed on the page (measured in Word), and the
    /// frame the distance counts from; an object of a header stays.
    #[test]
    fn an_object_placed_on_the_page_moves_down_with_the_text() {
        use VRelativeFrom as V;
        let of = |v_frame, simple: bool, down: f32| {
            let px = FloatOffsetPx::Px;
            let mut s = spec(HRelativeFrom::Page, px(10.0), v_frame, px(20.0));
            s.simple_pos = simple.then_some(Point { x: 1.0, y: 2.0 });
            let p = || LayoutBlock::Paragraph(para_with_float(Point { x: 0.0, y: down }, s));
            let mut pg = page(vec![p()], 1);
            pg.header = Some(crate::boxes::HeaderFooterBox {
                blocks: vec![p()].into(),
                source_rid: None,
            });
            pg.decor.text_down = down;
            let [body, band] = resolve_page_floats(&pg).try_into().expect("two");
            [
                (body.origin.y, body.frame_origin.y),
                (band.origin.y, band.frame_origin.y),
            ]
        };
        for v in [
            V::Page,
            V::Margin,
            V::TopMargin,
            V::BottomMargin,
            V::InsideMargin,
            V::OutsideMargin,
            V::Paragraph,
            V::Line,
        ] {
            for simple in [false, true] {
                let ([a, band], [b, moved]) = (of(v, simple, 0.0), of(v, simple, 59.0));
                assert_eq!((b.0 - a.0, b.1 - a.1), (59.0, 59.0), "{v:?} {simple}");
                let own = !simple && matches!(v, V::Paragraph | V::Line);
                let by = if own { 59.0 } else { 0.0 };
                assert_eq!(
                    (moved.0 - band.0, moved.1 - band.1),
                    (by, by),
                    "{v:?} {simple}"
                );
            }
        }
    }

    /// The page's column regions (issue #460) — what the paginator stamps.
    fn with_columns(mut pg: PageBox, layout: engine::ColumnLayout) -> PageBox {
        pg.decor.columns = vec![crate::boxes::ColumnRegion {
            first_block: 0,
            layout,
            last_column: 0,
            top: 0.0,
            bottom: 0.0,
        }];
        pg
    }

    fn column_frame_float(block_x: f32, layout: engine::ColumnLayout) -> FloatBox {
        let s = spec(
            HRelativeFrom::Column,
            FloatOffsetPx::Align(FloatAlign::Right),
            VRelativeFrom::Paragraph,
            FloatOffsetPx::Px(0.0),
        );
        let p = para_with_float(Point { x: block_x, y: 0.0 }, s);
        let pg = with_columns(page(vec![LayoutBlock::Paragraph(p)], 1), layout);
        resolve_page_floats(&pg).remove(0)
    }

    #[test]
    fn second_column_frame_snaps_to_the_block_column() {
        /* content width 460 → columns of 220; second column starts at
        content-relative 240 (= 80 + 240 absolute). */
        let f = column_frame_float(240.0, engine::ColumnLayout::equal(2, 20.0, 460.0, false));
        assert_eq!(f.frame_origin.x, 320.0);
        assert_eq!(f.origin.x, 320.0 + 220.0 - 100.0);
    }

    /// Issue #460 — an uneven layout: the frame is the block's OWN column,
    /// with its own width; a right-to-left section's first column is the
    /// rightmost.
    #[test]
    fn column_frame_follows_uneven_and_rtl_columns() {
        let spec = engine::ColumnSpec {
            count: 2,
            gutter_pt: 36.0,
            equal_width: false,
            cols: vec![
                engine::ColumnDef {
                    width_pt: 140.0,
                    space_pt: 20.0,
                },
                engine::ColumnDef {
                    width_pt: 300.0,
                    space_pt: 0.0,
                },
            ],
            separator: false,
        };
        let ltr = engine::ColumnLayout::resolve(&spec, 460.0, 1.0, false);
        let f = column_frame_float(160.0, ltr.clone());
        assert_eq!(f.frame_origin.x, 80.0 + 160.0);
        assert_eq!(f.origin.x, 80.0 + 160.0 + 300.0 - 100.0);
        let f0 = column_frame_float(0.0, ltr);
        assert_eq!(f0.origin.x, 80.0 + 140.0 - 100.0);
        let rtl = engine::ColumnLayout::resolve(&spec, 460.0, 1.0, true);
        /* Column 0 (140 wide) is the rightmost: x = 460 - 140 = 320. */
        let r0 = column_frame_float(320.0, rtl);
        assert_eq!(r0.frame_origin.x, 80.0 + 320.0);
        assert_eq!(r0.origin.x, 80.0 + 460.0 - 100.0);
    }

    #[test]
    fn paragraphs_without_sentinels_yield_no_floats() {
        let mut p = para_with_float(
            Point::default(),
            spec(
                HRelativeFrom::Page,
                FloatOffsetPx::Px(0.0),
                VRelativeFrom::Page,
                FloatOffsetPx::Px(0.0),
            ),
        );
        for run in &mut p.lines[0].runs {
            for g in &mut run.glyphs {
                g.float = None;
            }
        }
        let pg = page(vec![LayoutBlock::Paragraph(p)], 1);
        assert!(resolve_page_floats(&pg).is_empty());
    }

    /// Issue #141 — the keep-out of a 600 × 800 page (content x 80..540)
    /// whose footnote band opens at y = 650 (separator gap from 638) and
    /// ends at 730; the body starts at 50.
    fn keep_out() -> NoteBandKeepOut {
        NoteBandKeepOut {
            x0: 80.0,
            x1: 540.0,
            top: 638.0,
            bottom: 730.0,
            floor: 50.0,
        }
    }

    /// A 100 × 50 body float resolved at page-relative `(x, y)`.
    fn float_at(x: f32, y: f32) -> FloatBox {
        let s = spec(
            HRelativeFrom::Page,
            FloatOffsetPx::Px(x),
            VRelativeFrom::Page,
            FloatOffsetPx::Px(y),
        );
        let p = para_with_float(Point::default(), s);
        let pg = page(vec![LayoutBlock::Paragraph(p)], 1);
        resolve_page_floats(&pg).remove(0)
    }

    /// `p`'s float turned by `degrees`.
    fn turned(mut p: ParagraphBox, degrees: i32) -> ParagraphBox {
        for g in &mut p.lines[0].runs[0].glyphs {
            if let Some(f) = g.float.as_deref_mut() {
                f.framing.rotation = degrees * 60_000;
            }
        }
        p
    }

    /// Issue #191 — a fixed offset places the unrotated frame; a keyword
    /// aligns the turned picture's visible edges.
    #[test]
    fn a_turned_float_is_offset_by_its_frame_and_aligned_by_its_bounds() {
        let at = |h: FloatOffsetPx, v: FloatOffsetPx, degrees: i32| {
            let s = spec(HRelativeFrom::Margin, h, VRelativeFrom::Margin, v);
            let p = turned(para_with_float(Point::default(), s), degrees);
            let pg = page(vec![LayoutBlock::Paragraph(p)], 1);
            resolve_page_floats(&pg).remove(0)
        };
        let pg = page(Vec::new(), 1);
        let (ml, mt) = (pg.margins.left, pg.margins.top);
        let right = pg.size.width - pg.margins.right;
        let bottom = pg.size.height - pg.margins.bottom;
        let offset = |v| FloatOffsetPx::Px(v);
        let align = FloatOffsetPx::Align;

        let f = at(offset(10.0), offset(20.0), 90);
        assert_eq!((f.origin.x, f.origin.y), (ml + 10.0, mt + 20.0));
        assert_eq!((f.size.width, f.size.height), (100.0, 50.0));
        let (o, s) = f.painted_rect();
        assert_eq!((s.width, s.height), (50.0, 100.0));
        assert_eq!((o.x, o.y), (ml + 10.0 + 25.0, mt + 20.0 - 25.0));

        for (h, v, want) in [
            (
                FloatAlign::Right,
                FloatAlign::Bottom,
                (right - 50.0, bottom - 100.0),
            ),
            (FloatAlign::Left, FloatAlign::Top, (ml, mt)),
        ] {
            let (o, _) = at(align(h), align(v), 90).painted_rect();
            assert!(
                (o.x - want.0).abs() < 1e-3 && (o.y - want.1).abs() < 1e-3,
                "{h:?} / {v:?}: {o:?} != {want:?}"
            );
        }
        /* Centred: both rules agree, whatever the angle. */
        let centre = |f: &FloatBox| {
            (
                f.origin.x + f.size.width / 2.0,
                f.origin.y + f.size.height / 2.0,
            )
        };
        let upright = at(align(FloatAlign::Center), align(FloatAlign::Center), 0);
        let tilted = at(align(FloatAlign::Center), align(FloatAlign::Center), 30);
        let (a, b) = (centre(&upright), centre(&tilted));
        assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3);
        assert_eq!(upright.painted_rect(), (upright.origin, upright.size));
    }

    /// Issue #191 — the footnote band is kept clear of what a turned picture
    /// covers: its frame moves by as much.
    #[test]
    fn a_turned_float_is_lifted_by_its_painted_rect() {
        /* 100 x 50 on its side: painted 50 x 100, y 575..675 - 37 px into
        the band; its FRAME (600..650) reaches in by 12 only. */
        let mut f = float_at(200.0, 600.0);
        f.framing.rotation = 90 * 60_000;
        let mut floats = vec![f];
        assert_eq!(clamp_floats_above_band(&mut floats, keep_out()), 0);
        let (o, s) = floats[0].painted_rect();
        assert_eq!(o.y + s.height, 638.0, "bottom edge meets the limit");
        assert_eq!(floats[0].origin, Point { x: 200.0, y: 563.0 });
    }

    #[test]
    fn a_float_reaching_into_the_footnote_band_is_lifted_above_it() {
        let mut floats = vec![float_at(200.0, 620.0), float_at(200.0, 700.0)];
        assert_eq!(clamp_floats_above_band(&mut floats, keep_out()), 0);
        for f in &floats {
            assert_eq!(f.origin.y, 638.0 - 50.0, "bottom edge meets the limit");
            assert_eq!(f.origin.x, 200.0, "x never moves");
        }
    }

    #[test]
    fn floats_clear_of_the_band_or_exempt_are_untouched() {
        let mut behind = float_at(200.0, 700.0);
        behind.behind_doc = true;
        let mut hidden = float_at(200.0, 700.0);
        hidden.hidden = true;
        let mut header = float_at(200.0, 700.0);
        header.anchor = FloatAnchorRef::Header {
            block: 0,
            cell: None,
        };
        let mut floats = vec![
            /* Above the limit. */
            float_at(200.0, 500.0),
            /* Below the band, in the bottom margin. */
            float_at(200.0, 740.0),
            /* In the left margin, beside the band. */
            float_at(-25.0, 700.0),
            behind,
            hidden,
            header,
        ];
        let before: Vec<Point> = floats.iter().map(|f| f.origin).collect();
        assert_eq!(clamp_floats_above_band(&mut floats, keep_out()), 0);
        let after: Vec<Point> = floats.iter().map(|f| f.origin).collect();
        assert_eq!(before, after);
    }

    #[test]
    fn a_float_too_tall_for_the_body_is_pinned_at_the_body_top_and_counted() {
        let mut tall = float_at(200.0, 100.0);
        tall.size.height = 700.0;
        let mut floats = vec![tall];
        assert_eq!(clamp_floats_above_band(&mut floats, keep_out()), 1);
        assert_eq!(floats[0].origin.y, 50.0, "pinned at the body top");
        /* One that already starts above the body top keeps its top. */
        let mut high = float_at(200.0, 10.0);
        high.size.height = 700.0;
        let mut floats = vec![high];
        assert_eq!(clamp_floats_above_band(&mut floats, keep_out()), 1);
        assert_eq!(floats[0].origin.y, 10.0);
    }
}
