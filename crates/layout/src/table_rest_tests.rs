//! Issue #796 — a long table whose rows wait outside the flow until a page
//! comes to them stands on its pages as one that is in the flow with all of
//! its rows.

use crate::boxes::{LayoutBlock, PageBox, TableBox, TableCellBox, TableRowBox};
use crate::page::Margins;
use crate::paginate::{PageGeometry, Paginator, WHOLE_TABLES};
use crate::table_split_tests::{cell, row};
use crate::{close_last_row, fit_merged_cells, recompute_vmerge_spans, restack_rows};
use engine::VMergeRole;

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

/// A table of two or three columns, some of its cells merged downwards, some
/// rows taller than a page, some that may not be cut.
fn table(rng: &mut Rng, rows: usize) -> TableBox {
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
                b
            })
            .collect();
        let mut b = row(cells);
        b.header = r < headers;
        b.cant_split = rng.below(8) == 0;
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

fn paginate(blocks: &[LayoutBlock], page: f32) -> (Vec<PageBox>, String) {
    let geometry = PageGeometry {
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
    };
    let mut pag = Paginator::new(
        geometry,
        Default::default(),
        Default::default(),
        false,
        false,
    );
    for b in blocks {
        pag.push_block(b.clone(), 0.0, 0.0);
    }
    let (pages, notes) = pag.finish_with_notes();
    (pages, format!("{notes:?}"))
}

#[test]
fn rows_that_wait_stand_where_they_would_in_the_flow() {
    let mut pages = 0;
    for seed in 0..60 {
        let mut rng = Rng(seed);
        let long = 70 + rng.below(200);
        let blocks: Vec<LayoutBlock> = [long, 3, long]
            .map(|n| LayoutBlock::Table(table(&mut rng, n)))
            .into();
        let page = 150.0 + 40.0 * rng.below(12) as f32;
        let quick = paginate(&blocks, page);
        WHOLE_TABLES.with(|w| w.set(true));
        let whole = paginate(&blocks, page);
        WHOLE_TABLES.with(|w| w.set(false));
        assert_eq!(quick.1, whole.1, "seed {seed}: what is said");
        assert_eq!(quick.0.len(), whole.0.len(), "seed {seed}: pages");
        for (i, (a, b)) in quick.0.iter().zip(&whole.0).enumerate() {
            assert!(a == b, "seed {seed}: page {i}");
        }
        pages += quick.0.len();
    }
    assert!(pages > 600, "{pages} pages");
}
