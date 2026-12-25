//! Issue #1359 - a page break between the rows of a merged cell and a picture
//! beside its text. The first test is a page of Word for the web (25 December
//! 2026): the rows fill the page, the text of the cell breaks above the line of
//! the picture, and what stays above may be nothing at all.

use super::tests::{LOGO, Object, Rect, open, pages_of, rect_of};
use super::*;
use crate::cell_note_tests::{caret_at, in_cell, insert};

/// A page has room for 34 lines of 20 pt, from 60 pt on.
const LINES: usize = 34;
const TOP: f32 = 60.0;
const BOTTOM: f32 = 740.0;

const PICTURE: Object<'_> = Object {
    size: (80, 100),
    apart: 6,
    ..LOGO
};

fn line(run: &str, text: &str) -> String {
    format!(
        "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"400\" w:lineRule=\"exact\"/>\
         </w:pPr>{run}<w:r><w:t>{text}</w:t></w:r></w:p>"
    )
}

/// `above` lines, then a table of `rows` rows of one line. The first cell is
/// merged over all of them and has six lines, `picture` beside the `at`-th.
fn document(above: usize, rows: usize, picture: Option<(usize, &Object<'_>)>, rtl: bool) -> String {
    let cell = |props: &str, width: u32, blocks: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>{props}</w:tcPr>{blocks}</w:tc>"
        )
    };
    let merged: String = (0..6)
        .map(|i| {
            let run = picture.filter(|(at, _)| *at == i).map(|(_, p)| p.run());
            let text = format!("line {} of the merged cell", i + 1);
            line(&run.unwrap_or_default(), &text)
        })
        .collect();
    let rows: String = (0..rows)
        .map(|r| {
            let first = match r {
                0 => cell("<w:vMerge w:val=\"restart\"/>", 4000, &merged),
                _ => cell("<w:vMerge/>", 4000, "<w:p/>"),
            };
            let beside = cell("", 2000, &line("", &format!("row {}", r + 1)));
            format!("<w:tr>{first}{beside}</w:tr>")
        })
        .collect();
    let bidi = if rtl { "<w:bidiVisual/>" } else { "" };
    format!(
        "{}<w:tbl><w:tblPr>{bidi}<w:tblW w:w=\"6000\" w:type=\"dxa\"/><w:tblLayout \
         w:type=\"fixed\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"4000\"/><w:gridCol \
         w:w=\"2000\"/></w:tblGrid>{rows}</w:tbl>{}",
        line("", "above").repeat(above),
        line("", "end")
    )
}

/// What a page shows of the table: its rows, the paragraphs of the merged cell
/// and where its part begins and ends.
#[derive(Debug, PartialEq)]
struct Part {
    rows: Vec<usize>,
    merged: Vec<usize>,
    from: f32,
    to: f32,
}

fn parts(pages: &[PageBox]) -> Vec<Option<Part>> {
    let part = |page: &PageBox| {
        let t = page.blocks.iter().find_map(LayoutBlock::as_table)?;
        let shown = t.rows.iter().flat_map(|r| &r.cells);
        let merged = shown
            .filter(|c| c.grid_col == 0 && c.v_merge == engine::VMergeRole::Restart)
            .flat_map(|c| (c.content_offset as usize..).take(c.content.len()));
        let from = page.margins.top + t.origin.y;
        Some(Part {
            rows: t.own_rows().map(|r| r.source_row as usize).collect(),
            merged: merged.collect(),
            from,
            to: from + t.size.height,
        })
    };
    pages.iter().map(part).collect()
}

/// The picture of the document and the page it is on.
fn picture_on(pages: &[PageBox]) -> (usize, Rect) {
    let all = pages.iter().enumerate();
    let found: Vec<_> = all
        .flat_map(|(i, page)| page.floats.iter().map(move |f| (i, rect_of(f))))
        .collect();
    let [one] = found[..] else {
        panic!("one picture: {found:?}")
    };
    one
}

#[test]
fn the_rows_fill_the_page_and_the_picture_goes_on_with_its_line() {
    /* The line the picture is beside, how many rows have room, and what Word
    shows of the cell on the first page and on the second. */
    type Shown = &'static [usize];
    let word: [(Option<usize>, usize, Shown, Shown); 3] = [
        (Some(0), 3, &[], &[0, 1, 2, 3, 4, 5]),
        (Some(2), 5, &[0, 1], &[2, 3, 4, 5]),
        (None, 3, &[0, 1, 2], &[3, 4, 5]),
    ];
    for (picture, room, above, below) in word {
        for rtl in [false, true] {
            let what = format!("picture beside line {picture:?}, right to left: {rtl}");
            let picture = picture.map(|at| (at, &PICTURE));
            let pages = pages_of(&open(&document(LINES - room, 6, picture, rtl), "", ""));
            let shown = parts(&pages);
            let [Some(first), Some(second)] = &shown[..] else {
                panic!("{what}: {shown:?}")
            };
            assert_eq!(first.rows, (0..room).collect::<Vec<_>>(), "{what}");
            assert_eq!(second.rows, (room..6).collect::<Vec<_>>(), "{what}");
            assert_eq!(
                (&first.merged[..], &second.merged[..]),
                (above, below),
                "{what}"
            );
            assert_eq!((first.to, second.from), (BOTTOM, TOP), "{what}");
            if picture.is_some() {
                let (page, object) = picture_on(&pages);
                assert_eq!((page, object[1]), (1, TOP), "{what}");
                assert!(object[3] <= second.to, "{what}: {object:?} {second:?}");
            }
        }
    }
}

/// Wherever the page ends: the picture stands whole on one page, inside the
/// part of the table there, the rows break where they do without it, and no
/// line is lost.
#[test]
fn no_page_end_cuts_the_picture() {
    let low = Object {
        down: ("paragraph", 30),
        ..PICTURE
    };
    let high = Object {
        down: ("paragraph", -25),
        ..PICTURE
    };
    for (at, picture) in [
        (0, &PICTURE),
        (2, &PICTURE),
        (5, &PICTURE),
        (1, &low),
        (3, &high),
    ] {
        let mut seen = std::collections::BTreeSet::new();
        for above in LINES - 14..LINES {
            let what = format!(
                "beside line {at}, down {:?}, {above} lines above",
                picture.down
            );
            let pages = pages_of(&open(
                &document(above, 6, Some((at, picture)), false),
                "",
                "",
            ));
            let shown: Vec<Part> = parts(&pages).into_iter().flatten().collect();
            let (page, object) = picture_on(&pages);
            let part = parts(&pages)[page].take();
            let part = part.unwrap_or_else(|| panic!("{what}: no table beside {object:?}"));
            assert!(object[1] > part.from - 0.1, "{what}: {object:?} {part:?}");
            assert!(object[3] < part.to + 0.1, "{what}: {object:?} {part:?}");
            assert!(part.to < BOTTOM + 0.1, "{what}: {part:?}");
            assert!(part.merged.contains(&at), "{what}: {part:?}");
            let rows: Vec<usize> = shown.iter().flat_map(|p| p.rows.clone()).collect();
            let mut once = rows.clone();
            once.dedup();
            assert_eq!(once, [0, 1, 2, 3, 4, 5], "{what}: {shown:?}");
            let mut lines: Vec<usize> = shown.iter().flat_map(|p| p.merged.clone()).collect();
            lines.dedup();
            assert_eq!(lines, [0, 1, 2, 3, 4, 5], "{what}: {shown:?}");
            let room = LINES - above;
            if room < 6 {
                assert_eq!(shown[0].rows.len(), room, "{what}: {shown:?}");
            }
            seen.insert((page, shown.len()));
        }
        /* On the first page, on the second one, the rows parted. */
        assert!(seen.contains(&(1, 2)), "beside line {at}: {seen:?}");
        assert!(
            seen.iter().any(|(page, _)| *page == 0),
            "beside line {at}: {seen:?}"
        );
    }
}

/// The same where a note asks for room at the foot of the page: the search for
/// a cut that leaves it does not cut the picture either.
#[test]
fn a_note_under_the_table_does_not_cut_the_picture() {
    let mut parted = 0;
    for above in LINES - 14..LINES {
        let body = document(above, 6, Some((2, &PICTURE)), false);
        let mut e = open(&body, "", "");
        /* The reference stands in the first row beside the merged cell. */
        caret_at(&mut e, &in_cell(&[(above as u32, 0, 1)], 3));
        insert(&mut e, engine::NoteKind::Footnote, "a note of the office");
        let pages = pages_of(&e);
        let (page, object) = picture_on(&pages);
        let part = parts(&pages)[page].take().expect("the table");
        assert!(object[3] < part.to + 0.1, "{above}: {object:?} {part:?}");
        assert!(part.to < BOTTOM - 10.0, "{above}: {part:?} over the note");
        parted += usize::from(parts(&pages).into_iter().flatten().count() > 1);
    }
    assert!(parted > 3, "{parted}");
}

/// A picture that no page has room for ends all the same.
#[test]
fn a_picture_higher_than_the_page_ends() {
    let tall = Object {
        size: (80, 900),
        ..PICTURE
    };
    for above in [0, 3, LINES - 4] {
        let e = open(&document(above, 5, Some((1, &tall)), false), "", "");
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(pages.len() <= 5, "{above}: {} pages", pages.len());
        assert!(info.degradations.len() <= 1, "{:?}", info.degradations);
        let mut rows: Vec<usize> = parts(&pages)
            .into_iter()
            .flatten()
            .flat_map(|p| p.rows)
            .collect();
        rows.dedup();
        assert_eq!(rows, [0, 1, 2, 3, 4], "{above}");
    }
}
