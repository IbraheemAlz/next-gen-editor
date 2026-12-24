//! Paginator audit fixes (2026-11-27 audit of `paginate.rs`):
//!
//! - #665 — an oversize line at a page top clips ALONE; the lines after it
//!   continue on the next page (they used to be pinned under it, past the
//!   bottom margin, never painted).
//! - #666 — a block that spans thousands of pages is paginated by a loop,
//!   not one recursion level per page (a wasm stack of 1 MB overflowed on
//!   a block of ~1000 pages), and the remainder is moved, not re-cloned.
//! - #669 — the continuous-section column balance keeps every column on
//!   the page and keeps the paragraph spacing the flow placed.

use super::tests::{a4_geometry, fake_paragraph, fake_table};
use super::*;

/// Every paragraph line of `page`, as `(block index, lines in block)`.
fn lines_per_block(page: &PageBox) -> Vec<usize> {
    page.blocks
        .iter()
        .filter_map(LayoutBlock::as_paragraph)
        .map(|p| p.lines.len())
        .collect()
}

fn reasons(notes: &[LayoutDegradation]) -> Vec<DegradeReason> {
    notes.iter().map(|n| n.reason).collect()
}

/// A `fake_paragraph` whose line `tall` is `tall_h` high; the lines below
/// it stack under it.
fn paragraph_with_tall_line(n: usize, tall: usize, line_h: f32, tall_h: f32) -> ParagraphBox {
    let mut para = fake_paragraph(n, line_h);
    let mut y = 0.0_f32;
    for (i, l) in para.lines.iter_mut().enumerate() {
        l.origin.y = y;
        if i == tall {
            l.height = tall_h;
        }
        y += l.height;
    }
    para.size.height = y;
    para
}

/// Run `f` on a thread with a deliberately small stack: one recursion
/// level per page overflows it long before a few thousand pages.
fn on_small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("the paginator must not overflow a 256 KiB stack")
}

/* ================================================================
Issue #665 — an oversize line clips alone.
================================================================ */

/// The paragraph's FIRST line is taller than the page: it is placed alone
/// on page 1 (clipped, one `OversizeLine` note) and the five lines after
/// it open page 2 at the content top.
#[test]
fn an_oversize_first_line_clips_alone_and_the_rest_continues_on_the_next_page() {
    let geom = a4_geometry();
    let mut pag = Paginator::with_default_bands(geom, None, None);
    pag.push_block(
        LayoutBlock::Paragraph(paragraph_with_tall_line(6, 0, 20.0, 9999.0)),
        0.0,
        0.0,
    );
    let (pages, notes) = pag.finish_with_notes();
    assert_eq!(pages.len(), 2, "the lines after the oversize one move on");
    assert_eq!(lines_per_block(&pages[0]), vec![1], "page 1: the tall line");
    assert_eq!(lines_per_block(&pages[1]), vec![5], "page 2: the rest");
    let tail = pages[1].blocks[0].as_paragraph().expect("paragraph");
    assert_eq!(tail.origin.y, 0.0, "the rest opens the page");
    assert!(
        tail.origin.y + tail.size.height <= geom.content_height(),
        "the rest fits its page"
    );
    assert_eq!(reasons(&notes), vec![DegradeReason::OversizeLine]);
}

/// A tall line in the MIDDLE of a paragraph: the lines above it stay on
/// page 1, the tall line takes page 2 alone, the lines below it page 3.
#[test]
fn an_oversize_middle_line_takes_a_page_of_its_own() {
    let geom = a4_geometry();
    let mut pag = Paginator::with_default_bands(geom, None, None);
    pag.push_block(
        LayoutBlock::Paragraph(paragraph_with_tall_line(10, 3, 20.0, 5000.0)),
        0.0,
        0.0,
    );
    let (pages, notes) = pag.finish_with_notes();
    let per_page: Vec<Vec<usize>> = pages.iter().map(lines_per_block).collect();
    assert_eq!(per_page, vec![vec![3], vec![1], vec![6]]);
    assert_eq!(reasons(&notes), vec![DegradeReason::OversizeLine]);
}

/// A page whose body is shorter than one line (a section with almost no
/// text area): every line clips on a page of its own — nothing is stacked
/// past the bottom margin and nothing is lost.
#[test]
fn a_body_shorter_than_a_line_places_one_line_per_page() {
    let mut geom = a4_geometry();
    geom.height = geom.margins.top + geom.margins.bottom + 10.0;
    let mut pag = Paginator::with_default_bands(geom, None, None);
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(4, 20.0)), 0.0, 0.0);
    let (pages, notes) = pag.finish_with_notes();
    let per_page: Vec<Vec<usize>> = pages.iter().map(lines_per_block).collect();
    assert_eq!(per_page, vec![vec![1], vec![1], vec![1], vec![1]]);
    assert_eq!(notes.len(), 4, "one clip per page: {notes:?}");
}

/// The paragraph's spacing below belongs to its LAST fragment: a tall
/// first line placed alone takes none of it.
#[test]
fn the_space_after_rides_the_last_fragment_of_a_clipped_paragraph() {
    let geom = a4_geometry();
    let mut pag = Paginator::with_default_bands(geom, None, None);
    pag.push_block(
        LayoutBlock::Paragraph(paragraph_with_tall_line(3, 0, 20.0, 9999.0)),
        0.0,
        30.0,
    );
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 20.0)), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(pages.len(), 2);
    let next = pages[1].blocks[1].as_paragraph().expect("paragraph");
    assert_eq!(next.origin.y, 40.0 + 30.0, "two lines, then the gap");
}

/* ================================================================
Issue #666 — iterative pagination of a block spanning many pages.
================================================================ */

/// One paragraph of 3000 lines, one line per page: 3000 pages from a loop.
#[test]
fn a_paragraph_spanning_thousands_of_pages_paginates_on_a_small_stack() {
    let pages = on_small_stack(|| {
        let mut pag =
            Paginator::with_default_bands(a4_geometry(), None, None).with_strict_watchdog(true);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph(3000, 500.0)),
            0.0,
            0.0,
        );
        pag.finish()
    });
    assert_eq!(pages.len(), 3000);
    assert!(pages.iter().all(|p| lines_per_block(p) == vec![1]));
}

/// One paragraph carrying 2999 forced page breaks (`<w:br w:type="page"/>`
/// lowered to `page_break_after_line`): every break is one loop round.
#[test]
fn thousands_of_forced_page_breaks_in_one_paragraph_paginate_on_a_small_stack() {
    let pages = on_small_stack(|| {
        let mut para = fake_paragraph(3000, 12.0);
        para.page_break_after_line = (0..2999).collect();
        let mut pag =
            Paginator::with_default_bands(a4_geometry(), None, None).with_strict_watchdog(true);
        pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        pag.finish()
    });
    assert_eq!(pages.len(), 3000);
    assert!(pages.iter().all(|p| lines_per_block(p) == vec![1]));
}

/// Sections of equal length between forced page breaks are different
/// content, not one block re-placed: three sections of a page and a half
/// each land on six pages with every line on its page. The heads cut at
/// the breaks used to share one watchdog fingerprint ("N lines, fresh
/// page"), so the third escalated to a frozen placement — the whole
/// section pinned on one page and clipped.
#[test]
fn equal_sections_between_forced_page_breaks_are_not_churn() {
    let geom = a4_geometry();
    let per_page = (geom.content_height() / 20.0).floor() as usize;
    let section = per_page + per_page / 2;
    let mut para = fake_paragraph(section * 3, 20.0);
    para.page_break_after_line = vec![section - 1, 2 * section - 1];
    let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
    pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(pages.len(), 6);
    let mut lines = 0;
    for (i, page) in pages.iter().enumerate() {
        assert!(
            deepest_bottom(page) <= geom.content_height(),
            "page {i} runs past its bottom margin"
        );
        lines += lines_per_block(page).iter().sum::<usize>();
    }
    assert_eq!(lines, section * 3, "every line is placed");
}

/// A table of 3000 rows, one row per page, its header row repeated on
/// every page: 3000 pages, each the header plus one body row.
#[test]
fn a_table_spanning_thousands_of_pages_paginates_on_a_small_stack() {
    let pages = on_small_stack(|| {
        let mut rows = vec![(30.0_f32, true)];
        rows.extend(std::iter::repeat_n((500.0_f32, false), 3000));
        let mut pag =
            Paginator::with_default_bands(a4_geometry(), None, None).with_strict_watchdog(true);
        pag.push_block(LayoutBlock::Table(fake_table(&rows)), 0.0, 0.0);
        pag.finish()
    });
    assert_eq!(pages.len(), 3000);
    for (i, page) in pages.iter().enumerate() {
        let [LayoutBlock::Table(t)] = page.blocks.as_slice() else {
            panic!("page {i}: one table fragment");
        };
        assert_eq!(t.rows.len(), 2, "page {i}: header + one row");
        assert!(t.rows[0].header);
        assert_eq!(
            t.rows[1].source_row,
            i as u32 + 1,
            "page {i}: rows in order"
        );
        assert_eq!(
            t.rows[1].origin.y, 30.0,
            "page {i}: re-stacked under the header"
        );
    }
}

/// The watchdog's per-block attempt table grows one entry per page of a
/// long block; a lookup is constant time, so 3000 distinct fingerprints
/// are as cheap to observe as three.
#[test]
fn the_watchdog_counts_each_fingerprint_of_a_long_block_once() {
    let mut w = Watchdog::default();
    w.begin_block();
    for units in (1..=3000u64).rev() {
        let fp = BlockFingerprint {
            units,
            is_table: false,
            fresh: true,
        };
        assert_eq!(w.observe(fp), DegradeStage::Nominal);
        assert_eq!(w.rounds(fp), 0);
    }
}

/* ================================================================
Issue #669 — the continuous-section balance stays on the page and
keeps the paragraph spacing.
================================================================ */

/// A page with exactly `room` of body height.
fn geometry_with_room(room: f32) -> PageGeometry {
    let mut g = a4_geometry();
    g.height = g.margins.top + g.margins.bottom + room;
    g
}

fn deepest_bottom(page: &PageBox) -> f32 {
    page.blocks
        .iter()
        .map(|b| b.origin().y + b.size().height)
        .fold(0.0_f32, f32::max)
}

/// The issue's shape: 150 pt of column room, blocks of 10, 100 and 100 pt.
/// The snake flow fits (10 + 100 | 100); the old greedy balance put 10
/// alone in column 1 and 200 pt in column 2 — 50 pt past the page. The
/// balance now never runs a column past the room, and the next section
/// opens below the deepest column.
#[test]
fn the_balance_never_runs_a_column_past_the_page() {
    let geom = geometry_with_room(150.0);
    let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
    pag.set_columns(2, 12.0);
    for h in [10.0, 100.0, 100.0] {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, h)), 0.0, 0.0);
    }
    pag.balance_current_section_columns();
    assert!(
        pag.cursor_y() <= 150.0,
        "the next section opens on the page: {}",
        pag.cursor_y()
    );
    let pages = pag.finish();
    assert_eq!(pages.len(), 1);
    assert!(
        deepest_bottom(&pages[0]) <= 150.0,
        "every column ends on the page: {}",
        deepest_bottom(&pages[0])
    );
    let xs: Vec<f32> = pages[0].blocks.iter().map(|b| b.origin().x).collect();
    assert_eq!(xs[0], xs[1], "10 + 100 share column 1");
    assert!(xs[2] > xs[1], "the second 100 opens column 2");
}

/// The balance re-stacks blocks with the gaps the flow placed them with:
/// the larger of `space_after` of a block and `space_before` of the next in
/// one column (issue #826); a block opening a column takes no `space_before`,
/// as in the flow, only the section's first one keeps its own (issue #1003).
#[test]
fn the_balance_keeps_paragraph_spacing() {
    let geom = a4_geometry();
    let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
    pag.set_columns(2, 12.0);
    for _ in 0..4 {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 50.0)), 6.0, 10.0);
    }
    pag.balance_current_section_columns();
    let cursor = pag.cursor_y();
    let pages = pag.finish();
    let b = &pages[0].blocks;
    assert_eq!(b.len(), 4);
    let top = b[0].origin().y;
    assert_eq!(top, 6.0, "the section's first block keeps its space before");
    /* Two blocks per column: 50 + max(10, 6) + 50 each. */
    assert_eq!(b[0].origin().x, b[1].origin().x);
    assert_eq!(b[2].origin().x, b[3].origin().x);
    assert!(b[2].origin().x > b[0].origin().x);
    assert_eq!(b[1].origin().y, top + 50.0 + 10.0, "column 1 keeps the gap");
    assert_eq!(b[2].origin().y, 0.0, "column 2 opens at the section top");
    assert_eq!(b[3].origin().y, 50.0 + 10.0, "column 2 keeps the gap");
    assert_eq!(
        cursor,
        top + 110.0 + 10.0,
        "the next section opens below the deepest column and its space after"
    );
}

/// Without spacing and within the page, the balance is the greedy it has
/// always been (the goldens' path): blocks of 50 pt, two per column.
#[test]
fn the_balance_of_a_gapless_section_that_fits_is_unchanged() {
    let geom = a4_geometry();
    let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
    pag.set_columns(2, 12.0);
    for _ in 0..4 {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 50.0)), 0.0, 0.0);
    }
    pag.balance_current_section_columns();
    assert_eq!(pag.cursor_y(), 100.0);
    let pages = pag.finish();
    let ys: Vec<f32> = pages[0].blocks.iter().map(|b| b.origin().y).collect();
    assert_eq!(ys, vec![0.0, 50.0, 0.0, 50.0]);
}

/// A section holding a block taller than the page (it clipped in the
/// flow): no balance can keep it on the page, so the flow's own placement
/// stands — and says so (`ColumnBalanceFallback`).
#[test]
fn an_unbalanceable_section_keeps_the_flow_placement_with_a_note() {
    let geom = geometry_with_room(150.0);
    let mut pag = Paginator::with_default_bands(geom, None, None);
    pag.set_columns(2, 12.0);
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 400.0)), 0.0, 0.0);
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 20.0)), 0.0, 0.0);
    let before: Vec<Point> = pag.current_blocks().iter().map(|b| b.origin()).collect();
    pag.balance_current_section_columns();
    let after: Vec<Point> = pag.current_blocks().iter().map(|b| b.origin()).collect();
    assert_eq!(before, after, "the flow's placement is kept");
    let (_, notes) = pag.finish_with_notes();
    assert!(
        reasons(&notes).contains(&DegradeReason::ColumnBalanceFallback),
        "{notes:?}"
    );
}
