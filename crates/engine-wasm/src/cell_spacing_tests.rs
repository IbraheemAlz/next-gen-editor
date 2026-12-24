//! Issue #623 — `<w:spacing w:before / w:after>` inside table cells.
//!
//! A cell stacked its paragraphs edge to edge: a table built on Word's
//! default template (Normal = 8 pt after) had visibly shorter rows than in
//! Word, and every page break below it drifted. A cell now follows the
//! body's rule — the larger of the previous paragraph's space-after and
//! the next one's space-before between two paragraphs (#826), the first
//! paragraph's
//! space-before under the cell's top padding, the last one's space-after
//! above its bottom padding — read from the paragraph the cell LAYS OUT
//! (its table style's layer folded in, #356), and the row height, the hit
//! bands, the caret, `vAlign`, a row cut at a page boundary, the table
//! cache and the PDF export all agree on it.

use super::*;
use table_cache::TABLE_CACHE_HITS;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// `text` with `before` / `after` pt of paragraph spacing.
fn spaced(text: &str, before: i32, after: i32) -> engine::Paragraph {
    let mut p = engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    };
    p.props.spacing.before_twips = before * 20;
    p.props.spacing.after_twips = after * 20;
    p.direct_overrides.spacing = p.props.spacing;
    p
}

fn cell_of(blocks: Vec<engine::Block>) -> engine::TableCell {
    engine::TableCell {
        blocks,
        ..Default::default()
    }
}

fn paras(ps: Vec<engine::Paragraph>) -> engine::TableCell {
    cell_of(ps.into_iter().map(engine::Block::Paragraph).collect())
}

fn table_of(rows: Vec<Vec<engine::TableCell>>) -> engine::Table {
    engine::Table {
        grid: vec![3000, 3000],
        rows: rows
            .into_iter()
            .map(|cells| engine::TableRow {
                cells,
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    }
}

/// `intro`, `table`, `outro` — the table is block 1.
fn doc_with(table: engine::Table) -> DocumentTree {
    let mut doc = DocumentTree::new();
    doc.blocks.clear();
    for b in [
        engine::Block::Paragraph(spaced("intro", 0, 0)),
        engine::Block::Table(table),
        engine::Block::Paragraph(spaced("outro", 0, 0)),
    ] {
        doc.blocks.push_back(b);
    }
    doc
}

fn cell_path(row: u32, col: u32, block: u32) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row, col },
            BridgePathStep::Block { idx: block },
        ],
    }
}

fn line<'g>(geom: &'g [LineGeom], path: &BridgeBlockPath) -> &'g LineGeom {
    geom.iter()
        .find(|l| &l.path == path)
        .unwrap_or_else(|| panic!("no geometry line for {path:?}"))
}

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.01, "{what}: got {got}, want {want}");
}

fn build(e: &Engine, scale: f32) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(scale, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn tables(pages: &[PageBox]) -> Vec<&TableBox> {
    pages
        .iter()
        .flat_map(|p| p.blocks.iter().filter_map(LayoutBlock::as_table))
        .collect()
}

/// The issue's acceptance: `one` (24 pt after) and `two` (36 pt before)
/// sit 36 pt apart, as in the body, and the row grows by the spacing —
/// the first paragraph's space-before and the last one's space-after
/// included (Word applies both inside a cell).
#[test]
fn cell_paragraphs_keep_their_spacing_and_the_row_grows_by_it() {
    let table = table_of(vec![vec![
        paras(vec![spaced("one", 12, 24), spaced("two", 36, 6)]),
        paras(vec![spaced("beside", 0, 0)]),
    ]]);
    let mut e = tests::test_engine_with_doc(doc_with(table));
    let s = e.scale();
    let geom = e.document_geometry().expect("geometry");
    let one = line(&geom, &cell_path(0, 0, 0));
    let two = line(&geom, &cell_path(0, 0, 1));
    let beside = line(&geom, &cell_path(0, 1, 0));
    let cell = *one.cells.last().expect("cell");
    near(two.y_top - (one.y_top + one.height), 36.0 * s, "the gap");
    near(one.y_top - cell.y0, 12.0 * s, "above the first paragraph");
    near(
        cell.y1 - (two.y_top + two.height),
        6.0 * s,
        "below the last paragraph",
    );
    near(
        cell.y1 - cell.y0,
        one.height + two.height + 54.0 * s,
        "the row height",
    );
    /* The neighbour starts at the cell top: it has no space-before. */
    near(beside.y_top, cell.y0, "the unspaced neighbour");
    /* What follows the table moved down with the row. */
    let outro = line(&geom, &BridgeBlockPath::top(2));
    near(outro.y_top, cell.y1, "the paragraph under the table");

    /* Issue #572 — the gap belongs to its paragraphs: the upper 24 pt to
    `one` (its space-after), the 12 pt under it to `two` (what its
    space-before adds);
    the cell's own edges to its first / last line. */
    near(one.band_top, cell.y0, "first line's band top");
    near(
        one.band_bottom,
        one.y_top + one.height + 24.0 * s,
        "one's band",
    );
    near(two.band_top, two.y_top - 12.0 * s, "two's band");
    near(two.band_bottom, cell.y1, "last line's band bottom");
    let gap = one.y_top + one.height;
    let x = one.slots[0].x + 1.0;
    let (one_top, two_top, two_h) = (one.y_top, two.y_top, two.height);
    for (dy, block) in [(20.0, 0), (28.0, 1)] {
        let evt = apply(
            &mut e,
            Command::PlaceCaretAtPoint {
                page: 0,
                at: BridgePoint { x, y: gap + dy * s },
            },
        );
        let Event::SelectionChanged { range, caret, .. } = evt else {
            panic!("expected SelectionChanged");
        };
        assert_eq!(range.start.path, cell_path(0, 0, block), "{dy} pt in");
        /* The caret is drawn on the text, not in the gap. */
        let (top, h) = if block == 0 {
            (one_top, gap - one_top)
        } else {
            (two_top, two_h)
        };
        assert!(
            caret.y >= top - 0.01 && caret.y + caret.h <= top + h + 0.01,
            "{caret:?} vs {top} + {h}"
        );
    }
}

/// The spacing between two paragraphs is the body's, whatever the pair.
#[test]
fn the_cell_gap_equals_the_body_gap() {
    for (after, before) in [(8, 0), (0, 10), (24, 24), (6, 18), (18, 6), (0, 0)] {
        let pair = || vec![spaced("one", 0, after), spaced("two", before, 0)];
        let mut doc = doc_with(table_of(vec![vec![paras(pair())]]));
        for p in pair() {
            doc.blocks.push_back(engine::Block::Paragraph(p));
        }
        let e = tests::test_engine_with_doc(doc);
        let geom = e.document_geometry().expect("geometry");
        let gap = |a: &BridgeBlockPath, b: &BridgeBlockPath| {
            let (a, b) = (line(&geom, a), line(&geom, b));
            b.y_top - (a.y_top + a.height)
        };
        near(
            gap(&cell_path(0, 0, 0), &cell_path(0, 0, 1)),
            gap(&BridgeBlockPath::top(3), &BridgeBlockPath::top(4)),
            &format!("after {after} + before {before}"),
        );
    }
}

/// A nested table is a block of the cell like any other: the paragraph
/// above it keeps its space-after, the one below its space-before.
#[test]
fn a_nested_table_sits_between_its_neighbours_spacing() {
    let inner = table_of(vec![vec![paras(vec![spaced("inner", 0, 0)])]]);
    let host = cell_of(vec![
        engine::Block::Paragraph(spaced("above", 0, 10)),
        engine::Block::Table(inner),
        engine::Block::Paragraph(spaced("below", 14, 0)),
    ]);
    let e = tests::test_engine_with_doc(doc_with(table_of(vec![vec![host]])));
    let s = e.scale();
    let geom = e.document_geometry().expect("geometry");
    let mut inner_path = cell_path(0, 0, 1);
    inner_path.steps.extend([
        BridgePathStep::Cell { row: 0, col: 0 },
        BridgePathStep::Block { idx: 0 },
    ]);
    let above = line(&geom, &cell_path(0, 0, 0));
    let inner = line(&geom, &inner_path);
    let below = line(&geom, &cell_path(0, 0, 2));
    let inner_cell = *inner.cells.last().expect("inner cell");
    near(
        inner_cell.y0 - (above.y_top + above.height),
        10.0 * s,
        "above the nested table",
    );
    near(below.y_top - inner_cell.y1, 14.0 * s, "below it");
}

/// `<w:vAlign>` positions the cell's content WITH its spacing: a
/// bottom-aligned cell keeps the last paragraph's space-after above the
/// bottom edge, a centred one splits the slack evenly around the whole.
#[test]
fn v_align_counts_the_spacing_as_content() {
    let aligned = |v_align| {
        let mut c = paras(vec![spaced("short", 4, 10)]);
        c.props.v_align = v_align;
        c
    };
    let tall = paras((0..6).map(|i| spaced(&format!("t{i}"), 0, 0)).collect());
    let mut t = table_of(vec![vec![
        aligned(engine::VerticalAlign::Center),
        aligned(engine::VerticalAlign::Bottom),
        tall,
    ]]);
    t.grid = vec![2000, 2000, 2000];
    let e = tests::test_engine_with_doc(doc_with(t));
    let s = e.scale();
    let geom = e.document_geometry().expect("geometry");
    let centre = line(&geom, &cell_path(0, 0, 0));
    let bottom = line(&geom, &cell_path(0, 1, 0));
    let cell = *bottom.cells.last().expect("cell");
    near(
        cell.y1 - (bottom.y_top + bottom.height),
        10.0 * s,
        "bottom-aligned",
    );
    let slack = (cell.y1 - cell.y0) - (centre.height + 14.0 * s);
    near(
        centre.y_top - cell.y0,
        slack / 2.0 + 4.0 * s,
        "centre-aligned",
    );
}

/// Word's "Table Grid" sets `after = 0` in its paragraph layer, so a
/// Table Grid table on the default template (docDefaults 8 pt after) gains
/// nothing, while the same table without the style does: the spacing is
/// read from the paragraph the cell lays out, never from the model's
/// `props`.
#[test]
fn the_table_style_layer_decides_the_cell_spacing() {
    let doc = format_docx::read_docx(&format_docx::test_fixtures::table_grid_docx())
        .expect("read")
        .document;
    let after = |doc: &DocumentTree| {
        let body = doc
            .blocks
            .iter()
            .find_map(|b| match b {
                engine::Block::Paragraph(p) => Some(p.props.spacing.after_twips),
                engine::Block::Table(_) => None,
            })
            .expect("a body paragraph");
        assert_eq!(body, 160, "the fixture is on Word's default template");
        let e = tests::test_engine_with_doc(doc.clone());
        let pages = build(&e, 1.0);
        let t = tables(&pages)[0];
        let row = &t.rows[0];
        let cell = &row.cells[0];
        let content: f32 = cell.content.iter().map(|b| b.size().height).sum();
        row.size.height - content - cell.padding_top - cell.padding_bottom
    };
    near(after(&doc), 0.0, "Table Grid: after = 0");
    let mut plain = doc;
    plain.table_styles.clear();
    near(after(&plain), 8.0, "no table style: Normal's 8 pt");
}

/// A row cut at a page boundary: the parts keep every gap between two
/// paragraphs that stay together, the continuation opens at the cell's
/// top (the 12 pt after above the break are more than the 6 before its first
/// paragraph asks for, issue #821), and nothing crosses the page's content
/// box.
#[test]
fn a_spaced_row_splits_across_pages_like_the_body() {
    let n = 60usize;
    let table = table_of(vec![vec![
        paras((0..n).map(|i| spaced(&format!("p{i}"), 6, 12)).collect()),
        paras(vec![spaced("beside", 0, 0)]),
    ]]);
    let mut e = tests::test_engine_with_doc(doc_with(table));
    e.layout_cfg.as_mut().expect("cfg").scale = 1.0;
    let pages = build(&e, 1.0);
    let content_h = pages[0].size.height - pages[0].margins.top - pages[0].margins.bottom;
    let parts = tables(&pages);
    assert!(parts.len() >= 2, "the row crosses a page");
    let mut next = 0usize;
    for (k, t) in parts.iter().enumerate() {
        assert_eq!(t.rows.len(), 1);
        let row = &t.rows[0];
        let cell = &row.cells[0];
        assert_eq!(cell.content_offset as usize, next, "part {k}");
        let first = &cell.content[0];
        near(
            first.origin().y,
            if k == 0 { 6.0 } else { 0.0 },
            &format!("part {k} opens"),
        );
        for w in cell.content.windows(2) {
            let bottom = w[0].origin().y + w[0].size().height;
            near(w[1].origin().y - bottom, 12.0, &format!("part {k} gap"));
        }
        let last = cell.content.last().expect("content");
        let bottom = last.origin().y + last.size().height;
        assert!(
            bottom <= row.size.height + 0.01 && t.origin.y + t.size.height <= content_h + 0.01,
            "part {k}: {bottom} in {} at {}",
            row.size.height,
            t.origin.y
        );
        if k + 1 == parts.len() {
            near(row.size.height, bottom + 12.0, "the last space-after");
        }
        next += cell.content.len();
    }
    assert_eq!(next, n, "every paragraph is placed once");
}

/// The table cache (#379): a spacing edit re-lays the table, undo returns
/// to the first layout, and a warm repaint is a verified hit equal to the
/// cold one.
#[test]
fn a_spacing_edit_relays_the_cached_table() {
    let _strict = StrictLayoutNotes::on();
    let table = |after| {
        table_of(vec![vec![paras(vec![
            spaced("one", 0, after),
            spaced("two", 0, 0),
        ])]])
    };
    let mut e = tests::test_engine_with_doc(doc_with(table(0)));
    let height = |e: &Engine| tables(&build(e, 1.0))[0].size.height;
    let flat = height(&e);
    e.undo.push(doc_with(table(20)));
    let spaced_h = height(&e);
    near(spaced_h - flat, 20.0, "20 pt after");
    TABLE_CACHE_HITS.with(|n| n.set(0));
    near(height(&e), spaced_h, "warm");
    assert_eq!(TABLE_CACHE_HITS.with(std::cell::Cell::get), 1);
    apply(&mut e, Command::Undo);
    near(height(&e), flat, "undone");
}

/// The verified hit (#87 / #379) sees the spacing: a stale box whose cell
/// paragraph sits at another space-after is dropped and re-laid.
#[test]
fn a_stale_cached_cell_spacing_is_detected() {
    let e = tests::test_engine_with_doc(doc_with(table_of(vec![vec![paras(vec![
        spaced("one", 0, 20),
        spaced("two", 0, 0),
    ])]])));
    let fresh = tables(&build(&e, 1.0))[0].size.height;
    e.layout_cache.borrow_mut().tables.poison_boxes(|t| {
        for b in &mut t.rows[0].cells[0].content {
            if let LayoutBlock::Paragraph(p) = b {
                p.flow.space_after = 0.0;
                p.flow.space_before = 0.0;
            }
        }
    });
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    near(tables(&pages)[0].size.height, fresh, "re-laid");
    assert!(
        info.degradations
            .iter()
            .any(|d| d.reason == LayoutDegradeReason::TableCacheMismatch),
        "{:?}",
        info.degradations
    );
}
