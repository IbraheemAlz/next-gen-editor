//! The highlight of selected cells covers the cells whole, as in Word: one
//! box per cell and page, the very box a click resolves by, so a cell
//! without text shows that it is selected and no white is left between two.
//! Before, the highlight was as wide as the text, and a cell that went over
//! a page got one box from its first line to its last, across both pages.

use super::*;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn cell(blocks: Vec<engine::Block>) -> engine::TableCell {
    engine::TableCell {
        blocks,
        ..Default::default()
    }
}

fn texts(row: &[&str]) -> Vec<engine::TableCell> {
    row.iter().map(|t| cell(vec![para(t)])).collect()
}

fn table(rows: Vec<Vec<engine::TableCell>>) -> engine::Table {
    engine::Table {
        grid: vec![2000; 3],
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

/// `before`, the table, `after`.
fn engine(table: engine::Table) -> Engine {
    let mut doc = DocumentTree::new();
    doc.blocks.clear();
    doc.blocks.push_back(para("before"));
    doc.blocks.push_back(engine::Block::Table(table));
    doc.blocks.push_back(para("after"));
    tests::test_engine_with_doc(doc)
}

/// The path of `block` in the innermost of `cells`, the first of them a cell
/// of the body's block 1 and each further one of the table at block 1 of the
/// cell in front.
fn path(cells: &[(u32, u32)], block: u32) -> BridgeBlockPath {
    let mut steps = Vec::new();
    for &(row, col) in cells {
        steps.push(BridgePathStep::Block { idx: 1 });
        steps.push(BridgePathStep::Cell { row, col });
    }
    steps.push(BridgePathStep::Block { idx: block });
    BridgeBlockPath { steps }
}

fn at(cells: &[(u32, u32)]) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: path(cells, 0),
        offset: 0,
    }
}

/// What the reply says to highlight when the selection goes from `start` to
/// `end`.
fn highlight(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) -> Vec<BridgeRect> {
    let select = Command::SetSelection {
        range: BridgeLogicalRange {
            start,
            end: end.clone(),
        },
        caret: end,
    };
    match block_on(e.apply(select)) {
        Event::SelectionChanged { rects, .. } => rects,
        other => panic!("SetSelection: {other:?}"),
    }
}

/// The boxes of the cell that the first paragraph of `cells` stands in, one
/// per page, in whole pixels.
fn boxes(e: &Engine, cells: &[(u32, u32)]) -> Vec<BridgeRect> {
    let path = path(cells, 0);
    let mut out: Vec<BridgeRect> = Vec::new();
    for line in e.document_geometry().expect("geometry") {
        if line.path == path {
            let c = line.cells[cells.len() - 1];
            let [x0, y0, x1, y1] = [c.x0, c.y0, c.x1, c.y1].map(f32::round);
            let rect = BridgeRect {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
            };
            if !out.contains(&rect) {
                out.push(rect);
            }
        }
    }
    assert!(!out.is_empty(), "no line in cell {cells:?}");
    out
}

#[test]
fn selected_cells_are_covered_whole_and_touch_each_other() {
    let mut e = engine(table(vec![
        texts(&["a1", "", "a3"]),
        texts(&["b1", "b2\u{2028}second\u{2028}third", "b3"]),
        texts(&["c1", "c2", "c3"]),
    ]));
    let rects = highlight(&mut e, at(&[(0, 0)]), at(&[(1, 1)]));
    let want: Vec<BridgeRect> = [(0, 0), (0, 1), (1, 0), (1, 1)]
        .iter()
        .flat_map(|c| boxes(&e, &[*c]))
        .collect();
    assert_eq!(rects, want, "a1, the empty cell, b1, b2 and nothing else");
    let [a1, empty, b1, b2] = rects[..] else {
        panic!("four boxes: {rects:?}")
    };
    assert_eq!(a1.x + a1.w, empty.x, "no white between two columns");
    assert_eq!(a1.y + a1.h, b1.y, "nor between two rows");
    assert_eq!(b1.h, b2.h, "a short cell is as high as its row");
    assert!(b1.h > 2.0 * a1.h, "the row of three lines: {b1:?} {a1:?}");
}

#[test]
fn a_cell_that_goes_over_a_page_is_covered_on_both_pages() {
    let long = vec!["line"; 70].join("\u{2028}");
    let mut e = engine(table(vec![texts(&["short", &long, "x"])]));
    let geom = e.document_geometry().expect("geometry");
    let long_path = path(&[(0, 1)], 0);
    let lines: Vec<&LineGeom> = geom.iter().filter(|l| l.path == long_path).collect();
    let pages = boxes(&e, &[(0, 1)]);
    assert_eq!(pages.len(), 2, "70 lines on two pages: {pages:?}");
    let rects = highlight(&mut e, at(&[(0, 0)]), at(&[(0, 1)]));
    for page in &pages {
        assert!(rects.contains(page), "{page:?} in {rects:?}");
    }
    let (above, below) = (pages[0], pages[1]);
    assert!(
        above.y + above.h < below.y,
        "the gap between the pages is free"
    );
    for line in lines {
        let holds = |r: &&BridgeRect| line.y_top >= r.y - 1.0 && line.y_top < r.y + r.h;
        assert_eq!(pages.iter().filter(holds).count(), 1, "{}", line.y_top);
    }
}

#[test]
fn merged_and_mirrored_cells_are_covered_whole() {
    let merge = |text: &str, role| engine::TableCell {
        props: engine::CellProperties {
            v_merge: role,
            ..Default::default()
        },
        ..cell(vec![para(text)])
    };
    let row = |first: engine::TableCell, rest: &[&str]| {
        let mut cells = vec![first];
        cells.extend(texts(rest));
        cells
    };
    let mut t = table(vec![
        row(merge("m", engine::VMergeRole::Restart), &["a2", "a3"]),
        row(merge("", engine::VMergeRole::Continue), &["b2", "b3"]),
    ]);
    t.props.bidi_visual = true;
    let mut e = engine(t);
    let rects = highlight(&mut e, at(&[(0, 0)]), at(&[(1, 1)]));
    let [merged, a2, b2] = rects[..] else {
        panic!("three boxes: {rects:?}")
    };
    assert_eq!(merged.y, a2.y);
    assert_eq!(merged.y + merged.h, b2.y + b2.h, "over both of its rows");
    assert_eq!(a2.x + a2.w, merged.x, "the first column is the right one");
}

#[test]
fn a_table_in_a_cell_is_covered_by_the_cells_selected() {
    let inner = table(vec![texts(&["i1", "i2", "i3"])]);
    let host = cell(vec![para("host"), engine::Block::Table(inner), para("")]);
    let mut e = engine(table(vec![
        [vec![host], texts(&["a2", "a3"])].concat(),
        texts(&["b1", "b2", "b3"]),
    ]));
    /* Two cells of the table inside. */
    let rects = highlight(&mut e, at(&[(0, 0), (0, 0)]), at(&[(0, 0), (0, 1)]));
    let inside = [
        boxes(&e, &[(0, 0), (0, 0)])[0],
        boxes(&e, &[(0, 0), (0, 1)])[0],
    ];
    assert_eq!(rects, inside);
    /* Two cells of the outer one: the host once, whatever stands in it. */
    let rects = highlight(&mut e, at(&[(0, 0)]), at(&[(0, 1)]));
    assert_eq!(rects, [boxes(&e, &[(0, 0)])[0], boxes(&e, &[(0, 1)])[0]]);
    /* And so from the text above to the text below. */
    let rects = highlight(&mut e, bpos_top(0, 0), bpos_top(2, 2));
    let whole: Vec<BridgeRect> = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]
        .iter()
        .flat_map(|c| boxes(&e, &[*c]))
        .collect();
    assert_eq!(rects[1..rects.len() - 1], whole, "{rects:?}");
}
