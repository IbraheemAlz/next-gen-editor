//! Issue #776 (oracle row J4) — a collapsed Backspace right after a letter
//! and its combining marks deletes the LAST mark alone, the next press the
//! one before it, then the bare letter; the arrows, a forward Delete and
//! Ctrl+Backspace step as before (whole grapheme clusters / words). The
//! rule is one line of the ONE planner (`Engine::collapsed_delete_plan` →
//! `delete_target_raw_in` → `engine::Paragraph::backspace_offset`), so it
//! is driven here through every door that planner serves: the body, a
//! table cell, a header, a header's cell, a footnote, a text box, and
//! review mode. What stays whole (emoji, …) is pinned in
//! `engine::backspace_tests`; the real-UI twin is
//! `ts/e2e/backspace-combining-mark.spec.ts`.

use super::story_tab_tests::{apply, engine_with, header_table_engine};
use super::*;
use bridge::HeaderFooterArea;

/// k-fatha, t-fatha, b-fatha: six code points, three clusters of 4 bytes.
const KATABA: &str = "كَتَبَ";

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn type_text(e: &mut Engine, text: &str) {
    ok(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

fn press(e: &mut Engine, forward: bool, by_word: bool) {
    ok(e, Command::DeleteAtCaret { forward, by_word });
}

fn backspace(e: &mut Engine) {
    press(e, false, false);
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    let s = e.selection.clone().expect("a selection");
    assert_eq!(s.anchor, s.caret, "a collapsed caret");
    s.caret
}

/// The text of the paragraph the caret is in, in the story it is in.
fn here(e: &Engine) -> String {
    let path = bridge_to_engine_path(caret(e).path);
    e.with_selection_doc(|d| {
        d.paragraph_at_path(&path)
            .expect("a paragraph")
            .text
            .clone()
    })
}

/// Type `KATABA` at the caret, then: Backspace takes the fatha, then the
/// bare beh; the caret stays at the end; one Undo brings both back (a
/// Backspace burst is one step, #774).
/// (A note's paragraph starts with its reference mark and a space.)
fn takes_the_mark_then_the_letter(e: &mut Engine, door: &str) {
    let lead = here(e);
    let at = lead.len() as u32;
    assert_eq!(caret(e).offset, at, "{door}: the caret is at the end");
    type_text(e, KATABA);
    assert_eq!(here(e), format!("{lead}{KATABA}"), "{door}");
    backspace(e);
    assert_eq!(here(e), format!("{lead}كَتَب"), "{door}: the fatha alone");
    assert_eq!(caret(e).offset, at + 10, "{door}");
    backspace(e);
    assert_eq!(here(e), format!("{lead}كَتَ"), "{door}: then the bare letter");
    assert_eq!(caret(e).offset, at + 8, "{door}");
    ok(e, Command::Undo);
    assert_eq!(here(e), format!("{lead}{KATABA}"), "{door}: undone");
}

#[test]
fn in_the_body() {
    let mut e = engine_with(DocumentTree::from_text(""));
    takes_the_mark_then_the_letter(&mut e, "body");
}

#[test]
fn in_a_table_cell() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    ok(
        &mut e,
        Command::InsertTable {
            at: BridgeBlockPath::top(0),
            rows: 2,
            cols: 2,
        },
    );
    assert!(caret(&e).path.steps.len() == 3, "the caret is in a cell");
    takes_the_mark_then_the_letter(&mut e, "table cell");
}

#[test]
fn in_a_header_and_in_its_table() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    takes_the_mark_then_the_letter(&mut e, "header");
    let (mut e, _) = header_table_engine();
    takes_the_mark_then_the_letter(&mut e, "header table cell");
}

#[test]
fn in_a_footnote() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    ok(
        &mut e,
        Command::InsertFootnote {
            at: Some(bpos_top(0, 4)),
        },
    );
    assert!(e.story_active());
    takes_the_mark_then_the_letter(&mut e, "footnote");
}

#[test]
fn in_a_text_box() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    ok(
        &mut e,
        Command::InsertTextBox {
            at: Some(bpos_top(0, 4)),
            width_emu: 1_828_800,
            height_emu: 914_400,
        },
    );
    assert!(e.story_active());
    takes_the_mark_then_the_letter(&mut e, "text box");
}

/// A shadda with a vowel: one press for the vowel, one for the shadda.
#[test]
fn a_shadda_and_its_vowel_take_a_press_each() {
    let mut e = engine_with(DocumentTree::from_text(""));
    type_text(&mut e, "\u{628}\u{651}\u{64E}");
    backspace(&mut e);
    assert_eq!(here(&e), "\u{628}\u{651}");
    backspace(&mut e);
    assert_eq!(here(&e), "\u{628}");
    backspace(&mut e);
    assert_eq!(here(&e), "");
}

/// The arrows and a forward Delete still take the cluster whole, and
/// Ctrl+Backspace the word.
#[test]
fn the_other_steps_are_unchanged() {
    let mut e = engine_with(DocumentTree::from_text(""));
    type_text(&mut e, KATABA);
    /* Right is logically backward in this RTL paragraph (#731: typing
    Arabic turned it). */
    ok(
        &mut e,
        Command::MoveCaret {
            direction: MoveDirection::Right,
            extend: false,
        },
    );
    assert_eq!(caret(&e).offset, 8, "the arrow steps beh + fatha");
    press(&mut e, true, false);
    assert_eq!(here(&e), "كَتَ", "Delete takes beh + fatha");
    ok(&mut e, Command::Undo);
    ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(0, 12),
                end: bpos_top(0, 12),
            },
            caret: bpos_top(0, 12),
        },
    );
    press(&mut e, false, true);
    assert_eq!(here(&e), "", "Ctrl+Backspace takes the word");
}

/// Review mode: the mark alone is recorded as deleted and the caret steps
/// over it; the next press records the letter. The reviewer's own
/// insertion goes outright, a mark at a time.
#[test]
fn review_mode_records_the_mark_alone() {
    let mut e = engine_with(DocumentTree::from_text(KATABA));
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(0, 12),
                end: bpos_top(0, 12),
            },
            caret: bpos_top(0, 12),
        },
    );
    let deleted = |e: &Engine| -> Vec<(u32, u32)> {
        e.undo.current().blocks[0]
            .as_paragraph()
            .expect("a paragraph")
            .revisions
            .iter()
            .filter(|r| r.kind == engine::RevisionKind::Delete)
            .map(|r| (r.start, r.end))
            .collect()
    };
    backspace(&mut e);
    assert_eq!(here(&e), KATABA, "nothing removed");
    assert_eq!(deleted(&e), [(10, 12)], "the fatha alone");
    assert_eq!(caret(&e).offset, 10, "the caret stepped over it");
    let accepted = e.undo.current().resolve_all_revisions(true);
    assert_eq!(accepted.to_plain_text(), "كَتَب");
    backspace(&mut e);
    assert_eq!(caret(&e).offset, 8);
    let accepted = e.undo.current().resolve_all_revisions(true);
    assert_eq!(accepted.to_plain_text(), "كَتَ");
    /* The reviewer's own typing. */
    let mut e = engine_with(DocumentTree::from_text(""));
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    type_text(&mut e, KATABA);
    backspace(&mut e);
    assert_eq!(here(&e), "كَتَب");
    backspace(&mut e);
    assert_eq!(here(&e), "كَتَ");
    assert_eq!(deleted(&e), [], "own insertions leave no deletion");
}
