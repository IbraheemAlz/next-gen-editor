//! Issue #796 — a long table whose rows wait outside the flow until a page
//! comes to them stands on its pages as one that is in the flow with all of
//! its rows.

use super::table_rest::WHOLE_TABLES;
use super::tests::{fake_note_bodies, fake_paragraph_with_footnote_ref};
use super::*;
use crate::boxes::{TableCellBox, TableRowBox};
use crate::fit_merged_cells;
use crate::table_split_tests::{cell, row};
use engine::VMergeRole;

/// The footnotes of a document: id, lines, their height.
type Notes = Vec<(u32, usize, f32)>;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        ((self.0 >> 33) as usize) % n
    }
}

/// Let one of the lines of `cell` refer to a footnote that joins `notes`.
fn refer(cell: &mut TableCellBox, notes: &mut Notes, rng: &mut Rng) {
    let Some(LayoutBlock::Paragraph(p)) = cell.content.first_mut() else {
        return;
    };
    let id = notes.len() as u32 + 1;
    notes.push((id, 1 + rng.below(6), 14.0));
    let mark = fake_paragraph_with_footnote_ref(id, 1, 16.0);
    let at = rng.below(p.lines.len());
    p.lines[at].runs.extend(mark.lines[0].runs.last().cloned());
}

/// A table of two or three columns, some of its cells merged downwards, some
/// rows taller than a page, some that may not be cut, some with footnotes.
fn table(rng: &mut Rng, rows: usize, notes: &mut Notes) -> TableBox {
    let columns = 2 + rng.below(2);
    let headers = rng.below(3);
    let mut open = vec![0usize; columns];
    let mut out: Vec<TableRowBox> = Vec::new();
    for r in 0..rows {
        let cells: Vec<TableCellBox> = (0..columns)
            .map(|c| {
                let lines = match rng.below(60) {
                    0 => 45,
                    1..=5 => 12,
                    n => 1 + n % 3,
                };
                let mut paras = vec![(lines, 0.0, 4.0)];
                if rng.below(4) == 0 {
                    paras.push((2, 6.0, 0.0));
                }
                let mut b = cell(&paras, 0.0);
                if open[c] > 0 {
                    open[c] -= 1;
                    b.v_merge = VMergeRole::Continue;
                    b.content.clear();
                } else if r >= headers && rng.below(9) == 0 {
                    open[c] = 1 + rng.below(6);
                    b.v_merge = VMergeRole::Restart;
                }
                if rng.below(30) == 0 {
                    refer(&mut b, notes, rng);
                }
                b
            })
            .collect();
        let mut b = row(cells);
        b.header = r < headers || rng.below(12) == 0;
        b.cant_split = rng.below(8) == 0;
        b.keep_next = rng.below(4) == 0;
        b.source_row = r as u32;
        b.border_opening = 0.5;
        b.border_closing = 0.75;
        out.push(b);
    }
    fit_merged_cells(&mut out);
    recompute_vmerge_spans(&mut out);
    close_last_row(&mut out, &engine::CellBorders::default());
    let mut table = TableBox::default();
    table.size.width = 200.0;
    table.size.height = restack_rows(&mut out);
    table.columns = vec![100.0; columns];
    table.rows = out;
    table
}

fn geometry(page: f32) -> PageGeometry {
    PageGeometry {
        width: 300.0,
        height: page,
        margins: Margins {
            top: 20.0,
            right: 20.0,
            bottom: 20.0,
            left: 20.0,
        },
        header_offset: 10.0,
        footer_offset: 10.0,
        exact: Default::default(),
    }
}

fn paginate(blocks: &[LayoutBlock], page: f32, notes: &Notes) -> (Vec<PageBox>, String) {
    let mut pag = Paginator::new(
        geometry(page),
        Default::default(),
        Default::default(),
        false,
        false,
    )
    .with_note_bodies(fake_note_bodies(notes));
    for b in blocks {
        pag.push_block(b.clone(), 0.0, 0.0);
    }
    let (pages, notes) = pag.finish_with_notes();
    (pages, format!("{notes:?}"))
}

/// Whether a reader sees something of the rows of each table on `page`, beside
/// the copies of its heading rows (issue #157).
fn shows_its_rows(page: &PageBox) -> bool {
    let mut tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
    tables.all(|t| {
        let mut rows = t.rows.iter().filter(|row| !row.repeated);
        let shows = |c: &TableCellBox| {
            c.v_merge != VMergeRole::Continue && crate::table_split::shows(&c.content)
        };
        rows.any(|row| row.cells.iter().any(shows))
    })
}

/// In one column; what is filled again keeps its table whole.
#[test]
fn the_rows_behind_the_page_wait() {
    for (columns, waits) in [(1, true), (2, false)] {
        let mut pag = Paginator::with_default_bands(geometry(200.0), None, None);
        pag.set_columns(columns, 20.0);
        let mut block = LayoutBlock::Table(table(&mut Rng(1), 500, &mut Notes::new()));
        pag.table_comes(&mut block);
        let LayoutBlock::Table(t) = &block else {
            unreachable!()
        };
        assert_eq!(t.rows.len() < 100, waits, "{columns}: {}", t.rows.len());
        assert_eq!(t.rows.len() == 500, !waits, "{columns}");
    }
}

#[test]
fn rows_that_wait_stand_where_they_would_in_the_flow() {
    let (mut pages, mut noted) = (0, 0);
    for seed in 0..60 {
        let mut rng = Rng(seed);
        let long = 70 + rng.below(200);
        let mut notes = Notes::new();
        let blocks: Vec<LayoutBlock> = [long, 3, long]
            .map(|n| LayoutBlock::Table(table(&mut rng, n, &mut notes)))
            .into();
        let page = 150.0 + 40.0 * rng.below(12) as f32;
        let quick = paginate(&blocks, page, &notes);
        WHOLE_TABLES.with(|w| w.set(true));
        let whole = paginate(&blocks, page, &notes);
        WHOLE_TABLES.with(|w| w.set(false));
        assert_eq!(quick.1, whole.1, "seed {seed}: what is said");
        assert_eq!(quick.0.len(), whole.0.len(), "seed {seed}: pages");
        for (i, (a, b)) in quick.0.iter().zip(&whole.0).enumerate() {
            assert!(a == b, "seed {seed}: page {i}");
            /* Issue #168 — a page with nothing but the table's top line. */
            assert!(shows_its_rows(a), "seed {seed}: nothing on page {i}");
        }
        pages += quick.0.len();
        let has_notes = |p: &&PageBox| !p.footnotes.entries.is_empty();
        noted += quick.0.iter().filter(has_notes).count();
    }
    assert!(pages > 600, "{pages} pages");
    assert!(noted > 300, "{noted} pages with notes");
}

/// Issue #168 — both cells of the first two rows are merged, and the text of
/// one has no line that fits a page: the first row is as low as its borders,
/// and it was all that stood on a page.
#[test]
fn a_page_never_ends_with_rows_that_show_nothing() {
    let merged = |role, lines: &[(usize, f32, f32)]| {
        let mut b = cell(lines, 0.0);
        b.v_merge = role;
        if role == VMergeRole::Continue {
            b.content.clear();
        }
        b
    };
    let tall = |lines| {
        let mut b = merged(VMergeRole::Restart, &[(1, 0.0, 0.0)]);
        if let Some(LayoutBlock::Paragraph(p)) = b.content.first_mut() {
            p.lines[0].height = lines as f32 * 16.0;
            p.size.height = lines as f32 * 16.0;
        }
        b.size.height = lines as f32 * 16.0;
        b
    };
    let rows = vec![
        row(vec![
            tall(20),
            merged(VMergeRole::Restart, &[(30, 0.0, 0.0)]),
        ]),
        row(vec![
            merged(VMergeRole::Continue, &[]),
            merged(VMergeRole::Continue, &[]),
        ]),
        row(vec![
            cell(&[(1, 0.0, 0.0)], 0.0),
            cell(&[(1, 0.0, 0.0)], 0.0),
        ]),
    ];
    let mut out = rows;
    out[0].size.height = 1.0;
    fit_merged_cells(&mut out);
    recompute_vmerge_spans(&mut out);
    let mut table = TableBox::default();
    table.size.width = 200.0;
    table.size.height = restack_rows(&mut out);
    table.columns = vec![100.0; 2];
    table.rows = out;
    let (pages, _) = paginate(&[LayoutBlock::Table(table)], 200.0, &Notes::new());
    assert!(pages.len() > 2, "{} pages", pages.len());
    for (i, page) in pages.iter().enumerate() {
        assert!(shows_its_rows(page), "nothing on page {i}");
    }
}
