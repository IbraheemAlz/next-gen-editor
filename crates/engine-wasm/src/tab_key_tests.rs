//! Issue #664 — `Command::TabKey`: the engine decides what Tab /
//! Shift+Tab mean from its OWN selection (cell → next / previous cell,
//! list item → level change over the selection, else a tab character;
//! Shift+Tab elsewhere does nothing). The shell no longer reads its
//! mirror for it, so a Tab queued behind an Enter acts on the new item.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::ListKind;

fn tab(e: &mut Engine, shift: bool) -> Event {
    apply(e, Command::TabKey { shift })
}

fn caret_at(e: &mut Engine, pos: BridgeLogicalPos) {
    let evt = apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: pos.clone(),
                end: pos.clone(),
            },
            caret: pos,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

fn ilvls(e: &Engine) -> Vec<Option<u8>> {
    e.undo
        .current()
        .blocks
        .iter()
        .map(|b| b.as_paragraph().and_then(|p| p.list_item).map(|i| i.ilvl))
        .collect()
}

fn bullets(texts: &[&str]) -> Engine {
    let mut e = engine_with(DocumentTree::from_paragraphs(
        texts.iter().map(|t| t.to_string()),
    ));
    let last = texts.len() as u32 - 1;
    apply(
        &mut e,
        Command::ToggleList {
            range: BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(last, 0),
            },
            kind: ListKind::Bullet,
        },
    );
    e
}

/// The #664 sequence: Enter at the end of a list item, then Tab — the
/// NEW item (where the caret is) is demoted, the first one stays.
#[test]
fn enter_then_tab_demotes_the_new_item() {
    let mut e = bullets(&["item"]);
    caret_at(&mut e, bpos_top(0, 4));
    apply(&mut e, Command::SplitParagraph { at: None });
    let evt = tab(&mut e, false);
    let Event::SelectionChanged { list_ilvl, .. } = evt else {
        panic!("{evt:?}");
    };
    assert_eq!(list_ilvl, Some(1));
    assert_eq!(ilvls(&e), [Some(0), Some(1)]);
    tab(&mut e, true);
    assert_eq!(ilvls(&e), [Some(0), Some(0)]);
}

/// A selection over several items demotes every one of them.
#[test]
fn tab_over_a_selection_of_items_demotes_them_all() {
    let mut e = bullets(&["a", "b", "c"]);
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(1, 1),
            },
            caret: bpos_top(1, 1),
        },
    );
    tab(&mut e, false);
    assert_eq!(ilvls(&e), [Some(1), Some(1), Some(0)]);
}

#[test]
fn tab_in_body_text_inserts_a_tab_and_shift_tab_does_nothing() {
    let mut e = engine_with(DocumentTree::from_text("ab"));
    caret_at(&mut e, bpos_top(0, 1));
    tab(&mut e, false);
    assert_eq!(e.undo.current().to_plain_text(), "a\tb");
    let depth = e.undo.depth();
    let evt = tab(&mut e, true);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(e.undo.depth(), depth, "Shift+Tab in body text is a no-op");
    assert_eq!(e.undo.current().to_plain_text(), "a\tb");
}

fn cell(row: u32, col: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    }
}

fn caret_cell(e: &Engine) -> Option<(u32, u32)> {
    let sel = e.selection.as_ref()?;
    sel.caret.path.steps.iter().find_map(|s| match s {
        BridgePathStep::Cell { row, col } => Some((*row, *col)),
        _ => None,
    })
}

/// In a table cell Tab walks the cells — also when the cell's paragraph
/// is a list item (the table handles the key first, like the shell did).
#[test]
fn tab_in_a_cell_moves_between_cells_even_in_a_list_item() {
    let doc = DocumentTree::from_text("head").insert_table(engine::BlockPath::top(1), 1, 2);
    let mut e = engine_with(doc);
    caret_at(&mut e, cell(0, 0));
    apply(
        &mut e,
        Command::ToggleList {
            range: BridgeLogicalRange {
                start: cell(0, 0),
                end: cell(0, 0),
            },
            kind: ListKind::Bullet,
        },
    );
    tab(&mut e, false);
    assert_eq!(caret_cell(&e), Some((0, 1)));
    tab(&mut e, true);
    assert_eq!(caret_cell(&e), Some((0, 0)));
    let item = e
        .undo
        .current()
        .paragraph_at_path(&bridge_to_engine_path(cell(0, 0).path))
        .and_then(|p| p.list_item);
    assert_eq!(
        item.map(|i| i.ilvl),
        Some(0),
        "the cell's item was not demoted"
    );
}

/// Story path: Tab in a header list item demotes it in the header part.
#[test]
fn tab_in_a_header_list_item_demotes_it() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    apply(
        &mut e,
        Command::ToggleList {
            range: BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(0, 0),
            },
            kind: ListKind::Bullet,
        },
    );
    let evt = tab(&mut e, false);
    let Event::SelectionChanged { list_ilvl, .. } = evt else {
        panic!("{evt:?}");
    };
    assert_eq!(list_ilvl, Some(1));
    assert_eq!(ilvls(&e), [None], "the body paragraph is untouched");
}
