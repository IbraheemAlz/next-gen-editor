//! Issue #460 — uneven `<w:cols>` in the paginator: every column at its
//! own x and width, fragments re-wrapped to the column they land in,
//! right-to-left sections, the continuous-section balance pass and the
//! page's column regions / separator line.
//!
//! The paragraphs are synthetic "word" paragraphs: one byte per word, every
//! word `WORD_W` wide, so a line holds `floor(width / WORD_W)` words and a
//! fragment's width is visible in its line lengths. [`WordReflow`] plays
//! engine-wasm's role (re-lays a byte range at a width).

use crate::boxes::{LayoutBlock, LineBox, PageBox, ParaFlow, ParagraphBox, Point, Size, TextAttrs};
use crate::column_flow::{ColumnReflow, fragment_range};
use crate::page::A4Page;
use crate::paginate::{PageGeometry, Paginator};
use crate::watchdog::geometry_fingerprint;
use engine::{ColumnDef, ColumnLayout, ColumnSpec};
use std::collections::HashMap;
use std::ops::Range;
use text_pipeline::ShapingDirection;

const WORD_W: f32 = 10.0;
const LINE_H: f32 = 20.0;

fn a4() -> PageGeometry {
    let page = A4Page::a4();
    PageGeometry {
        width: page.width,
        height: page.height,
        margins: page.margin,
        header_offset: 36.0,
        footer_offset: 36.0,
        exact: Default::default(),
    }
}

fn content_width() -> f32 {
    let g = a4();
    g.width - g.margins.left - g.margins.right
}

fn uneven(cols: &[(f32, f32)], separator: bool) -> ColumnSpec {
    ColumnSpec {
        count: cols.len() as u8,
        gutter_pt: 36.0,
        equal_width: false,
        cols: cols
            .iter()
            .map(|&(width_pt, space_pt)| ColumnDef { width_pt, space_pt })
            .collect(),
        separator,
    }
}

/// Word's "Left" preset on A4: a 144 pt column, 36 pt apart from a wide
/// one that takes the rest of the 451.3 pt text area.
fn left_preset() -> ColumnSpec {
    uneven(&[(144.0, 36.0), (content_width() - 180.0, 0.0)], false)
}

/// Lines of `range` at `width`: `floor(width / WORD_W)` one-byte words each.
fn word_paragraph(id: u32, range: Range<usize>, width: f32) -> ParagraphBox {
    let per_line = ((width / WORD_W).floor() as usize).max(1);
    let mut lines = Vec::new();
    let mut at = range.start;
    while at < range.end {
        let end = (at + per_line).min(range.end);
        let i = lines.len();
        lines.push(LineBox {
            origin: Point {
                x: 0.0,
                y: i as f32 * LINE_H,
            },
            baseline: LINE_H * 0.8,
            height: LINE_H,
            spare: 0.0,
            width: (end - at) as f32 * WORD_W,
            runs: vec![crate::boxes::VisualRun {
                glyphs: Vec::new(),
                font: "f".to_string(),
                direction: ShapingDirection::Ltr,
                source_range: at as u32..end as u32,
                attrs: TextAttrs {
                    px_size: 12.0,
                    color: [0, 0, 0, 255],
                    faux_bold: false,
                    faux_italic: false,
                    underline: engine::UnderlineStyle::None,
                    strike: false,
                    bg_color: None,
                    baseline_shift_px: 0.0,
                    fx: Default::default(),
                },
                metrics_font: None,
                reads_as: None,
                math: None,
            }]
            .into(),
            alignment: text_pipeline::Alignment::Start,
            source_start: at as u32,
            segments: Vec::new(),
            segment: 0,
            hyphen: crate::boxes::LineHyphen::None,
        });
        at = end;
    }
    ParagraphBox {
        origin: Point::default(),
        size: Size {
            width,
            height: lines.len() as f32 * LINE_H,
        },
        lines,
        direction: ShapingDirection::Ltr,
        marker: None,
        source_paragraph_id: id,
        fields: Vec::new(),
        page_break_after_line: Vec::new(),
        borders: None,
        shading: None,
        bars: Vec::new(),
        keep_next: false,
        flow: ParaFlow::default(),
        review_mark: None,
        source: None,
    }
}

/// engine-wasm's role: paragraph `id` is `words[id]` one-byte words.
struct WordReflow {
    words: HashMap<u32, usize>,
}

impl ColumnReflow for WordReflow {
    fn relayout(&self, id: u32, range: Range<usize>, width: f32) -> Option<ParagraphBox> {
        let len = *self.words.get(&id)?;
        (range.end <= len).then(|| word_paragraph(id, range, width))
    }
}

/// Flow paragraphs of `words` words through `spec`, each laid out at the
/// column the cursor is in (what engine-wasm does), optionally balancing
/// the section afterwards (a continuous section break).
fn flow(spec: &ColumnSpec, rtl: bool, words: &[usize], balance: bool) -> Vec<PageBox> {
    let reflow = WordReflow {
        words: words
            .iter()
            .enumerate()
            .map(|(i, &n)| (i as u32, n))
            .collect(),
    };
    let mut pag = Paginator::with_default_bands(a4(), None, None)
        .with_strict_watchdog(true)
        .with_reflow(&reflow);
    pag.set_section_columns(spec, 1.0, rtl);
    for (i, &n) in words.iter().enumerate() {
        let para = word_paragraph(i as u32, 0..n, pag.column_width());
        pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
    }
    if balance {
        pag.balance_current_section_columns();
    }
    pag.finish()
}

fn paragraphs(page: &PageBox) -> Vec<&ParagraphBox> {
    page.blocks
        .iter()
        .filter_map(|b| match b {
            LayoutBlock::Paragraph(p) => Some(p),
            LayoutBlock::Table(_) => None,
        })
        .collect()
}

/// Every fragment sits in the column its x names, at that column's width,
/// and every line holds as many words as that width allows.
fn assert_fragments_fit_their_columns(page: &PageBox) {
    let layout = &page.decor.columns[0].layout;
    for p in paragraphs(page) {
        let band = layout.column(layout.index_of_origin(p.origin.x));
        assert_eq!(p.origin.x, band.x, "a fragment starts at its column's x");
        assert_eq!(p.size.width, band.width, "laid out at its column's width");
        let per_line = (band.width / WORD_W).floor() as usize;
        for l in &p.lines[..p.lines.len() - 1] {
            let r = &l.runs[0].source_range;
            assert_eq!(
                (r.end - r.start) as usize,
                per_line,
                "a full line holds the column's word count"
            );
        }
    }
}

/// The fragments of one paragraph tile its bytes in order: nothing lost,
/// nothing repeated.
fn assert_paragraph_tiles(pages: &[PageBox], id: u32, len: usize) {
    let mut at = 0;
    for page in pages {
        for p in paragraphs(page) {
            if p.source_paragraph_id != id {
                continue;
            }
            let r = fragment_range(p).expect("a fragment has lines");
            assert_eq!(r.start, at, "fragment {r:?} continues at byte {at}");
            at = r.end;
        }
    }
    assert_eq!(at, len, "every byte of paragraph {id} is laid out once");
}

#[test]
fn two_uneven_columns_wrap_each_fragment_to_its_own_column() {
    let spec = left_preset();
    /* 2 000 words: 14 per narrow line, 27 per wide line, 35 lines per
    column — more than one page. */
    let pages = flow(&spec, false, &[2000], false);
    assert!(pages.len() >= 2);
    let layout = ColumnLayout::resolve(&spec, content_width(), 1.0, false);
    let page = &pages[0];
    assert_eq!(page.decor.columns.len(), 1, "one column region");
    assert_eq!(page.decor.columns[0].layout, layout);
    let paras = paragraphs(page);
    assert_eq!(
        paras.len(),
        2,
        "head in the narrow column, tail in the wide one"
    );
    assert_eq!(paras[0].origin.x, 0.0);
    assert!(approx(paras[0].size.width, 144.0));
    assert!(approx(paras[1].origin.x, 180.0));
    assert!(approx(paras[1].size.width, content_width() - 180.0));
    for page in &pages {
        assert_fragments_fit_their_columns(page);
    }
    assert_paragraph_tiles(&pages, 0, 2000);
    /* Page 2 opens in the narrow column again. */
    assert!(approx(paragraphs(&pages[1])[0].size.width, 144.0));
}

#[test]
fn three_uneven_columns_each_take_their_own_width_and_gap() {
    let cw = content_width();
    let spec = uneven(&[(100.0, 20.0), (cw - 270.0, 30.0), (120.0, 0.0)], false);
    let pages = flow(&spec, false, &[3000], false);
    let page = &pages[0];
    let paras = paragraphs(page);
    assert_eq!(paras.len(), 3, "one fragment per column");
    let want = [(0.0, 100.0), (120.0, cw - 270.0), (cw - 120.0, 120.0)];
    for (p, (x, w)) in paras.iter().zip(want) {
        assert!(
            approx(p.origin.x, x) && approx(p.size.width, w),
            "column at ({}, {}), want ({x}, {w})",
            p.origin.x,
            p.size.width
        );
    }
    for page in &pages {
        assert_fragments_fit_their_columns(page);
    }
    assert_paragraph_tiles(&pages, 0, 3000);
}

/// A right-to-left section: the first column is the RIGHTMOST one.
#[test]
fn rtl_section_runs_its_uneven_columns_right_to_left() {
    let spec = left_preset();
    let cw = content_width();
    let pages = flow(&spec, true, &[2000], false);
    let paras = paragraphs(&pages[0]);
    assert!(
        approx(paras[0].size.width, 144.0),
        "text starts in the narrow column"
    );
    assert!(
        approx(paras[0].origin.x, cw - 144.0),
        "which is the rightmost"
    );
    assert!(
        approx(paras[1].origin.x, 0.0),
        "the wide column is on the left"
    );
    assert!(approx(paras[1].size.width, cw - 180.0));
    for page in &pages {
        assert_fragments_fit_their_columns(page);
    }
    assert_paragraph_tiles(&pages, 0, 2000);
}

/// The continuous-section balance pass on uneven columns: each block is
/// re-laid at the width of the column it lands in, and the columns end
/// within a block of each other (the target is the section's AREA over
/// the columns' total width).
#[test]
fn continuous_section_balances_uneven_columns() {
    let spec = left_preset();
    let words = [140, 140, 140, 140, 140, 140];
    let pages = flow(&spec, false, &words, true);
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert_fragments_fit_their_columns(page);
    let layout = &page.decor.columns[0].layout;
    let mut tails = [0.0_f32; 2];
    let mut in_col = [0usize; 2];
    for p in paragraphs(page) {
        let col = layout.index_of_origin(p.origin.x);
        tails[col] = tails[col].max(p.origin.y + p.size.height);
        in_col[col] += 1;
    }
    assert!(
        in_col[0] > 0 && in_col[1] > 0,
        "both columns hold text: {in_col:?}"
    );
    /* 140 words = 10 narrow lines (200 pt) or 6 wide lines (120 pt). */
    assert!(
        (tails[0] - tails[1]).abs() <= 200.0,
        "balanced within one block: {tails:?}"
    );
    /* Every paragraph is still whole and in order. */
    for (id, &n) in words.iter().enumerate() {
        assert_paragraph_tiles(&pages, id as u32, n);
    }
}

/// `w:sep`: one rule per gap, down the middle of the gap, over the
/// region's height; a page whose columns are equal and rule-less has a
/// region but no rule (and so no new fingerprint input).
#[test]
fn separator_line_runs_down_the_middle_of_each_gap() {
    let mut spec = left_preset();
    spec.separator = true;
    /* 34 lines of 14 words fill the first column, the rest is in the second. */
    let pages = flow(&spec, false, &[600], false);
    let region = &pages[0].decor.columns[0];
    let rules = region.separator_rules();
    assert_eq!(rules.len(), 1);
    let (x, top, bottom) = rules[0];
    assert!(approx(x, 162.0), "the middle of the 144..180 gap: {x}");
    assert_eq!(top, 0.0);
    assert_eq!(bottom, region.bottom);
    assert!(bottom > 0.0);
    let plain = flow(&left_preset(), false, &[600], false);
    assert!(plain[0].decor.columns[0].separator_rules().is_empty());
    assert_ne!(
        geometry_fingerprint(&pages),
        geometry_fingerprint(&plain),
        "the rule is painted geometry"
    );
}

/// Word draws the line between two columns only once the text has reached
/// the second one (measured in Word's own page rendering, issue #729): text
/// that ends in the first of three columns has no line beside it, text that
/// ends in the second has one, from the top of the text to the bottom of the
/// deepest column. A right-to-left section counts its columns from the right.
#[test]
fn the_separator_line_stops_at_the_last_column_the_text_reaches() {
    let cw = content_width();
    let spec = uneven(&[(144.0, 36.0), (100.0, 36.0), (cw - 316.0, 0.0)], true);
    for (rtl, gaps) in [(false, [162.0, 298.0]), (true, [cw - 162.0, cw - 298.0])] {
        /* A 144 pt line holds 14 words, a 100 pt one 10; 34 lines a column. */
        for (words, columns) in [(40, 1), (600, 2), (1000, 3)] {
            let pages = flow(&spec, rtl, &[words], false);
            let region = &pages[0].decor.columns[0];
            let used = paragraphs(&pages[0]).len();
            assert_eq!(used, columns, "{words} words, rtl {rtl}");
            let rules = region.separator_rules();
            assert_eq!(rules.len(), columns - 1, "{words} words, rtl {rtl}");
            for ((x, top, bottom), want) in rules.iter().zip(gaps) {
                assert!(approx(*x, want), "{x}, want {want} (rtl {rtl})");
                assert_eq!((*top, *bottom), (0.0, region.bottom));
            }
        }
    }
}

/// Without a reflow (a tool with no shaping pipeline) the tail keeps the
/// lines it has — placed at its column's x, never lost.
#[test]
fn without_a_reflow_fragments_keep_their_lines() {
    let spec = left_preset();
    let mut pag = Paginator::with_default_bands(a4(), None, None).with_strict_watchdog(true);
    pag.set_section_columns(&spec, 1.0, false);
    let para = word_paragraph(0, 0..1000, pag.column_width());
    pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
    let pages = pag.finish();
    let paras = paragraphs(&pages[0]);
    assert!(approx(paras[1].origin.x, 180.0));
    assert!(approx(paras[1].size.width, 144.0), "not re-laid");
    assert_paragraph_tiles(&pages, 0, 1000);
}

/// A page that never leaves one column records no region; a continuous
/// switch from one column to two records the two-column region from the
/// first block it holds.
#[test]
fn column_regions_follow_the_section_layouts_on_a_page() {
    let reflow = WordReflow {
        words: [(0, 30), (1, 600)].into_iter().collect(),
    };
    let mut pag = Paginator::with_default_bands(a4(), None, None)
        .with_strict_watchdog(true)
        .with_reflow(&reflow);
    let title = word_paragraph(0, 0..30, pag.column_width());
    pag.push_block(LayoutBlock::Paragraph(title), 0.0, 0.0);
    pag.balance_current_section_columns();
    pag.set_section_cursor(a4());
    pag.set_section_columns(&left_preset(), 1.0, false);
    let body = word_paragraph(1, 0..600, pag.column_width());
    pag.push_block(LayoutBlock::Paragraph(body), 0.0, 0.0);
    let pages = pag.finish();
    let page = &pages[0];
    assert_eq!(page.decor.columns.len(), 1);
    assert_eq!(page.decor.columns[0].first_block, 1);
    assert_eq!(
        page.column_band_of(0).width,
        content_width(),
        "the title spans the page"
    );
    assert!(approx(page.column_band_of(1).width, 144.0));
    assert!(approx(page.column_band_of(2).x, 180.0));
    let single = Paginator::with_default_bands(a4(), None, None).finish();
    assert!(single.iter().all(|p| p.decor.columns.is_empty()));
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Issue #669 — the balance over uneven columns stacks each column with
/// the spacing the flow placed its paragraphs with (the larger of 12 pt
/// after and 6 pt before between two paragraphs of one column, nothing
/// above a column's first), and keeps every column on the page.
#[test]
fn uneven_balance_keeps_paragraph_spacing_and_stays_on_the_page() {
    let spec = left_preset();
    let words = [140, 140, 140, 140, 140, 140];
    let reflow = WordReflow {
        words: words
            .iter()
            .enumerate()
            .map(|(i, &n)| (i as u32, n))
            .collect(),
    };
    let geom = a4();
    let mut pag = Paginator::with_default_bands(geom, None, None)
        .with_strict_watchdog(true)
        .with_reflow(&reflow);
    pag.set_section_columns(&spec, 1.0, false);
    for (i, &n) in words.iter().enumerate() {
        let para = word_paragraph(i as u32, 0..n, pag.column_width());
        pag.push_block(LayoutBlock::Paragraph(para), 6.0, 12.0);
    }
    pag.balance_current_section_columns();
    let pages = pag.finish();
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert_fragments_fit_their_columns(page);
    let layout = &page.decor.columns[0].layout;
    /* Per column: the bottom and paragraph id of its last fragment. Two
    fragments of ONE paragraph (the flow split it across the columns)
    stacked in one column continue without a gap. */
    let mut last: [Option<(f32, u32)>; 2] = [None, None];
    /* The space before the section's first paragraph is column 1's alone. */
    let tops = [6.0, 0.0];
    for p in paragraphs(page) {
        let col = layout.index_of_origin(p.origin.x);
        match last[col] {
            Some((bottom, id)) => {
                let gap = if id == p.source_paragraph_id {
                    0.0
                } else {
                    12.0
                };
                assert!(
                    approx(p.origin.y, bottom + gap),
                    "column {col}: a gap of {gap} is kept ({} after {bottom})",
                    p.origin.y
                );
            }
            None => assert!(
                approx(p.origin.y, tops[col]),
                "column {col} opens at the top"
            ),
        }
        last[col] = Some((p.origin.y + p.size.height, p.source_paragraph_id));
        assert!(
            p.origin.y + p.size.height <= geom.content_height(),
            "column {col} stays on the page"
        );
    }
    assert!(last.iter().all(Option::is_some), "both columns hold text");
    for (id, &n) in words.iter().enumerate() {
        assert_paragraph_tiles(&pages, id as u32, n);
    }
}
