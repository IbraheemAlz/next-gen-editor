//! Issue #1056 — the columns of a section that ends on its page, end to end
//! from a `.docx`: a paragraph and a table are cut where the columns become
//! even, and a click, the caret and what is typed reach both parts.

use super::shared_page_tests::{
    CONTINUOUS, INCH, LETTER, apply, build, caret_at, open, places, sect,
};
use super::*;

const COLUMNS: &str = "<w:cols w:num=\"2\" w:space=\"720\"/>";
/// The left edges of the two columns, 216 wide each.
const FIRST: f32 = 72.0;
const SECOND: f32 = 324.0;

/// `lines` in two columns, `after` below them in one.
fn columns(lines: &[&str], after: &[&str]) -> Engine {
    open(&[
        (sect("", LETTER, INCH, COLUMNS), lines),
        (sect(CONTINUOUS, LETTER, INCH, ""), after),
    ])
}

fn words(n: usize) -> String {
    let word = |i: usize| format!("word{i:03}");
    (0..n).map(word).collect::<Vec<_>>().join(" ")
}

/// Which block every piece on the page belongs to.
fn owners(e: &Engine) -> Vec<Vec<u32>> {
    let (pages, _, paths, _) = e.build_pages(1.0, false, None).expect("layout");
    assert_eq!(pages.len(), paths.len());
    let block = |p: &EngineBlockPath| match p.steps[..] {
        [engine::PathStep::Block(i)] => i,
        _ => panic!("a block of the body: {p:?}"),
    };
    pages
        .iter()
        .zip(&paths)
        .map(|(page, paths)| {
            assert_eq!(page.blocks.len(), paths.len());
            paths.iter().map(block).collect()
        })
        .collect()
}

#[test]
fn a_paragraph_is_cut_and_edited_in_both_columns() {
    let long = words(60);
    let mut e = columns(&[&long], &["after"]);
    let pages = build(&e);
    assert_eq!(owners(&e), [[0, 0, 1]]);
    let page = &pages[0];
    let at = places(page);
    assert_eq!((at[0], at[1]), ((FIRST, 0.0), (SECOND, 0.0)));
    let [left, right] = [0, 1].map(|i| page.blocks[i].as_paragraph().expect("text"));
    let (n, m) = (left.lines.len(), right.lines.len());
    assert!(n == m || n == m + 1, "{n} + {m} lines");
    assert!(n > 5);
    /* The next section starts right below the fuller column. */
    assert_eq!(at[2], (FIRST, left.size.height));

    /* The end of the second line of each part. */
    let cut = left.lines[n - 1]
        .runs
        .iter()
        .map(|r| r.source_range.end)
        .max()
        .expect("text");
    let line = left.lines[1].origin.y + 6.0;
    let first = caret_at(&mut e, FIRST + 214.0, 72.0 + line);
    let second = caret_at(&mut e, SECOND + 214.0, 72.0 + line);
    assert!(first.0.offset < cut && second.0.offset > cut);
    assert!(first.1.x > FIRST && first.1.x < FIRST + 216.0);
    assert!(second.1.x > SECOND && second.1.x < SECOND + 216.0);
    assert_eq!(first.1.y, second.1.y);

    /* What is typed lands there, and the columns stay even. */
    apply(
        &mut e,
        Command::InsertText {
            at: Some(second.0.clone()),
            text: format!("{} ", words(12)),
        },
    );
    let text = &e.undo.current().blocks[0].as_paragraph().unwrap().text;
    assert_eq!(
        text[second.0.offset as usize..][..15],
        *"word000 word001",
        "typed at the click"
    );
    let pages = build(&e);
    let counts = [0, 1].map(|i| pages[0].blocks[i].as_paragraph().unwrap().lines.len());
    assert!(counts[0] - counts[1] <= 1 && counts[0] > n, "{counts:?}");
    assert_eq!(owners(&e), [[0, 0, 1]]);
}

/// Three paragraphs and what follows: the pieces of the one in the middle are
/// both its own.
#[test]
fn every_piece_belongs_to_its_paragraph() {
    let (short, long) = (words(9), words(60));
    let e = columns(&[&short, &long, &short], &["after"]);
    assert_eq!(owners(&e), [[0, 1, 1, 2, 3]]);
    /* Over more than one page: the first one is full, the last one even. */
    let huge = words(500);
    let e = columns(&[&short, &huge], &["after"]);
    let owners = owners(&e);
    assert_eq!(owners.len(), 2);
    assert_eq!(owners, [vec![0, 1, 1], vec![1, 1, 2]]);
    let pages = build(&e);
    let at = places(&pages[1]);
    assert_eq!((at[0], at[1]), ((FIRST, 0.0), (SECOND, 0.0)));
}

/// A table is cut between rows; a click in the part of the second column is
/// in that row's cell.
#[test]
fn a_table_is_cut_and_clicked_in_both_columns() {
    let mut doc = columns(&["x"], &["after"]).undo.current().clone();
    let cell = |row: usize, col: usize| engine::TableCell {
        blocks: vec![engine::Block::Paragraph(engine::Paragraph {
            text: format!("r{row}c{col}"),
            ..Default::default()
        })],
        ..Default::default()
    };
    let row = |row: usize| engine::TableRow {
        cells: vec![cell(row, 0), cell(row, 1)],
        ..Default::default()
    };
    doc.blocks.push_front(engine::Block::Table(engine::Table {
        grid: vec![2000, 2000],
        rows: (0..8).map(row).collect(),
        ..Default::default()
    }));
    let mut e = tests::test_engine_with_doc(doc);
    let cfg = e.layout_cfg.as_mut().expect("a layout");
    (cfg.scale, cfg.base_scale, cfg.zoom) = (1.0, 1.0, 1.0);
    let pages = build(&e);
    assert_eq!(owners(&e), [[0, 0, 1, 2]]);
    let rows = |i: usize| match &pages[0].blocks[i] {
        LayoutBlock::Table(t) => t.rows.len(),
        LayoutBlock::Paragraph(_) => panic!("a table"),
    };
    /* The line behind the table is in the second column too. */
    assert_eq!((rows(0), rows(1)), (5, 3));
    let row = pages[0].blocks[0].size().height / 5.0;
    for (x, index) in [(FIRST, 1), (SECOND, 6)] {
        let (pos, caret) = caret_at(&mut e, x + 10.0, 72.0 + 1.5 * row);
        let steps = &pos.path.steps;
        assert!(
            matches!(steps[1], BridgePathStep::Cell { row, col: 0, .. } if row == index),
            "{steps:?}"
        );
        assert!((x..x + 30.0).contains(&caret.x), "{caret:?}");
    }
}
