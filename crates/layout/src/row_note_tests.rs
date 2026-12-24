//! Issues #131 / #160 / #170 / #1079 — the footnotes of table rows: the lines
//! below a note give way to it as in a paragraph, a header row's notes stand
//! once, and what no page holds is reported.

use super::tests::{
    a4_geometry, cant_split, cell_lines, fake_note_bodies, fake_paragraph,
    fake_paragraph_with_footnote_ref, fake_paragraph_with_footnote_ref_on_line, fake_row, reasons,
    table_of, tables_on,
};
use super::*;

const LINE: f32 = 16.0;
const NOTE_LINE: f32 = 14.0;

fn paginator<'r>(notes: &[(u32, usize)]) -> Paginator<'r> {
    let specs: Vec<_> = notes.iter().map(|&(id, n)| (id, n, NOTE_LINE)).collect();
    Paginator::with_default_bands(a4_geometry(), None, None)
        .with_note_bodies(fake_note_bodies(&specs))
}

/// A row of `lines` lines, note `id` on line `at` (from 0).
fn noted_row(id: u32, at: usize, lines: usize) -> TableRowBox {
    let mut row = fake_row(lines, LINE, false);
    row.cells[0].content = vec![LayoutBlock::Paragraph(
        fake_paragraph_with_footnote_ref_on_line(id, at, lines, LINE),
    )];
    row
}

/// A row of `lines` lines with a note on each, numbered from 1.
fn row_of_notes(lines: usize) -> TableRowBox {
    let mut row = fake_row(lines, LINE, false);
    let mut p = fake_paragraph(lines, LINE);
    for (i, line) in p.lines.iter_mut().enumerate() {
        let one = fake_paragraph_with_footnote_ref(i as u32 + 1, 1, LINE);
        line.runs.extend(one.lines[0].runs.last().cloned());
    }
    row.cells[0].content = vec![LayoutBlock::Paragraph(p)];
    row
}

fn push(pag: &mut Paginator, rows: Vec<TableRowBox>) {
    pag.push_block(LayoutBlock::Table(table_of(rows)), 0.0, 0.0);
}

fn push_lines(pag: &mut Paginator, n: usize) {
    for _ in 0..n {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    }
}

fn ids(page: &PageBox) -> Vec<u32> {
    page.footnotes.entries.iter().map(|e| e.id).collect()
}

fn lines_on(page: &PageBox) -> usize {
    let rows = tables_on(page).into_iter().flat_map(|t| &t.rows);
    rows.map(cell_lines).sum()
}

/// The table's text ends above the notes, and the notes above the margin.
fn assert_nothing_overlaps(page: &PageBox) {
    let g = a4_geometry();
    let foot = g.height - g.margins.bottom;
    let last = page.blocks.last().expect("a body");
    let bottom = page.margins.top + last.origin().y + last.size().height;
    if page.footnotes.entries.is_empty() {
        assert!(bottom <= foot + 0.05, "{bottom} below the margin {foot}");
        return;
    }
    assert!(
        bottom <= page.footnotes.y + 0.05,
        "{bottom} over the notes at {}",
        page.footnotes.y
    );
    for e in &page.footnotes.entries {
        let end = page.footnotes.y + e.origin.y + blocks_height(&e.blocks);
        assert!(
            end <= foot + 0.05,
            "note {} ends at {end}, not {foot}",
            e.id
        );
    }
}

/// No note stands under one that goes on on the next page.
fn assert_notes_in_order(pages: &[PageBox]) {
    for page in pages {
        let goes_on = page
            .footnotes
            .entries
            .iter()
            .position(|e| e.continues_on_next);
        if let Some(i) = goes_on {
            assert_eq!(i + 1, page.footnotes.entries.len(), "{:?}", ids(page));
        }
    }
}

/// #160 — a row taller than a page, first on a fresh one, with a note on every
/// line: each page takes the lines whose notes have room there.
#[test]
fn a_row_with_many_notes_on_a_fresh_page_is_cut_where_they_fit() {
    let notes: Vec<_> = (1..=60).map(|id| (id, 1)).collect();
    let mut pag = paginator(&notes).with_strict_watchdog(true);
    push(&mut pag, vec![row_of_notes(60)]);
    let (pages, degraded) = pag.finish_with_notes();
    assert!(degraded.is_empty(), "{degraded:?}");
    assert_eq!(pages.iter().map(lines_on).sum::<usize>(), 60);
    let mut next = 1;
    for page in &pages {
        assert_nothing_overlaps(page);
        let here: Vec<u32> = (next..next + lines_on(page) as u32).collect();
        assert_eq!(ids(page), here, "the notes of the lines that stand here");
        next += here.len() as u32;
    }
    assert!(lines_on(&pages[0]) >= 20, "{}", lines_on(&pages[0]));
}

/// The same under header rows, in a group of merged rows, and behind text.
#[test]
fn many_notes_fit_under_header_rows_and_in_merged_rows() {
    let notes: Vec<_> = (1..=60).map(|id| (id, 2)).collect();
    let merged = |row: TableRowBox, role: engine::VMergeRole| {
        let mut row = row;
        let mut side = row.cells[0].clone();
        side.grid_col = 1;
        side.v_merge = role;
        side.content = match role {
            engine::VMergeRole::Restart => vec![LayoutBlock::Paragraph(fake_paragraph(2, LINE))],
            _ => Vec::new(),
        };
        row.cells.push(side);
        row
    };
    let group = || {
        vec![
            merged(row_of_notes(60), engine::VMergeRole::Restart),
            merged(fake_row(1, LINE, false), engine::VMergeRole::Continue),
        ]
    };
    for (lead, mut rows) in [
        (0, vec![fake_row(2, LINE, true), row_of_notes(60)]),
        (20, vec![fake_row(2, LINE, true), row_of_notes(60)]),
        (0, group()),
        (20, group()),
    ] {
        let mut pag = paginator(&notes).with_strict_watchdog(true);
        push_lines(&mut pag, lead);
        push(&mut pag, std::mem::take(&mut rows));
        let (pages, degraded) = pag.finish_with_notes();
        assert!(degraded.is_empty(), "{degraded:?}");
        let all: Vec<u32> = pages.iter().flat_map(ids).collect();
        let mut once = all.clone();
        once.dedup();
        assert_eq!(once, (1..=60).collect::<Vec<_>>(), "every note, in order");
        for page in &pages {
            assert_nothing_overlaps(page);
        }
        assert_notes_in_order(&pages);
    }
}

/// Rows that stay together (`cantSplit`) and have no room for their notes at
/// the end of a page move to the next one with them.
#[test]
fn a_row_that_is_not_cut_moves_on_with_its_notes() {
    let notes: Vec<_> = (1..=8).map(|id| (id, 2)).collect();
    let mut pag = paginator(&notes).with_strict_watchdog(true);
    push_lines(&mut pag, 28);
    push(&mut pag, vec![cant_split(row_of_notes(8))]);
    let (pages, degraded) = pag.finish_with_notes();
    assert!(degraded.is_empty(), "{degraded:?}");
    assert!(ids(&pages[0]).is_empty(), "{:?}", ids(&pages[0]));
    assert_eq!(ids(&pages[1]), (1..=8).collect::<Vec<_>>());
    assert_eq!(lines_on(&pages[1]), 8);
}

/// #160 — a table that fits by its height, but not with its notes: the rows
/// below the note give way to it, as lines of text do.
#[test]
fn rows_below_a_note_give_way_to_it() {
    let mut pag = paginator(&[(1, 12)]).with_strict_watchdog(true);
    push_lines(&mut pag, 20);
    let mut rows = vec![noted_row(1, 0, 1)];
    rows.extend((0..15).map(|_| fake_row(1, LINE, false)));
    push(&mut pag, rows);
    let (pages, degraded) = pag.finish_with_notes();
    assert!(degraded.is_empty(), "{degraded:?}");
    let note = &pages[0].footnotes.entries[0];
    assert!(!note.continues_on_next, "the note is whole");
    assert!(lines_on(&pages[0]) > 1 && lines_on(&pages[0]) < 16);
    assert_eq!(pages.iter().map(lines_on).sum::<usize>(), 16);
    assert_nothing_overlaps(&pages[0]);
}

/// A row that fits by its height, not with its note: the lines above the
/// reference stay.
#[test]
fn the_lines_above_a_reference_stay_when_its_note_has_no_room() {
    let mut pag = paginator(&[(1, 3)]).with_strict_watchdog(true);
    push_lines(&mut pag, 36);
    push(&mut pag, vec![noted_row(1, 5, 7)]);
    let (pages, degraded) = pag.finish_with_notes();
    assert!(degraded.is_empty(), "{degraded:?}");
    assert_eq!(lines_on(&pages[0]), 5);
    assert!(ids(&pages[0]).is_empty());
    assert_eq!((lines_on(&pages[1]), ids(&pages[1])), (2, vec![1]));
}

/// #131 — the notes of a header row stand on the first page only, however
/// often the row is repeated.
#[test]
fn the_note_of_a_repeated_header_row_stands_once() {
    let mut header = noted_row(1, 0, 1);
    header.header = true;
    let mut rows = vec![header];
    rows.extend((0..100).map(|_| fake_row(1, LINE, false)));
    let mut pag = paginator(&[(1, 2)]).with_strict_watchdog(true);
    push(&mut pag, rows);
    let (pages, degraded) = pag.finish_with_notes();
    assert!(degraded.is_empty(), "{degraded:?}");
    assert!(pages.len() > 2);
    for (i, page) in pages.iter().enumerate() {
        let first = &tables_on(page)[0].rows[0];
        assert!(first.header, "page {i} repeats it");
        assert_eq!(first.repeated, i > 0);
        assert_eq!(ids(page), if i == 0 { vec![1] } else { vec![] });
        assert_nothing_overlaps(page);
    }
}

/// #170 — a row that must not be cut and is taller than a page, with a note:
/// it is clipped, the note is shown, and the paint says both.
#[test]
fn an_uncuttable_row_taller_than_a_page_reports_what_it_clips() {
    let mut pag = paginator(&[(1, 2), (2, 1)]);
    push(
        &mut pag,
        vec![cant_split(noted_row(1, 3, 60)), noted_row(2, 0, 1)],
    );
    let (pages, degraded) = pag.finish_with_notes();
    let why = reasons(&degraded);
    assert!(why.contains(&DegradeReason::OversizeLine), "{degraded:?}");
    assert!(
        why.contains(&DegradeReason::FootnoteOverflow),
        "{degraded:?}"
    );
    assert_eq!(ids(&pages[0]), [1]);
    let later: Vec<u32> = pages[1..].iter().flat_map(ids).collect();
    assert!(later.ends_with(&[2]), "the table goes on: {later:?}");
}

/// A first line whose second note has no room: that note waits for the next
/// page, the line stands.
#[test]
fn a_second_note_without_room_waits_on_a_fresh_page() {
    let g = a4_geometry();
    let room = g.height - g.margins.top - g.margins.bottom - FOOTNOTE_SEPARATOR_HEIGHT_PT;
    let fills = ((room - LINE) / NOTE_LINE).floor() as usize;
    let mut row = noted_row(1, 0, 1);
    let other = fake_paragraph_with_footnote_ref(2, 1, LINE);
    let LayoutBlock::Paragraph(p) = &mut row.cells[0].content[0] else {
        unreachable!("a paragraph");
    };
    p.lines[0].runs.extend(other.lines[0].runs.last().cloned());
    for rows in [vec![row.clone()], vec![row, fake_row(1, LINE, false)]] {
        let n = rows.len();
        let mut pag = paginator(&[(1, fills), (2, 1)]);
        push(&mut pag, rows);
        let pages = pag.finish();
        assert_eq!(ids(&pages[0]), [1]);
        assert_eq!(ids(&pages[1]), [2]);
        assert_eq!(pages.iter().map(lines_on).sum::<usize>(), n);
    }
}

/// #1079 — a note that is referred to on a page where an earlier one still
/// goes on waits behind it: text or a table, its line stays.
#[test]
fn a_short_note_waits_behind_a_long_one() {
    for in_table in [false, true] {
        let mut pag = paginator(&[(1, 160), (2, 1)]).with_strict_watchdog(true);
        let first = fake_paragraph_with_footnote_ref(1, 1, LINE);
        pag.push_block(LayoutBlock::Paragraph(first), 0.0, 0.0);
        push_lines(&mut pag, 9);
        if in_table {
            push(&mut pag, vec![noted_row(2, 0, 1)]);
        } else {
            let second = fake_paragraph_with_footnote_ref(2, 1, LINE);
            pag.push_block(LayoutBlock::Paragraph(second), 0.0, 0.0);
        }
        let (pages, degraded) = pag.finish_with_notes();
        assert!(degraded.is_empty(), "{degraded:?}");
        assert_notes_in_order(&pages);
        let shown: Vec<u32> = pages.iter().flat_map(ids).collect();
        assert_eq!(shown.iter().filter(|&&id| id == 2).count(), 1);
        assert_eq!(shown.last(), Some(&2));
        let lines: usize = pages
            .iter()
            .flat_map(|p| &p.footnotes.entries)
            .flat_map(|e| &e.blocks)
            .filter_map(LayoutBlock::as_paragraph)
            .map(|p| p.lines.len())
            .sum();
        assert_eq!(lines, 161, "nothing lost, nothing twice");
        for page in &pages {
            if !page.blocks.is_empty() {
                assert_nothing_overlaps(page);
            }
        }
    }
}
