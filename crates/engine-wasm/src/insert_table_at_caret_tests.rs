//! Issues #600 / #754 / #759 / #771 / #779 — the toolbar's Insert Table
//! (`Command::InsertTableAtCaret`) and Enter above a table that starts its
//! container, driven through `Engine::apply` (oracle epic #733).
//!
//! - #600 (F5): a mid-text caret splits its paragraph around the table, a
//!   caret at a paragraph's start puts the table above it; resolved against
//!   the ENGINE's live caret (no shell mirror, so a click then the toolbar
//!   can never insert at the previous caret).
//! - #754: the new table spans the text column (A4: 9 026 twips).
//! - #771 (F1 / F5 / F6): the new cells type in the insertion point's
//!   formatting; a Tab-added row in the formatting of the cell above it.
//! - #779 (J7): a table inserted from a right-to-left paragraph is a
//!   right-to-left table.
//! - #759 (D4): Enter at the start of the first cell of a table that starts
//!   the document puts an empty paragraph above the table.

use super::*;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    block_on(e.apply(cmd))
}

fn run(e: &mut Engine, cmd: Command) -> Event {
    let name = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{name}: {evt:?}");
    let sel = e.selection.as_ref().expect("a selection");
    e.with_selection_doc(|doc| {
        assert_eq!(
            clamp_pos(doc, sel.caret.clone()),
            sel.caret,
            "{name}: caret escaped"
        );
    });
    #[cfg(feature = "fuzz-native")]
    e.check_invariants_for_fuzzing()
        .unwrap_or_else(|err| panic!("{name}: invariants: {err}"));
    evt
}

fn b(idx: u32) -> BridgePathStep {
    BridgePathStep::Block { idx }
}

fn c(row: u32, col: u32) -> BridgePathStep {
    BridgePathStep::Cell { row, col }
}

fn pos(steps: Vec<BridgePathStep>, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset,
    }
}

fn caret_at(e: &mut Engine, at: BridgeLogicalPos) {
    run(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        },
    );
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

fn insert_table(e: &mut Engine, rows: u32, cols: u32) {
    run(e, Command::InsertTableAtCaret { rows, cols });
}

fn type_text(e: &mut Engine, text: &str) {
    run(
        e,
        Command::InsertText {
            text: text.into(),
            at: None,
        },
    );
}

fn paras(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()))
}

/// Every top-level block: a paragraph's text, a table as `RxC`.
fn body(e: &Engine) -> Vec<String> {
    e.undo
        .current()
        .blocks
        .iter()
        .map(|b| match b {
            engine::Block::Paragraph(p) => p.text.clone(),
            engine::Block::Table(t) => format!(
                "{}x{}",
                t.rows.len(),
                t.rows.first().map_or(0, |r| r.cells.len())
            ),
        })
        .collect()
}

fn table(e: &Engine, i: usize) -> engine::Table {
    e.undo.current().blocks[i]
        .as_table()
        .expect("a table")
        .clone()
}

fn cell_para(t: &engine::Table, row: usize, col: usize) -> engine::Paragraph {
    t.rows[row].cells[col].blocks[0]
        .as_paragraph()
        .expect("a cell paragraph")
        .clone()
}

/// The size of the character before byte `at` of the paragraph at `steps`.
fn size_before(e: &Engine, steps: Vec<BridgePathStep>, at: u32) -> Option<f32> {
    e.undo
        .current()
        .paragraph_at_path(&bridge_to_engine_path(BridgeBlockPath { steps }))
        .expect("a paragraph")
        .typing_style_at(at)
        .font_size
}

fn size28(e: &mut Engine, steps: Vec<BridgePathStep>, len: u32) {
    run(
        e,
        Command::ApplyFormatting {
            range: Some(BridgeLogicalRange {
                start: pos(steps.clone(), 0),
                end: pos(steps, len),
            }),
            attrs: TextAttrsPatch {
                bold: None,
                italic: None,
                underline: None,
                strike: None,
                font_family: None,
                font_size: Some(28.0),
                color: None,
                bg_color: None,
                script: None,
                language: None,
                caps: None,
                small_caps: None,
                font_slot: None,
                effects: None,
            },
        },
    );
}

/// Issue #600 (oracle F5) — `Af|ter`, the toolbar's Insert Table: `Af`,
/// the table, `ter`; the caret in the first cell; ONE undo step that
/// restores `After`. Before, the table went after the whole paragraph.
#[test]
fn the_toolbar_insert_splits_a_mid_text_paragraph() {
    let mut e = tests::test_engine_with_doc(paras(&["Before", "After"]));
    caret_at(&mut e, pos(vec![b(1)], 2));
    let depth = e.undo.depth();
    insert_table(&mut e, 2, 2);
    assert_eq!(body(&e), ["Before", "Af", "2x2", "ter"]);
    assert_eq!(caret(&e), pos(vec![b(2), c(0, 0), b(0)], 0));
    assert_eq!(e.undo.depth(), depth + 1, "one undo step");
    type_text(&mut e, "x");
    assert_eq!(cell_para(&table(&e, 2), 0, 0).text, "x");

    run(&mut e, Command::Undo);
    run(&mut e, Command::Undo);
    assert_eq!(body(&e), ["Before", "After"]);
}

/// Issue #600 — at the start of a paragraph the table goes above it; in a
/// table cell the cell's paragraph is split and the table nests there.
#[test]
fn the_toolbar_insert_goes_above_a_paragraph_and_nests_in_a_cell() {
    let mut e = tests::test_engine_with_doc(paras(&["one", "two"]));
    caret_at(&mut e, pos(vec![b(1)], 0));
    insert_table(&mut e, 1, 2);
    assert_eq!(body(&e), ["one", "1x2", "two"]);

    type_text(&mut e, "abcd");
    caret_at(&mut e, pos(vec![b(1), c(0, 0), b(0)], 2));
    insert_table(&mut e, 1, 1);
    let host = &table(&e, 1).rows[0].cells[0];
    let texts: Vec<String> = host
        .blocks
        .iter()
        .map(|b| match b {
            engine::Block::Paragraph(p) => p.text.clone(),
            engine::Block::Table(_) => "[table]".into(),
        })
        .collect();
    assert_eq!(texts, ["ab", "[table]", "cd"]);
    assert_eq!(caret(&e), pos(vec![b(1), c(0, 0), b(1), c(0, 0), b(0)], 0));
}

/// Issue #600 — no caret is a typed refusal, nothing pushed.
#[test]
fn the_toolbar_insert_without_a_caret_is_refused() {
    let mut e = tests::test_engine_with_doc(paras(&["x"]));
    e.selection = None;
    let depth = e.undo.depth();
    let evt = apply(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
    assert!(
        matches!(
            evt,
            Event::Error {
                kind: Some(bridge::ErrorKind::NoSelection),
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(e.undo.depth(), depth);
}

/// Issues #754 / #939 — the new table spans the text column (A4, 1 in
/// margins: 9 026 twips) with its outer lines, half a point each; before
/// Word 2013 its text does, and its lines stand outside it.
#[test]
fn the_new_table_spans_the_text_column() {
    for (doc, twips) in [
        (in_word_2013_mode(paras(&["x"])), 9026 - 10),
        (paras(&["x"]), 9026 + 2 * 108),
    ] {
        let mut e = tests::test_engine_with_doc(doc);
        caret_at(&mut e, pos(vec![b(0)], 1));
        insert_table(&mut e, 2, 3);
        assert_eq!(table(&e, 1).grid.iter().sum::<i32>(), twips);
    }
}

/// Issue #771 (oracle F1 / F5) — in a 28 pt paragraph the new cells type at
/// 28 pt; Tab in the last cell adds a row whose cells type at 28 pt too.
#[test]
fn new_cells_and_a_tab_added_row_type_in_the_insertion_formatting() {
    let mut e = tests::test_engine_with_doc(paras(&["After"]));
    size28(&mut e, vec![b(0)], 5);
    caret_at(&mut e, pos(vec![b(0)], 5));
    insert_table(&mut e, 1, 2);
    type_text(&mut e, "a");
    assert_eq!(size_before(&e, vec![b(1), c(0, 0), b(0)], 1), Some(28.0));

    /* Tab to the last cell, type, Tab again: a new row. */
    run(&mut e, Command::TabKey { shift: false });
    type_text(&mut e, "b");
    run(&mut e, Command::TabKey { shift: false });
    assert_eq!(
        table(&e, 1).rows.len(),
        2,
        "Tab in the last cell adds a row"
    );
    assert_eq!(caret(&e).path.steps, [b(1), c(1, 0), b(0)]);
    type_text(&mut e, "N");
    assert_eq!(size_before(&e, vec![b(1), c(1, 0), b(0)], 1), Some(28.0));
}

/// Issue #771 (oracle F6) — a table nested in a 28 pt cell types at 28 pt.
#[test]
fn a_nested_table_types_in_its_cells_formatting() {
    let mut e = tests::test_engine_with_doc(paras(&["x"]));
    caret_at(&mut e, pos(vec![b(0)], 1));
    insert_table(&mut e, 1, 1);
    type_text(&mut e, "c11");
    size28(&mut e, vec![b(1), c(0, 0), b(0)], 3);
    caret_at(&mut e, pos(vec![b(1), c(0, 0), b(0)], 3));
    insert_table(&mut e, 1, 1);
    type_text(&mut e, "n");
    assert_eq!(
        size_before(&e, vec![b(1), c(0, 0), b(1), c(0, 0), b(0)], 1),
        Some(28.0)
    );
}

/// Issue #779 (oracle J7) — from a right-to-left paragraph (set on the
/// toolbar, or made right-to-left by the Arabic text typed into it, #731)
/// the toolbar inserts a right-to-left table; a left-to-right one stays
/// left-to-right.
#[test]
fn a_table_from_a_right_to_left_paragraph_is_right_to_left() {
    let mut e = tests::test_engine_with_doc(paras(&["abc"]));
    run(
        &mut e,
        Command::SetParagraphDirection {
            range: Some(BridgeLogicalRange {
                start: pos(vec![b(0)], 0),
                end: pos(vec![b(0)], 0),
            }),
            direction: Direction::Rtl,
        },
    );
    caret_at(&mut e, pos(vec![b(0)], 3));
    insert_table(&mut e, 2, 2);
    let t = table(&e, 1);
    assert!(t.props.bidi_visual, "a right-to-left table");
    assert_eq!(
        cell_para(&t, 0, 0).props.direction,
        Some(engine::TextDirection::Rtl)
    );

    /* Arabic typed into an empty paragraph makes it right-to-left (#731's
    auto-direction, a direct `<w:bidi/>`). */
    let mut e = tests::test_engine_with_doc(paras(&[""]));
    caret_at(&mut e, pos(vec![b(0)], 0));
    type_text(&mut e, "\u{645}\u{631}\u{62D}\u{628}\u{627}");
    insert_table(&mut e, 1, 2);
    assert!(
        table(&e, 1).props.bidi_visual,
        "typed Arabic: right-to-left"
    );

    let mut e = tests::test_engine_with_doc(paras(&["abc"]));
    caret_at(&mut e, pos(vec![b(0)], 3));
    insert_table(&mut e, 1, 2);
    assert!(!table(&e, 1).props.bidi_visual);
}

/// Issue #759 (oracle D4) — a table that starts the document: Ctrl+Home,
/// Enter, `T` → `T` in a new paragraph above the table, `c11` untouched.
/// Before, the cell was split (`Tc11` on the cell's second line).
#[test]
fn enter_at_the_start_of_a_leading_table_adds_a_paragraph_above() {
    let doc = paras(&[""]).insert_table(engine::BlockPath::top(0), 2, 2);
    let mut e = tests::test_engine_with_doc(doc);
    caret_at(&mut e, pos(vec![b(0), c(0, 0), b(0)], 0));
    type_text(&mut e, "c11");
    run(
        &mut e,
        Command::MoveCaret {
            direction: MoveDirection::DocHome,
            extend: false,
        },
    );
    assert_eq!(caret(&e), pos(vec![b(0), c(0, 0), b(0)], 0));
    let depth = e.undo.depth();
    run(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(e.undo.depth(), depth + 1, "one undo step");
    assert_eq!(caret(&e), pos(vec![b(0)], 0));
    type_text(&mut e, "T");
    assert_eq!(body(&e)[..2], ["T", "2x2"]);
    let t = table(&e, 1);
    assert_eq!(t.rows[0].cells[0].blocks.len(), 1, "the cell is not split");
    assert_eq!(cell_para(&t, 0, 0).text, "c11");

    /* Enter at the end of a cell still splits inside the cell. */
    caret_at(&mut e, pos(vec![b(1), c(0, 0), b(0)], 3));
    run(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(table(&e, 1).rows[0].cells[0].blocks.len(), 2);
}

/// Issue #759 — the first cell of a table that follows a paragraph is not
/// the rule: Enter splits the cell as before.
#[test]
fn enter_at_the_start_of_a_table_after_text_splits_the_cell() {
    let doc = paras(&["p"]).insert_table(engine::BlockPath::top(1), 1, 1);
    let mut e = tests::test_engine_with_doc(doc);
    caret_at(&mut e, pos(vec![b(1), c(0, 0), b(0)], 0));
    type_text(&mut e, "c11");
    caret_at(&mut e, pos(vec![b(1), c(0, 0), b(0)], 0));
    run(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(body(&e)[..2], ["p", "1x1"]);
    assert_eq!(table(&e, 1).rows[0].cells[0].blocks.len(), 2);
}
