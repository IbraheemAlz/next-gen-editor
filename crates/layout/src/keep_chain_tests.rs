//! Issue #1310 — the last row of a table that keeps with the next one stays
//! with the text below the table. Lines are 16 pt high, a page has 43 of them.

use super::tests::{
    a4_geometry, cell_lines, fake_band_tall, fake_note_bodies, fake_paragraph,
    fake_paragraph_with_footnote_ref_on_line, fake_row, table_of, tables_on,
};
use super::*;

const LINE: f32 = 16.0;

/// `n` rows of one line, those `keep`ing keep with the next one. The first
/// `headings` are heading rows.
fn rows(n: usize, headings: usize, keep: impl Fn(usize) -> bool) -> Vec<TableRowBox> {
    let row = |r: usize| {
        let mut row = fake_row(1, LINE, r < headings);
        row.keep_next = keep(r);
        row
    };
    (0..n).map(row).collect()
}

fn text(lines: usize) -> LayoutBlock {
    LayoutBlock::Paragraph(fake_paragraph(lines, LINE))
}

/// `lines` lines, the table, and a paragraph of `below` lines.
fn lay_out(lines: usize, rows: Vec<TableRowBox>, below: LayoutBlock) -> Vec<PageBox> {
    let pag = Paginator::with_default_bands(a4_geometry(), None, None);
    lay_out_in(pag, lines, rows, below)
}

fn lay_out_in(
    mut pag: Paginator<'_>,
    lines: usize,
    rows: Vec<TableRowBox>,
    below: LayoutBlock,
) -> Vec<PageBox> {
    for _ in 0..lines {
        pag.push_block(text(1), 0.0, 0.0);
    }
    pag.push_block(LayoutBlock::Table(table_of(rows)), 0.0, 0.0);
    pag.push_block(below, 0.0, 0.0);
    let (pages, notes) = pag.finish_with_notes();
    assert!(notes.is_empty(), "{notes:?}");
    pages
}

/// The rows on a page by their number in the table, copies of heading rows
/// left out, and how many lines of text stand below the last of them.
fn shown(page: &PageBox) -> (Vec<u32>, usize) {
    let rows = tables_on(page).into_iter().flat_map(|t| &t.rows);
    let own = rows.filter(|r| !r.repeated).map(|r| r.source_row).collect();
    let last = page.blocks.iter().rposition(|b| b.as_table().is_some());
    let below = page.blocks[last.map_or(0, |i| i + 1)..].iter();
    let lines = below.filter_map(LayoutBlock::as_paragraph);
    (own, lines.map(|p| p.lines.len()).sum())
}

/// Nothing on a page lies over the next block, and all of it ends on the page.
fn stands_in_order(pages: &[PageBox]) {
    for page in pages {
        let mut y = 0.0;
        for b in &page.blocks {
            assert!(b.origin().y >= y - 0.01, "{} above {y}", b.origin().y);
            y = b.origin().y + b.size().height;
        }
        assert!(y <= a4_geometry().content_height() + 0.01, "{y}");
    }
}

#[test]
fn the_last_row_goes_on_with_the_paragraph_below_the_table() {
    /* Rows 0 to 42 fill the page, "Source: ..." finds no line there. */
    let alone = lay_out(0, rows(43, 0, |_| false), text(1));
    assert_eq!(shown(&alone[0]), (Vec::from_iter(0..43), 0));
    assert_eq!(shown(&alone[1]), (vec![], 1));
    let kept = lay_out(0, rows(43, 0, |r| r == 42), text(1));
    assert_eq!(kept.len(), 2);
    assert_eq!(shown(&kept[0]), (Vec::from_iter(0..42), 0));
    assert_eq!(shown(&kept[1]), (vec![42], 1));
    /* The row opens the page and the text stands below it. */
    let ys: Vec<f32> = kept[1].blocks.iter().map(|b| b.origin().y).collect();
    assert_eq!(ys, [0.0, LINE]);
    stands_in_order(&kept);
}

/// So do the rows in front of it that keep with the next one, under copies of
/// the heading rows.
#[test]
fn the_rows_that_keep_go_on_together_under_the_heading_rows() {
    let pages = lay_out(3, rows(40, 1, |r| r > 36), text(2));
    assert_eq!(shown(&pages[0]), (Vec::from_iter(0..37), 0));
    assert_eq!(shown(&pages[1]), (vec![37, 38, 39], 2));
    let below = &tables_on(&pages[1])[0].rows;
    assert!(below[0].repeated && below[0].header);
    assert_eq!(below[0].source_row, 0);
    stands_in_order(&pages);
}

/// "Keep with next" on all rows keeps the table, the caption above it that
/// says so too and the source below it on one page.
#[test]
fn a_table_whose_rows_all_keep_goes_on_whole() {
    let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
    pag.push_block(text(32), 0.0, 0.0);
    let mut caption = fake_paragraph(1, LINE);
    caption.keep_next = true;
    pag.push_block(LayoutBlock::Paragraph(caption), 0.0, 0.0);
    let table = table_of(rows(10, 1, |_| true));
    pag.push_block(LayoutBlock::Table(table), 0.0, 0.0);
    pag.push_block(text(1), 0.0, 0.0);
    let (pages, notes) = pag.finish_with_notes();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(pages[0].blocks.len(), 1);
    assert_eq!(pages[1].blocks.len(), 3);
    assert_eq!(shown(&pages[1]), (Vec::from_iter(0..10), 1));
    stands_in_order(&pages);
}

/// The paragraph below asks for the lines it can begin a page with: two under
/// widow control, all of them where they are to stay together.
#[test]
fn the_rows_wait_for_the_first_lines_of_the_text() {
    let below = |widow: bool, keep_lines: bool| {
        let mut p = fake_paragraph(5, LINE);
        p.flow.widow_control = widow;
        p.flow.keep_lines = keep_lines;
        /* One line is left below the table. */
        let pages = lay_out(0, rows(42, 0, |r| r == 41), LayoutBlock::Paragraph(p));
        stands_in_order(&pages);
        [shown(&pages[0]), shown(&pages[1])].map(|(rows, lines)| (rows.len(), lines))
    };
    assert_eq!(below(false, false), [(42, 1), (0, 4)]);
    assert_eq!(below(true, false), [(41, 0), (1, 5)]);
    assert_eq!(below(false, true), [(41, 0), (1, 5)]);
}

/// No page holds a run of rows with the text below it: they are no chain, and
/// no page is left short for them.
#[test]
fn more_rows_than_a_page_holds_with_the_text_are_released() {
    for n in [43, 50, 86, 200] {
        let loose = lay_out(0, rows(n, 0, |_| false), text(1));
        let kept = lay_out(0, rows(n, 0, |_| true), text(1));
        let lines = |pages: &[PageBox]| pages.iter().map(shown).collect::<Vec<_>>();
        assert_eq!(kept.len(), loose.len(), "{n}");
        assert_eq!(lines(&kept), lines(&loose), "{n}");
        stands_in_order(&kept);
    }
}

/// So is what a page does not hold because its header is higher than its
/// margin: 39 lines have room below this one, not 43.
#[test]
fn a_high_header_leaves_the_rows_less_room() {
    let below = || {
        let mut p = fake_paragraph(5, LINE);
        p.flow.widow_control = true;
        LayoutBlock::Paragraph(p)
    };
    let high = || Some(fake_band_tall(9, 100.0));
    let everywhere = || Paginator::with_default_bands(a4_geometry(), high(), None);
    let lines = |pages: &[PageBox]| pages.iter().map(shown).collect::<Vec<_>>();
    /* 38 rows and two lines of the text. */
    let pages = lay_out_in(everywhere(), 1, rows(38, 0, |_| true), below());
    assert_eq!(lines(&pages), [(Vec::from_iter(0..38), 0), (vec![], 5)]);
    /* 42 rows (issue #156). */
    let pages = lay_out_in(everywhere(), 1, rows(42, 0, |_| true), text(1));
    let parts = [(Vec::from_iter(0..38), 0), (Vec::from_iter(38..42), 1)];
    assert_eq!(lines(&pages), parts);
    /* The letterhead of the first page takes nothing from the next one. */
    let first = HeaderBands {
        first: high(),
        ..Default::default()
    };
    let pag = Paginator::new(a4_geometry(), first, HeaderBands::default(), true, false);
    let pages = lay_out_in(pag, 1, rows(38, 0, |_| true), below());
    assert_eq!(lines(&pages), [(vec![], 1), (Vec::from_iter(0..38), 5)]);
}

/// Every line stands on one page, whatever keeps and wherever the table
/// begins; and a move is made once.
#[test]
fn no_row_is_lost_or_doubled() {
    for above in 0..44 {
        for n in [1, 2, 5, 40, 70, 130] {
            for kept in [0, 1, 3, 200] {
                let pages = lay_out(above, rows(n, 1, |r| r + kept >= n), text(1));
                let all: Vec<u32> = pages.iter().flat_map(|p| shown(p).0).collect();
                assert_eq!(all, Vec::from_iter(0..n as u32), "{above} {n} {kept}");
                assert!(pages.iter().all(|p| !p.blocks.is_empty()));
                stands_in_order(&pages);
            }
        }
    }
}

/// The break goes between rows that a merged cell ties together too.
#[test]
fn a_merged_cell_goes_on_beside_the_row_that_moved() {
    let merged = |lines: usize| {
        let mut rows = rows(43, 0, |r| r == 42);
        for (r, row) in rows.iter_mut().enumerate().skip(40) {
            let mut cell = row.cells[0].clone();
            cell.origin.x = 100.0;
            cell.grid_col = 1;
            cell.v_merge = match r {
                40 => engine::VMergeRole::Restart,
                _ => engine::VMergeRole::Continue,
            };
            let text = if r == 40 { lines } else { 0 };
            cell.content = vec![LayoutBlock::Paragraph(fake_paragraph(text, LINE))];
            row.cells.push(cell);
        }
        recompute_vmerge_spans(&mut rows);
        lay_out(0, rows, text(1))
    };
    /* Three lines beside three rows: two stay, one goes on with its row. */
    let pages = merged(3);
    assert_eq!(shown(&pages[0]).0.len(), 42);
    assert_eq!(shown(&pages[1]), (vec![42], 1));
    let below = &tables_on(&pages[1])[0].rows[0];
    assert_eq!(below.cells[1].v_merge, engine::VMergeRole::Restart);
    assert_eq!(below.cells[1].content_of, Some((40, 1)));
    assert_eq!(cell_lines(below), 2);
    assert_eq!(cell_lines(&tables_on(&pages[0])[0].rows[40]), 3);
}

/// The note of a row that moved stands on the page of the row.
#[test]
fn a_note_goes_with_its_row() {
    let mut rows = rows(41, 0, |r| r == 40);
    rows[40].cells[0].content = vec![LayoutBlock::Paragraph(
        fake_paragraph_with_footnote_ref_on_line(7, 0, 1, LINE),
    )];
    let mut pag = Paginator::with_default_bands(a4_geometry(), None, None)
        .with_note_bodies(fake_note_bodies(&[(7, 1, 14.0)]));
    pag.push_block(LayoutBlock::Table(table_of(rows)), 0.0, 0.0);
    let mut together = fake_paragraph(3, LINE);
    together.flow.keep_lines = true;
    pag.push_block(LayoutBlock::Paragraph(together), 0.0, 0.0);
    let pages = pag.finish();
    let ids = |page: &PageBox| Vec::from_iter(page.footnotes.entries.iter().map(|e| e.id));
    assert_eq!(shown(&pages[0]), (Vec::from_iter(0..40), 0));
    assert_eq!(shown(&pages[1]), (vec![40], 3));
    assert_eq!([ids(&pages[0]), ids(&pages[1])], [vec![], vec![7]]);
}

/// The next column is as good as the next page.
#[test]
fn the_last_row_goes_to_the_next_column() {
    let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
    pag.set_columns(2, 20.0);
    pag.push_block(
        LayoutBlock::Table(table_of(rows(43, 0, |r| r == 42))),
        0.0,
        0.0,
    );
    pag.push_block(text(1), 0.0, 0.0);
    pag.push_block(text(43), 0.0, 0.0);
    let pages = pag.finish();
    let parts = tables_on(&pages[0]);
    let place = |t: &TableBox| (t.rows.len(), t.origin.y);
    assert_eq!(
        parts.iter().map(|t| place(t)).collect::<Vec<_>>(),
        [(42, 0.0), (1, 0.0)]
    );
    assert!(parts[1].origin.x > parts[0].origin.x);
}
