//! Issue #1351 — a date that Enter cut into two lines, and F9.

use super::*;
use crate::caret_in_result::tests::{dated, file, keys, marked, ok, opened, saved, with_field};
use crate::review_record_tests::caret;

fn paragraphs(e: &Engine) -> Vec<String> {
    let doc = e.undo.stored();
    let all = (0..doc.blocks.len() as u32).filter_map(|i| doc.nth_paragraph(i));
    all.map(marked).collect()
}

fn enter(e: &mut Engine) {
    ok(e, Command::SplitParagraph { at: None });
}

fn place(e: &Engine) -> (u32, u32) {
    let at = &e.selection.as_ref().expect("a caret").caret;
    let engine::PathStep::Block(b) = bridge_to_engine_path(at.path.clone()).steps[0] else {
        panic!("a block");
    };
    (b, at.offset)
}

/// The issue: Enter behind the day, F9. One line again with today's date, one
/// undo step, and the caret stays with the text it stood in.
#[test]
fn an_update_makes_a_cut_date_one_again() {
    let mut e = opened(&dated());
    caret(&mut e, 0, 10);
    enter(&mut e);
    assert_eq!(paragraphs(&e), ["Riyadh, 24", "/12/2026 is it."]);
    /* Behind the date, on the second line. */
    caret(&mut e, 1, 12);
    ok(&mut e, Command::UpdateFields);
    assert_eq!(paragraphs(&e), ["Riyadh, [24/12/2026] is it."]);
    assert_eq!(place(&e), (0, 22));
    assert_eq!(saved(&mut e), "Riyadh, [24/12/2026] is it.");
    ok(&mut e, Command::Undo);
    assert_eq!(paragraphs(&e), ["Riyadh, 24", "/12/2026 is it."]);
    ok(&mut e, Command::Redo);
    assert_eq!(paragraphs(&e), ["Riyadh, [24/12/2026] is it."]);
    /* Up to date: nothing more to do. */
    let steps = e.undo.revision();
    ok(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.revision(), steps);
}

/// Cut twice, with words typed between, everything selected; and what stands
/// below moves up.
#[test]
fn everything_in_the_result_goes_with_the_update() {
    let body = with_field(
        "Riyadh, ",
        "DATE \\@ \"dd/MM/yyyy\"",
        "01/05/2026",
        " is it.",
    );
    let mut e = opened(&file(&(body + &crate::review_record_tests::p("Below"))));
    caret(&mut e, 0, 10);
    enter(&mut e);
    keys(&mut e, "or");
    enter(&mut e);
    assert_eq!(paragraphs(&e).len(), 4);
    ok(&mut e, Command::SelectAll);
    ok(&mut e, Command::UpdateFields);
    assert_eq!(paragraphs(&e), ["Riyadh, [24/12/2026] is it.", "Below"]);
    let selection = e.selection.clone().expect("a selection");
    let ends = ordered(selection.anchor, selection.caret);
    assert_eq!((ends.0.offset, ends.1.offset), (0, 5));
    assert_eq!(ends.1.path, bpos_top(1, 0).path);
}

/// In a header, where the caret is; the dates of the text wait for an F9
/// there.
#[test]
fn a_cut_date_in_a_header() {
    let mut e = opened(&dated());
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    let kind = bridge::FieldKind::Date;
    ok(&mut e, Command::InsertField { at: None, kind });
    keys(&mut e, " on");
    caret(&mut e, 0, 2);
    enter(&mut e);
    let story = |e: &Engine| {
        e.with_selection_doc(|d| {
            let all = (0..d.blocks.len() as u32).filter_map(|i| d.nth_paragraph(i));
            all.map(marked).collect::<Vec<_>>()
        })
    };
    assert_eq!(story(&e), ["12", "/24/2026 on"]);
    ok(&mut e, Command::UpdateFields);
    assert_eq!(story(&e), ["[12/24/2026] on"]);
    assert_eq!(place(&e), (0, 2));
}

/// What an update has no value for stays as it is: a date without a clock, an
/// author nobody named; and in review mode every cut date does.
#[test]
fn a_result_without_a_new_value_stays_cut() {
    let mut e = crate::review_record_tests::open(&dated());
    caret(&mut e, 0, 10);
    enter(&mut e);
    ok(&mut e, Command::UpdateFields);
    assert_eq!(paragraphs(&e), ["Riyadh, 01", "/05/2026 is it."]);

    let mut e = opened(&dated());
    caret(&mut e, 0, 10);
    enter(&mut e);
    crate::review_record_tests::track(&mut e, true);
    ok(&mut e, Command::UpdateFields);
    assert_eq!(paragraphs(&e), ["Riyadh, 24", "/12/2026 is it."]);
}
