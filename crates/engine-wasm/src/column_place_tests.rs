//! Epic #555 row 40 — the place in the line, where Up and Down lead from one
//! part of a page into another with other columns.
//!
//! Word for the web, `nge-100-columns.docx`, 25 December 2026, x of the caret
//! on the screen (the columns begin at 505 and at 749):
//!
//! - One step: second column 763, text below 763. Text below 830, second
//!   column 832. Text below 560, the second column does not reach there: 805,
//!   as far behind its edge.
//! - Up and Down again: 560, 805, 803, not back to 560.
//! - Title 763, first column to the end of its lines, second column to the end
//!   (885), text below 888.
//! - 850, a short last line to its end (644), first column of the next part
//!   642.
//! - Inside a part 850, the end of a short line, and up again 853.

use super::line_columns_tests::{here, in_order, press, put, text_here};
use super::review_record_tests::{A4, open, p};
use super::table_delete_command_tests::grid;
use super::*;
use crate::tests::test_engine_with_doc;
use crate::varied_documents::{Rng, With, varied_document};
use MoveDirection::{Down, Up};
use format_docx::test_fixtures as fx;

/// The edges of the text of [`A4`], and of two columns 36 pt apart in it.
const TEXT: (f32, f32) = (72.0, 523.3);
const COLUMNS: [(f32, f32); 2] = [(72.0, 279.65), (315.65, 523.3)];
/// How wide a digit is, and how far a caret stop is from any place at most.
const DIGIT: f32 = 6.117;
const NEAR: f32 = 0.6 * DIGIT;

/// A line of `n` digits, from the right in a right-to-left paragraph.
fn digits(n: usize, rtl: bool, props: &str) -> String {
    let line: String = (0..n).map(|i| char::from(b'0' + (i % 10) as u8)).collect();
    let bidi = if rtl { "<w:bidi/>" } else { "" };
    format!("<w:p><w:pPr>{bidi}{props}</w:pPr><w:r><w:t>{line}</w:t></w:r></w:p>")
}

/// [`A4`] that starts where the text in front of it ends, `more` in it.
fn section(more: &str) -> String {
    let kind = "<w:sectPr><w:type w:val=\"continuous\"/>";
    let end = format!("{more}</w:sectPr>");
    A4.replace("<w:sectPr>", kind).replace("</w:sectPr>", &end)
}

fn two(rtl: bool) -> String {
    let bidi = if rtl { "<w:bidi/>" } else { "" };
    section(&format!("<w:cols w:num=\"2\" w:space=\"720\"/>{bidi}"))
}

/// The digits of a line across the page, of one in a column, of a short one.
const LONG: usize = 73;
const FULL: usize = 33;
const SHORT: usize = 10;

/// Lines 0 and 1, a long and a short one, stand over two columns, 2 to 6 in
/// the first and 7 to 11 in the second of them, 12 to 14 below: long, short,
/// long.
fn newsletter(rtl: bool) -> Engine {
    let one = section(if rtl { "<w:bidi/>" } else { "" });
    let body = [
        digits(LONG, rtl, ""),
        digits(SHORT, rtl, &one),
        digits(FULL, rtl, "").repeat(9),
        digits(FULL, rtl, &two(rtl)),
        digits(LONG, rtl, ""),
        digits(SHORT, rtl, ""),
        digits(LONG, rtl, ""),
    ]
    .concat();
    let e = open(&fx::settings_docx(&body, &one, "", ""));
    let mut parts: Vec<_> = (e.document_geometry().expect("lines").iter())
        .map(|l| l.column.order)
        .collect();
    parts.sort_unstable();
    let count = |order| parts.iter().filter(|o| **o == (0, order)).count();
    let shown = [(0, 0), (1, 0), (1, 1), (2, 0)].map(count);
    assert_eq!((shown, parts.len()), ([2, 5, 5, 3], 15), "{parts:?}");
    e
}

/// The caret in line `n` of the text at the place nearest to `x`.
fn put_at(e: &mut Engine, n: usize, x: f32) {
    let (path, start) = in_order(e).swap_remove(n);
    let lines = e.document_geometry().expect("lines");
    let line = lines
        .iter()
        .find(|l| (&l.path, l.start_byte) == (&path, start))
        .expect("the line");
    let offset = nearest_slot_by_x(&line.slots, x).expect("a stop").byte;
    put(e, BridgeLogicalPos { path, offset });
    assert!((here(e).x - x).abs() < NEAR, "{x}: {:?}", here(e));
}

/// The place in every line of a walk, `n` lines at `x` for each `(n, x)`.
#[track_caller]
fn walk(e: &mut Engine, (direction, extend): (MoveDirection, bool), want: &[(usize, f32)]) {
    let want: Vec<f32> = want
        .iter()
        .flat_map(|(n, x)| std::iter::repeat_n(*x, *n))
        .collect();
    let from = here(e).x;
    let found: Vec<f32> = want
        .iter()
        .map(|_| {
            press(e, direction, extend);
            here(e).x
        })
        .collect();
    let near = |(a, b): (&f32, &f32)| (a - b).abs() < NEAR;
    assert!(
        found.iter().zip(&want).all(near),
        "{direction:?} from {from}:\n{found:?}\n{want:?}"
    );
}

/// The columns of [`newsletter`] in the order they are read.
fn read(rtl: bool) -> [(f32, f32); 2] {
    let [left, right] = COLUMNS;
    if rtl { [right, left] } else { [left, right] }
}

/// Where a line of `n` digits in `column` ends.
fn end_in(column: (f32, f32), n: usize, rtl: bool) -> f32 {
    match rtl {
        true => column.1 - n as f32 * DIGIT,
        false => column.0 + n as f32 * DIGIT,
    }
}

/// One step into a part with other columns: the same place on the page.
#[test]
fn a_step_into_other_columns_keeps_the_place_on_the_page() {
    for (rtl, extend) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut e = newsletter(rtl);
        let [one, two] = read(rtl);
        let end = |column, n| end_in(column, n, rtl);
        let (up, down) = ((Up, extend), (Down, extend));
        let short = end(TEXT, SHORT);
        for part in [0.2, 0.5, 0.8] {
            let within = |c: (f32, f32)| c.0 + (c.1 - c.0) * part;
            let (one, two) = (within(one), within(two));
            for (from, x, way, to) in [
                (11, two, down, two),
                (12, two, up, two),
                /* It does not reach there: as far from its edge. */
                (12, one, up, two),
                /* The same part: as far from its edge. */
                (6, one, down, two),
                (7, two, up, one),
            ] {
                put_at(&mut e, from, x);
                walk(&mut e, way, &[(1, to)]);
            }
            /* Out of the first column into a short line and on. */
            put_at(&mut e, 2, one);
            let on_short = if rtl { one.max(short) } else { one.min(short) };
            walk(&mut e, up, &[(1, on_short), (1, one)]);
        }
        put_at(&mut e, 1, short);
        walk(&mut e, down, &[(5, short)]);
    }
}

/// The chains measured in Word: what the caret remembered before is forgotten
/// at the step into a part with other columns, and kept inside a part.
#[test]
fn a_step_into_other_columns_starts_from_the_caret() {
    for (rtl, extend) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut e = newsletter(rtl);
        let [one, two] = read(rtl);
        let end = |column, n| end_in(column, n, rtl);
        let mid = |c: (f32, f32)| (c.0 + c.1) / 2.0;
        let (over_one, over_two) = (mid(one), mid(two));
        let (up, down) = ((Up, extend), (Down, extend));

        /* 560, 805, 803. */
        put_at(&mut e, 12, over_one);
        walk(&mut e, up, &[(1, over_two)]);
        walk(&mut e, down, &[(1, over_two)]);

        /* All the way up and down again. */
        put_at(&mut e, 12, over_one);
        let short = end(TEXT, SHORT);
        let into = short - end(TEXT, 0);
        walk(
            &mut e,
            up,
            &[(5, over_two), (5, over_one), (1, short), (1, over_one)],
        );
        let under_short = [one, two].map(|c| end(c, 0) + into);
        walk(
            &mut e,
            down,
            &[(1, short), (5, under_short[0]), (5, under_short[1])],
        );
        walk(&mut e, down, &[(1, under_short[1])]);

        /* 763, the ends of both columns' lines, 888. */
        let mut e = titled(rtl);
        put_at(&mut e, 0, over_two);
        let ends = [one, two].map(|c| end(c, FULL));
        walk(&mut e, down, &[(5, ends[0]), (5, ends[1]), (1, ends[1])]);

        /* 850, 644, 853; and 850, 644, 642 where the next part begins. */
        let mut e = newsletter(rtl);
        put_at(&mut e, 12, over_two);
        walk(&mut e, down, &[(1, short), (1, over_two)]);
        walk(&mut e, up, &[(1, short), (1, over_two)]);
        put_at(&mut e, 0, over_one);
        walk(&mut e, down, &[(1, short), (1, under_short[0])]);
    }
}

/// One long line over two columns, and one below them.
fn titled(rtl: bool) -> Engine {
    let one = section(if rtl { "<w:bidi/>" } else { "" });
    let body = [
        digits(LONG, rtl, &one),
        digits(FULL, rtl, "").repeat(9),
        digits(FULL, rtl, &two(rtl)),
        digits(LONG, rtl, ""),
    ]
    .concat();
    open(&fx::settings_docx(&body, &one, "", ""))
}

/// Spaces at the end of a full line hang over the edge of its column: that is
/// still the end of the line, and of the text below it.
#[test]
fn the_end_of_a_full_line_stays_the_end() {
    let one = section("");
    let full = format!("{}{}{}", "7".repeat(33), " ".repeat(12), "7".repeat(20));
    let body = [
        digits(LONG, false, &one),
        p(&full).repeat(7),
        digits(FULL, false, &two(false)).replace("</w:t>", "            </w:t>"),
        digits(LONG, false, ""),
    ]
    .concat();
    let body = body.replace("<w:t>", "<w:t xml:space=\"preserve\">");
    let mut e = open(&fx::settings_docx(&body, &one, "", ""));
    let above = in_order(&e).len() - 2;
    put_at(&mut e, above, 330.0);
    assert_eq!(here(&e).column.order.1, (1, 1), "in the second column");
    press(&mut e, MoveDirection::LineEnd, false);
    assert!(here(&e).x > TEXT.1 - NEAR, "{:?}", here(&e));
    walk(&mut e, (Down, false), &[(1, TEXT.0 + LONG as f32 * DIGIT)]);
}

/// Over the caret is the cell of a table, wherever its column stands.
#[test]
fn the_cell_over_the_caret_is_the_one_it_goes_to() {
    let one = section("");
    let column_break = "<w:p><w:r><w:br w:type=\"column\"/></w:r></w:p>";
    let last = digits(FULL, false, &two(false));
    let body = [
        &digits(LONG, false, &one),
        &p("first"),
        column_break,
        &grid(3, 3),
        &last,
        &digits(LONG, false, ""),
    ]
    .concat();
    let mut e = open(&fx::settings_docx(&body, &one, "", ""));
    let below = in_order(&e).len() - 1;
    for (cell, x) in [(0, 340.0), (1, 420.0), (2, 490.0)] {
        put_at(&mut e, below, x);
        press(&mut e, Up, false);
        for row in (0..3).rev() {
            press(&mut e, Up, false);
            assert_eq!(text_here(&e), format!("r{row}c{cell}"), "at {x}");
        }
        for row in 1..3 {
            press(&mut e, Down, false);
            assert_eq!(text_here(&e), format!("r{row}c{cell}"), "at {x}");
        }
        walk(&mut e, (Down, false), &[(2, x)]);
    }
}

/// A step of a window's height goes by the page as well, and the arrows on
/// from there.
#[test]
fn a_page_step_keeps_the_place_too() {
    let mut e = titled(false);
    e.lazy_layout.viewport_h = 40.0;
    let x = (COLUMNS[1].0 + COLUMNS[1].1) / 2.0;
    put_at(&mut e, 0, x);
    let part = |e: &Engine| here(e).column.order.1;
    walk(&mut e, (MoveDirection::PageDown, false), &[(1, x)]);
    assert_eq!(part(&e), (1, 1), "the column under the caret");
    while part(&e).0 == 1 {
        walk(&mut e, (Down, false), &[(1, x)]);
    }
    walk(&mut e, (MoveDirection::PageUp, false), &[(1, x)]);
}

/// Two columns that go on on pages with mirrored margins: as far into the
/// column on each of them.
#[test]
fn mirrored_margins_move_the_place_with_the_text() {
    let sides = "w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\"";
    assert!(A4.contains(sides));
    let sect = A4
        .replace(sides, "w:right=\"720\" w:bottom=\"1440\" w:left=\"2160\"")
        .replace(
            "<w:sectPr>",
            "<w:sectPr><w:cols w:num=\"2\" w:space=\"720\"/>",
        );
    let body = digits(FULL, false, "").repeat(230);
    let source = fx::settings_docx(&body, &sect, "<w:mirrorMargins/>", "");
    let mut e = open(&source);
    e.lazy_layout.min_target_y = 1.0e9;
    let lines = in_order(&e).len();
    put_at(&mut e, 0, 200.0);
    let into = |e: &Engine| here(e).x - here(e).column.left;
    let began = into(&e);
    let mut lefts = std::collections::BTreeSet::new();
    for direction in [Down, Up] {
        for _ in 1..lines {
            press(&mut e, direction, false);
            assert!((into(&e) - began).abs() < 0.1, "{:?}", here(&e));
            lefts.insert(here(&e).column.left as i32);
        }
    }
    assert_eq!(lefts.len(), 4, "two columns, two sides: {lefts:?}");
}

/// Issue #1003 — a section with side margins of its own begins on a page it
/// did not open: the same place there, and on the next page, which is its own.
#[test]
fn a_section_with_its_own_margins_keeps_the_place() {
    let one = section("");
    let sides = "w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\"";
    let own = one.replace(sides, "w:right=\"2160\" w:bottom=\"1440\" w:left=\"2880\"");
    assert_ne!(own, one);
    let body = [digits(LONG, false, &one), digits(45, false, "").repeat(80)].concat();
    let mut e = open(&fx::settings_docx(&body, &own, "", ""));
    e.lazy_layout.min_target_y = 1.0e9;
    /* 28 pt behind the edge of the first is in front of the second. */
    for (x, there) in [(300.0, 300.0), (100.0, 172.0)] {
        put_at(&mut e, 0, x);
        walk(&mut e, (Down, false), &[(80, there)]);
        assert!(here(&e).column.page() > 0, "it goes on");
    }
}

/// In any document: into a part of the page with other columns that reaches to
/// the caret, no other place of the line is nearer to it.
#[test]
fn no_other_place_of_the_line_is_nearer() {
    let with = With {
        columns: true,
        sections: true,
        fields: true,
        ..With::default()
    };
    let mut steps = 0;
    for seed in 0..12 {
        let mut rng = Rng::new(seed);
        let mut e = test_engine_with_doc(varied_document(&mut rng, 24, with));
        e.lazy_layout.min_target_y = 1.0e9;
        let lines = e.document_geometry().expect("lines");
        let (path, offset) = in_order(&e).swap_remove(0);
        put(&mut e, BridgeLogicalPos { path, offset });
        for direction in [Down, Up] {
            for _ in 0..lines.len() {
                for _ in 0..rng.below(4) {
                    press(&mut e, MoveDirection::Right, false);
                }
                let was = here(&e);
                press(&mut e, direction, false);
                let now = here(&e);
                let part = |c: &line_columns::LineColumn| (c.order.0, c.order.1.0);
                let same_page = was.column.page() == now.column.page();
                let reaches = now.column.left <= was.x && was.x <= now.column.right;
                if part(&was.column) == part(&now.column) || !same_page || !reaches {
                    continue;
                }
                steps += 1;
                let stops = lines
                    .iter()
                    .filter(|l| l.column == now.column && (l.y_top - now.y).abs() < 0.5)
                    .flat_map(|l| l.slots.iter().map(|s| (s.x - was.x).abs()));
                let least = stops.fold(f32::INFINITY, f32::min);
                assert!(
                    (now.x - was.x).abs() <= least.max(0.0) + 0.5,
                    "seed {seed}: {was:?} to {now:?}, {least} away"
                );
            }
        }
    }
    assert!(steps > 10, "{steps} steps between parts");
}
