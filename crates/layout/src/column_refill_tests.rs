//! Issue #1056 — a note first met in a later column takes its room from every
//! column: the text of the page ends above it.

use super::tests::{
    fake_note_bodies, fake_paragraph, fake_paragraph_with_footnote_ref,
    fake_paragraph_with_footnote_ref_on_line, fake_table,
};
use super::*;

/// A line of the text and one of a note. The separator takes 12.
const LINE: f32 = 20.0;
const NOTE_LINE: f32 = 10.0;

/// 400 x 300 with 240 of text, 12 lines, 320 wide.
fn page() -> PageGeometry {
    PageGeometry {
        width: 400.0,
        height: 300.0,
        margins: Margins {
            top: 30.0,
            right: 40.0,
            bottom: 30.0,
            left: 40.0,
        },
        header_offset: 10.0,
        footer_offset: 10.0,
        exact: Default::default(),
    }
}

/// Columns 20 apart; notes `1..` have so many lines.
fn columns<'r>(count: u8, notes: &[usize]) -> Paginator<'r> {
    columns_between([None, None], count, notes)
}

/// The same between a header and a footer that refer to one of the notes. All
/// of them may have several references.
fn columns_between<'r>(bands: [Option<u32>; 2], count: u8, notes: &[usize]) -> Paginator<'r> {
    let numbered = (1..).zip(notes).map(|(id, n)| (id, *n, NOTE_LINE));
    let [header, footer] = bands.map(|id| {
        let line = fake_paragraph_with_footnote_ref(id?, 1, 4.0);
        Some(HeaderFooterBox {
            blocks: vec![LayoutBlock::Paragraph(line)].into(),
            source_rid: None,
        })
    });
    let once = (1..).zip(notes).map(|(id, _)| NoteAnchor {
        kind: engine::NoteKind::Footnote,
        id,
    });
    let mut pag = Paginator::with_default_bands(page(), header, footer)
        .with_strict_watchdog(true)
        .with_note_bodies(fake_note_bodies(&numbered.collect::<Vec<_>>()))
        .with_notes_once(Arc::new(once.collect()));
    pag.set_columns(count, 20.0);
    pag
}

/// An endnote of `n` lines below the text of the active section.
fn endnote(pag: &mut Paginator, id: u32, n: usize) {
    let anchor = NoteAnchor {
        kind: engine::NoteKind::Endnote,
        id,
    };
    let body = LayoutBlock::Paragraph(fake_paragraph(n, NOTE_LINE));
    pag.push_trailing_notes(vec![(anchor, id.to_string(), vec![body])]);
}

fn text(n: usize) -> LayoutBlock {
    LayoutBlock::Paragraph(fake_paragraph(n, LINE))
}

/// A paragraph of `n` lines with a reference to note `id` in line `at`,
/// counted from one.
fn noted(id: u32, at: usize, n: usize) -> LayoutBlock {
    LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref_on_line(
        id,
        at - 1,
        n,
        LINE,
    ))
}

fn fill(pag: &mut Paginator, blocks: Vec<LayoutBlock>) {
    for block in blocks {
        pag.push_block(block, 0.0, 0.0);
    }
}

/// The lines, or rows, in each column of `page`.
fn body(page: &PageBox) -> Vec<usize> {
    let columns = page.decor.columns.first();
    let columns = columns.map_or(ColumnLayout::single(320.0), |c| c.layout.clone());
    let mut out = vec![0; columns.count()];
    for b in &page.blocks {
        out[b.column_in(&columns)] += match b {
            LayoutBlock::Paragraph(p) => p.lines.len(),
            LayoutBlock::Table(t) => t.rows.len(),
        };
    }
    out
}

/// The notes of `page`: which one, how many lines of it are here, and whether
/// it comes from the page before and goes on on the next.
fn notes(page: &PageBox) -> Vec<(u32, usize, bool, bool)> {
    let mut out: Vec<(u32, usize, bool, bool)> = Vec::new();
    for e in &page.footnotes.entries {
        let paragraphs = e.blocks.iter().filter_map(LayoutBlock::as_paragraph);
        let lines: usize = paragraphs.map(|p| p.lines.len()).sum();
        match out.last_mut().filter(|n| n.0 == e.id) {
            Some(n) => {
                n.1 += lines;
                n.3 = e.continues_on_next;
            }
            None => out.push((e.id, lines, e.continued_from_previous, e.continues_on_next)),
        }
    }
    out
}

/// No text of `page` stands in its notes, the separator included.
fn is_clear(page: &PageBox) -> bool {
    let band = &page.footnotes;
    let foot = band.y - band.separator.height - page.margins.top;
    band.is_empty()
        || page
            .blocks
            .iter()
            .all(|b| b.origin().y + b.size().height <= foot + 0.01)
}

/// The endnotes of `page`: which one, its first and its last line on the page.
fn endnotes(page: &PageBox) -> Vec<(u32, f32, f32)> {
    let of = |e: &FootnoteEntry| {
        let top = page.endnotes.y + e.origin.y;
        (e.id, top, top + e.content_height())
    };
    page.endnotes.entries.iter().map(of).collect()
}

/// Nothing of `page` stands where one of its endnotes does.
fn endnotes_are_clear(page: &PageBox) -> bool {
    let notes = &page.footnotes;
    let foot = match notes.is_empty() {
        true => page.size.height - page.margins.bottom,
        false => notes.y - notes.separator.height,
    };
    let beside = |top: f32, bottom: f32| {
        page.blocks.iter().all(|b| {
            let text = page.margins.top + b.origin().y;
            text + b.size().height <= top + 0.01 || text >= bottom - 0.01
        })
    };
    endnotes(page)
        .into_iter()
        .all(|(_, top, bottom)| bottom <= foot + 0.01 && beside(top, bottom))
}

fn finish(pag: Paginator) -> Vec<PageBox> {
    let pages = pag.finish();
    assert!(pages.iter().all(is_clear), "text stands in the notes");
    assert!(pages.iter().all(endnotes_are_clear), "or in the endnotes");
    pages
}

/// The first column was full when the note came: its last lines go on in the
/// second one, and that one's on the next page.
#[test]
fn both_columns_end_above_a_note_of_the_second() {
    let mut pag = columns(2, &[4]);
    fill(&mut pag, vec![noted(1, 14, 30)]);
    let pages = finish(pag);
    /* Two lines of the note in a column, and the separator: 208 are left. */
    assert_eq!(body(&pages[0]), [10, 10]);
    assert_eq!(notes(&pages[0]), [(1, 4, false, false)]);
    assert_eq!(body(&pages[1]), [10, 0]);
    assert!(pages[1].footnotes.is_empty());
}

/// The case of the issue: a reference in the last line of the first column and
/// one in the second.
#[test]
fn one_note_of_each_column() {
    let mut pag = columns(2, &[2, 6]);
    let blocks = (1..=30).map(|n| match n {
        11 => noted(1, 1, 1),
        15 => noted(2, 1, 1),
        _ => text(1),
    });
    fill(&mut pag, blocks.collect());
    let pages = finish(pag);
    /* Eight lines of notes, four in a column. */
    assert_eq!(body(&pages[0]), [9, 9]);
    assert_eq!(
        notes(&pages[0]),
        [(1, 2, false, false), (2, 6, false, false)]
    );
    assert_eq!(body(&pages[1]), [12, 0]);
}

/// The pages measured in Word for the web (the table in issue #1056): a title,
/// eight lines in a column below it, five above the note.
#[test]
fn the_columns_end_where_word_ends_them() {
    let page = |at: usize, n: usize, balanced: bool| {
        let mut pag = columns(1, &[8]);
        fill(&mut pag, vec![text(4)]);
        pag.balance_current_section_columns();
        pag.set_columns(2, 20.0);
        fill(&mut pag, vec![noted(1, at, n)]);
        if balanced {
            pag.balance_current_section_columns();
        }
        let pages = finish(pag);
        let mut lines = vec![0; 2];
        for b in &pages[0].blocks[1..] {
            let p = b.as_paragraph().expect("text");
            lines[usize::from(p.origin.x > 0.0)] += p.lines.len();
        }
        (lines, notes(&pages[0]), notes(&pages[1]))
    };
    let whole = [(1, 8, false, false)];
    /* In the first column, and in the second of a section that ends there. */
    assert_eq!(page(3, 20, false), (vec![5, 5], whole.to_vec(), vec![]));
    assert_eq!(page(10, 12, true), (vec![5, 5], whole.to_vec(), vec![]));
    /* Five and five would end in front of it. */
    assert_eq!(page(12, 20, false), (vec![8, 3], vec![], whole.to_vec()));
}

/// The line that goes on opens the next page, and its note has room there.
#[test]
fn a_reference_not_reached_above_its_note_opens_the_next_page() {
    let mut pag = columns(2, &[12]);
    fill(&mut pag, vec![noted(1, 20, 40)]);
    let pages = finish(pag);
    assert_eq!(body(&pages[0]), [12, 7]);
    assert!(notes(&pages[0]).is_empty());
    assert_eq!(body(&pages[1]), [8, 8]);
    assert_eq!(notes(&pages[1]), [(1, 12, false, false)]);
    assert_eq!(body(&pages[2]), [5, 0]);

    let mut pag = columns(2, &[40]);
    fill(&mut pag, vec![noted(1, 17, 40)]);
    let pages = finish(pag);
    assert_eq!(body(&pages[0]), [12, 4]);
    assert_eq!(body(&pages[1]), [1, 1], "a long note leaves little");
    assert_eq!(notes(&pages[1]), [(1, 40, false, false)]);
    assert_eq!(body(&pages[2]), [12, 10]);
}

/// The first notes stand; the columns are as high as they leave them, up to
/// the line of the one that has no room.
#[test]
fn the_notes_in_front_of_that_line_stay() {
    let mut pag = columns(2, &[4, 8, 2]);
    fill(
        &mut pag,
        vec![noted(1, 14, 18), noted(2, 1, 1), noted(3, 1, 30)],
    );
    let pages = finish(pag);
    assert_eq!(body(&pages[0]), [10, 8]);
    assert_eq!(notes(&pages[0]), [(1, 4, false, false)]);
    let ids: Vec<u32> = notes(&pages[1]).iter().map(|n| n.0).collect();
    assert_eq!(ids, [2, 3]);
}

/// Two references in one line go on together, and the first leaves its room to
/// the columns.
#[test]
fn a_line_goes_on_with_all_of_its_notes() {
    let mut pag = columns(2, &[2, 20]);
    let mut block = noted(1, 14, 30);
    let second = fake_paragraph_with_footnote_ref_on_line(2, 13, 30, LINE);
    if let LayoutBlock::Paragraph(p) = &mut block {
        p.lines[13]
            .runs
            .extend(second.lines[13].runs.last().cloned());
    }
    fill(&mut pag, vec![block]);
    let pages = finish(pag);
    assert_eq!(body(&pages[0]), [12, 1]);
    assert!(notes(&pages[0]).is_empty());
    assert_eq!(
        notes(&pages[1]),
        [(1, 2, false, false), (2, 20, false, false)]
    );
}

#[test]
fn three_columns_end_above_the_notes_of_the_last() {
    let mut pag = columns(3, &[3, 3]);
    fill(&mut pag, vec![noted(1, 14, 26), noted(2, 1, 20)]);
    let pages = finish(pag);
    /* Two lines of notes in each column. */
    assert_eq!(body(&pages[0]), [10, 10, 10]);
    assert_eq!(
        notes(&pages[0]),
        [(1, 3, false, false), (2, 3, false, false)]
    );
    assert_eq!(body(&pages[1]), [12, 4, 0]);
}

/// The columns of one page may meet more notes on the next one: each page ends
/// above its own.
#[test]
fn every_page_ends_above_its_own_notes() {
    let mut pag = columns(2, &[4, 4, 4]);
    fill(
        &mut pag,
        vec![noted(1, 15, 20), noted(2, 14, 20), noted(3, 16, 20)],
    );
    let pages = finish(pag);
    let lines: usize = pages.iter().flat_map(body).sum();
    assert_eq!(lines, 60);
    let ids: Vec<u32> = pages.iter().flat_map(notes).map(|n| n.0).collect();
    assert_eq!(ids, [1, 2, 3]);
    assert_eq!(body(&pages[0]), [10, 10]);
}

/// Rows go on like lines, under the header rows of the table.
#[test]
fn rows_go_on_under_their_header() {
    let mut table = fake_table(
        &std::iter::once((LINE, true))
            .chain([(LINE, false); 26])
            .collect::<Vec<_>>(),
    );
    let mut rows = table.rows.iter_mut();
    let cell = &mut rows.nth(14).expect("a row").cells[0];
    cell.content = vec![noted(1, 1, 1)];
    let mut pag = columns(2, &[4]);
    fill(&mut pag, vec![LayoutBlock::Table(table)]);
    let pages = finish(pag);
    /* Ten rows a column, one of them the header. */
    assert_eq!(body(&pages[0]), [10, 10]);
    assert_eq!(notes(&pages[0]), [(1, 4, false, false)]);
    /* 26 rows less 18, and the header. */
    assert_eq!(body(&pages[1]), [9, 0]);
    let header = |b: &LayoutBlock| b.as_table().is_some_and(|t| t.rows[0].header);
    assert!(pages.iter().flat_map(|p| &p.blocks).all(header));
}

/// A heading that would end a column now goes with its paragraph.
#[test]
fn a_heading_goes_on_with_its_paragraph() {
    let mut heading = fake_paragraph(1, LINE);
    heading.keep_next = true;
    let mut pag = columns(2, &[4]);
    let blocks = vec![
        text(9),
        LayoutBlock::Paragraph(heading),
        text(2),
        noted(1, 2, 18),
    ];
    fill(&mut pag, blocks);
    let pages = finish(pag);
    /* It was the tenth line, two more under it; ten have room. */
    assert_eq!(body(&pages[0]), [9, 10]);
    assert_eq!(body(&pages[1]), [11, 0]);
}

/// What goes on is in front of a page break by hand, and of the next section.
#[test]
fn a_break_by_hand_comes_behind_what_goes_on() {
    let ids = |page: &PageBox| -> Vec<u32> {
        let blocks = page.blocks.iter().filter_map(LayoutBlock::as_paragraph);
        blocks.map(|p| p.source_paragraph_id).collect()
    };
    let numbered = |id: u32, mut block: LayoutBlock| {
        Paginator::for_each_paragraph_in_block(&mut block, &mut |p| p.source_paragraph_id = id);
        block
    };
    let breaks: [fn(&mut Paginator); 3] = [
        |pag| pag.force_page_break(),
        |pag| pag.force_column_break(),
        |pag| {
            pag.start_new_section(page(), Default::default(), Default::default(), false);
            pag.set_columns(2, 20.0);
        },
    ];
    for (i, by_hand) in breaks.into_iter().enumerate() {
        let mut pag = columns(2, &[4]);
        fill(&mut pag, vec![numbered(1, noted(1, 14, 22))]);
        by_hand(&mut pag);
        fill(&mut pag, vec![numbered(2, text(3))]);
        let pages = finish(pag);
        assert_eq!(body(&pages[0]), [10, 10]);
        assert_eq!(ids(&pages[1])[0], 1);
        if i == 1 {
            /* The break is one to the next column. */
            assert_eq!(body(&pages[1]), [2, 3]);
            assert_eq!(pages.len(), 2);
        } else {
            assert_eq!(body(&pages[1]), [2, 0]);
            assert_eq!(ids(&pages[2]), [2]);
        }
    }
}

/// A section that ends on the page is balanced above its notes, or goes on on
/// the next page and is balanced there.
#[test]
fn a_balanced_section_ends_above_its_notes() {
    let mut pag = columns(2, &[4]);
    fill(&mut pag, vec![noted(1, 14, 20)]);
    pag.balance_current_section_columns();
    assert_eq!(pag.cursor_y(), 200.0);
    assert_eq!(body(&finish(pag)[0]), [10, 10]);

    let mut pag = columns(2, &[4]);
    fill(&mut pag, vec![noted(1, 14, 22)]);
    pag.balance_current_section_columns();
    assert_eq!(
        pag.cursor_y(),
        LINE,
        "the next section starts below the rest"
    );
    let pages = finish(pag);
    assert_eq!(body(&pages[0]), [10, 10]);
    assert_eq!(body(&pages[1]), [1, 1]);
}

/// Issue #319 — the footer's note stands behind those of the text, which are
/// put back when the columns are filled again, and the text ends above both.
#[test]
fn the_footers_note_stays_the_last() {
    let mut pag = columns_between([None, Some(1)], 2, &[2, 4]);
    fill(&mut pag, vec![noted(2, 14, 30)]);
    let pages = finish(pag);
    /* Six lines of notes, three in a column: 198 are left. */
    assert_eq!(body(&pages[0]), [9, 9]);
    assert_eq!(
        notes(&pages[0]),
        [(2, 4, false, false), (1, 2, false, false)]
    );
    assert_eq!(body(&pages[1]), [12, 0]);
    assert!(pages[1].footnotes.is_empty(), "it stands once");
}

/// Issue #319 — a note goes on with the first of its references, and stays
/// where a header has it.
#[test]
fn a_note_of_two_places_goes_on_with_the_first() {
    let text = || vec![noted(1, 20, 21), noted(1, 1, 19)];
    let mut pag = columns(2, &[12]);
    fill(&mut pag, text());
    let pages = finish(pag);
    assert_eq!(body(&pages[0]), [12, 7]);
    assert!(notes(&pages[0]).is_empty());
    assert_eq!(notes(&pages[1]), [(1, 12, false, false)]);
    assert!(pages[2..].iter().all(|p| p.footnotes.is_empty()));

    let mut pag = columns_between([Some(1), None], 2, &[12]);
    fill(&mut pag, text());
    let pages = finish(pag);
    assert_eq!(body(&pages[0]), [8, 8]);
    assert_eq!(notes(&pages[0]), [(1, 12, false, false)]);
    assert!(pages[1..].iter().all(|p| p.footnotes.is_empty()));
}

/// Issue #1183 — endnotes stand below the text of their section, in its
/// columns and evened out (#929). When some of the text has no room above the
/// footnotes, that is on the next page, evened out too.
#[test]
fn endnotes_stand_below_the_text_that_goes_on() {
    let mut pag = columns(2, &[12]);
    fill(&mut pag, vec![noted(1, 20, 22)]);
    endnote(&mut pag, 1, 2);
    pag.balance_current_section_columns();
    let pages = finish(pag);
    assert_eq!(pages.len(), 2);
    assert_eq!(body(&pages[0]), [12, 7]);
    assert!(endnotes(&pages[0]).is_empty());
    assert_eq!(body(&pages[1]), [2, 1]);
    assert_eq!(notes(&pages[1]), [(1, 12, false, false)]);
    /* Two lines of text, and the separator: a line in each column. */
    assert_eq!(endnotes(&pages[1]), [(1, 82.0, 92.0), (1, 82.0, 92.0)]);

    /* Text a column break put where it stands is not filled again below an
    endnote that has no room on the page. */
    let mut pag = columns(2, &[4]);
    fill(&mut pag, vec![text(9)]);
    pag.force_column_break();
    fill(&mut pag, vec![noted(1, 2, 10)]);
    endnote(&mut pag, 1, 2);
    let pages = finish(pag);
    assert_eq!(body(&pages[0]), [9, 10]);
    assert_eq!(endnotes(&pages[1]), [(1, 42.0, 52.0), (1, 42.0, 52.0)]);
}

/// A section that starts below a title: its columns open there, and the title
/// stays.
#[test]
fn columns_below_a_title() {
    let mut pag = columns(1, &[4]);
    fill(&mut pag, vec![text(3)]);
    pag.balance_current_section_columns();
    pag.set_columns(2, 20.0);
    fill(&mut pag, vec![noted(1, 11, 18)]);
    let pages = finish(pag);
    let tops: Vec<f32> = pages[0].blocks.iter().map(|b| b.origin().y).collect();
    assert_eq!(tops, [0.0, 60.0, 60.0]);
    let last = pages[0].blocks.last().and_then(LayoutBlock::as_paragraph);
    assert_eq!(last.expect("text").lines.len(), 7);
    assert_eq!(pages[1].blocks.len(), 1);
}

/// Text stays in the column a break put it into. The page says that it is not
/// as it should be.
#[test]
fn text_behind_a_column_break_stays() {
    let mut pag = columns(2, &[4]).with_strict_watchdog(false);
    fill(&mut pag, vec![text(12)]);
    pag.force_column_break();
    fill(&mut pag, vec![noted(1, 2, 4)]);
    let (pages, said) = pag.finish_with_notes();
    assert_eq!(body(&pages[0]), [12, 4]);
    let reasons: Vec<DegradeReason> = said.iter().map(|n| n.reason).collect();
    assert_eq!(reasons, [DegradeReason::ColumnBalanceFallback]);
}

/// The note that comes from the page before stands in front of the text's.
#[test]
fn a_carried_note_stays_first() {
    let mut pag = columns(2, &[60, 4]);
    fill(&mut pag, vec![noted(1, 1, 2)]);
    fill(&mut pag, vec![noted(2, 8, 40)]);
    let pages = finish(pag);
    assert_eq!(notes(&pages[0]), [(1, 40, false, true)]);
    assert_eq!(
        notes(&pages[1]),
        [(1, 20, true, false), (2, 4, false, false)]
    );
    /* Six lines of it a column at first, seven with the other's. */
    assert_eq!(body(&pages[1]), [5, 5]);
    let lines: usize = pages.iter().flat_map(body).sum();
    assert_eq!(lines, 42);
}

/// xorshift: the same pages every time.
struct Dice(u64);

impl Dice {
    fn up_to(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % (n as u64 + 1)) as usize
    }
}

/// Random text with notes, headings, tables and sections, between bands with
/// notes: every line and every line of a note is there once and in order, a
/// note begins on the page of its first reference or behind one that goes on,
/// and nothing stands where something else does. `SEEDS=20000` tries that many.
#[test]
fn random_pages_lose_nothing_and_never_meet_their_notes() {
    let seeds = std::env::var("SEEDS").ok().and_then(|s| s.parse().ok());
    for seed in 1..=seeds.unwrap_or(300_u64) {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let note_lines: Vec<usize> = (0..14).map(|_| 1 + dice.up_to(9)).collect();
        const TEXT_NOTES: usize = 12;
        let bands = [13, 14].map(|id| (dice.up_to(3) == 0).then_some(id));
        let mut pag = columns_between(bands, 2 + dice.up_to(1) as u8, &note_lines)
            .with_strict_watchdog(false);
        let again = dice.up_to(2) == 0;
        let mut endnote_lines: Vec<usize> = Vec::new();
        let mut note = 0;
        let mut lines: Vec<usize> = Vec::new();
        for id in 0..(4 + dice.up_to(30)) {
            let most = if dice.up_to(5) == 0 { 40 } else { 6 };
            let n = 1 + dice.up_to(most);
            let refers = note < TEXT_NOTES && dice.up_to(3) == 0;
            let known = again && dice.up_to(4) == 0;
            let mut block = if dice.up_to(7) == 0 {
                let mut table = fake_table(&vec![(LINE, false); n]);
                if refers {
                    let row = dice.up_to(n - 1);
                    note += 1;
                    let line = fake_paragraph_with_footnote_ref(note as u32, 1, LINE);
                    table.rows[row].cells[0].content = vec![LayoutBlock::Paragraph(line)];
                }
                LayoutBlock::Table(table)
            } else {
                let at = 1 + dice.up_to(n - 1);
                note += usize::from(refers);
                let mut block = if refers {
                    noted(note as u32, at, n)
                } else if known {
                    /* One of the text's, or the footer's. */
                    let id = dice.up_to(note);
                    noted(if id == 0 { 14 } else { id as u32 }, at, n)
                } else {
                    text(n)
                };
                if let LayoutBlock::Paragraph(p) = &mut block {
                    p.keep_next = dice.up_to(9) == 0;
                    p.flow.keep_lines = dice.up_to(9) == 0;
                    p.flow.widow_control = dice.up_to(1) == 0;
                }
                block
            };
            Paginator::for_each_paragraph_in_block(&mut block, &mut |p| {
                p.source_paragraph_id = id as u32;
            });
            lines.push(n);
            let (before, after) = (dice.up_to(1) as f32 * 7.0, dice.up_to(1) as f32 * 5.0);
            pag.push_block(block, before, after);
            match dice.up_to(24) {
                0 => pag.force_page_break(),
                1 => {
                    if dice.up_to(1) == 0 {
                        endnote_lines.push(1 + dice.up_to(11));
                        let n = endnote_lines.len();
                        endnote(&mut pag, n as u32, endnote_lines[n - 1]);
                    }
                    pag.balance_current_section_columns();
                    pag.set_columns(1 + dice.up_to(2) as u8, 20.0);
                }
                _ => {}
            }
        }
        let (pages, said) = pag.finish_with_notes();
        let gave_up = |page: usize| {
            said.iter()
                .any(|n| n.page as usize == page && n.reason != DegradeReason::KeepChainDropped)
        };
        let mut found = vec![0; lines.len()];
        let mut last = 0;
        let mut note_found = vec![0; note_lines.len()];
        let mut endnote_found = vec![0; endnote_lines.len()];
        for (at, page) in pages.iter().enumerate() {
            assert!(
                is_clear(page) && endnotes_are_clear(page) || gave_up(at),
                "seed {seed}: text in the notes of page {at}: {said:?}"
            );
            for e in &page.endnotes.entries {
                let paragraphs = e.blocks.iter().filter_map(LayoutBlock::as_paragraph);
                endnote_found[e.id as usize - 1] +=
                    paragraphs.map(|p| p.lines.len()).sum::<usize>();
            }
            let mut here: Vec<u32> = Vec::new();
            for block in &page.blocks {
                here.extend(collect_note_anchors(block).iter().map(|(a, _)| a.id));
                let mut id = 0;
                Paginator::for_each_paragraph_in_block(&mut block.clone(), &mut |p| {
                    id = p.source_paragraph_id as usize;
                });
                assert!(id >= last, "seed {seed}: {id} behind {last} on page {at}");
                last = id;
                found[id] += match block {
                    LayoutBlock::Paragraph(p) => p.lines.len(),
                    LayoutBlock::Table(t) => t.rows.len(),
                };
            }
            let entries = notes(page);
            /* Header, text, footer. */
            let begun = entries.iter().filter(|e| !e.2).map(|e| e.0);
            let own = here.contains(&14);
            let footers = begun.clone().position(|id| id == 14 && !own);
            assert!(
                footers.is_none_or(|i| i + 1 == begun.count()) || at > 0,
                "seed {seed}: a note behind the footer's on page {at}"
            );
            for (i, &(id, n, continued, _)) in entries.iter().enumerate() {
                let index = id as usize - 1;
                assert_eq!(continued, note_found[index] > 0, "seed {seed}, note {id}");
                note_found[index] += n;
                let waited = entries[..i].iter().any(|e| e.2) || at > 0;
                assert!(
                    continued || here.contains(&id) || waited || id as usize > TEXT_NOTES,
                    "seed {seed}: note {id} without its reference on page {at}"
                );
            }
            let goes_on = entries.last().is_some_and(|e| e.3);
            for id in here {
                assert!(
                    note_found[id as usize - 1] > 0 || goes_on,
                    "seed {seed}: the reference {id} on page {at} without its note"
                );
            }
        }
        assert_eq!(found, lines, "seed {seed}");
        assert_eq!(note_found[..note], note_lines[..note], "seed {seed}");
        assert_eq!(endnote_found, endnote_lines, "seed {seed}");
        for id in bands.into_iter().flatten().map(|id| id as usize) {
            assert_eq!(note_found[id - 1], note_lines[id - 1], "seed {seed}");
        }
        for (found, all) in note_found.iter().zip(&note_lines) {
            assert!(*found == 0 || found == all, "seed {seed}: a note twice");
        }
    }
}
