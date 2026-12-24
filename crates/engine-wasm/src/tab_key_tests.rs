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
            range: Some(BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(last, 1),
            }),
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

/// In a table cell Tab walks the cells — also when the caret is inside
/// the TEXT of a list item (only a Tab at an item's start changes its
/// level, issue #768).
#[test]
fn tab_in_a_cell_moves_between_cells_inside_a_list_items_text() {
    let doc = DocumentTree::from_text("head").insert_table(engine::BlockPath::top(1), 1, 2);
    let mut e = engine_with(doc);
    caret_at(&mut e, cell(0, 0));
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "ab".into(),
        },
    );
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(BridgeLogicalRange {
                start: cell(0, 0),
                end: cell(0, 0),
            }),
            kind: ListKind::Bullet,
        },
    );
    caret_at(
        &mut e,
        BridgeLogicalPos {
            offset: 1,
            ..cell(0, 0)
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

/// Story path: Tab at the start of the SECOND item of a header list
/// demotes it in the header part.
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
        Command::InsertText {
            at: None,
            text: "h1".into(),
        },
    );
    apply(&mut e, Command::SplitParagraph { at: None });
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "h2".into(),
        },
    );
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(1, 1),
            }),
            kind: ListKind::Bullet,
        },
    );
    caret_at(&mut e, bpos_top(1, 0));
    let evt = tab(&mut e, false);
    let Event::SelectionChanged { list_ilvl, .. } = evt else {
        panic!("{evt:?}");
    };
    assert_eq!(list_ilvl, Some(1));
    assert_eq!(ilvls(&e), [None], "the body paragraph is untouched");
}

/// Issue #768 (oracle E2) — Tab INSIDE an item's text inserts a tab
/// character and keeps the level; Shift+Tab there still promotes.
#[test]
fn tab_inside_an_items_text_inserts_a_tab_character() {
    let mut e = bullets(&["e1", "e2", "e3"]);
    caret_at(&mut e, bpos_top(1, 1));
    tab(&mut e, false);
    assert_eq!(e.undo.current().to_plain_text(), "e1\ne\t2\ne3");
    assert_eq!(ilvls(&e), [Some(0), Some(0), Some(0)]);
    /* At the item's start Tab demotes; Shift+Tab anywhere promotes. */
    caret_at(&mut e, bpos_top(1, 0));
    tab(&mut e, false);
    assert_eq!(ilvls(&e), [Some(0), Some(1), Some(0)]);
    caret_at(&mut e, bpos_top(1, 2));
    tab(&mut e, true);
    assert_eq!(ilvls(&e), [Some(0), Some(0), Some(0)]);
}

/// Issue #768 (oracle M2) — after a Shift+Enter line break inside an
/// item the caret is not at the item's start: Tab is a tab character.
#[test]
fn tab_after_a_line_break_inside_an_item_inserts_a_tab() {
    let mut e = bullets(&["m2a"]);
    caret_at(&mut e, bpos_top(0, 3));
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "\u{2028}".into(),
        },
    );
    tab(&mut e, false);
    assert_eq!(ilvls(&e), [Some(0)], "the item keeps its level");
    assert!(
        e.undo.current().to_plain_text().ends_with('\t'),
        "{:?}",
        e.undo.current().to_plain_text()
    );
}

/// The resolved list indent (start, twips) of each top-level paragraph.
fn list_starts(e: &Engine) -> Vec<Option<i32>> {
    e.undo
        .current()
        .blocks
        .iter()
        .map(|b| {
            b.as_paragraph()
                .and_then(|p| p.resolved_list_indent)
                .map(|i| i.start_twips)
        })
        .collect()
}

/// Issue #768 (oracle E3) — Tab at the start of a list's FIRST item does
/// not make a level-2 item with no parent: the whole list moves one
/// indent step, every item keeping its level; one undo step.
#[test]
fn tab_on_the_first_item_moves_the_whole_list() {
    let mut e = bullets(&["e1", "e2", "e3"]);
    assert_eq!(list_starts(&e), [Some(720), Some(720), Some(720)]);
    caret_at(&mut e, bpos_top(0, 0));
    let depth = e.undo.depth();
    tab(&mut e, false);
    assert_eq!(ilvls(&e), [Some(0), Some(0), Some(0)], "levels kept");
    assert_eq!(list_starts(&e), [Some(1080), Some(1080), Some(1080)]);
    assert_eq!(e.undo.depth(), depth + 1);
    apply(&mut e, Command::Undo);
    assert_eq!(list_starts(&e), [Some(720), Some(720), Some(720)]);
}

/// Issue #768 (oracle M3) — a list inside a table cell: Tab at the start
/// of its second item demotes it (the item stays in the cell); Shift+Tab
/// there promotes it, and on a level-0 item goes to the previous cell.
#[test]
fn tab_at_an_items_start_in_a_cell_demotes_it() {
    let doc = DocumentTree::from_text("head").insert_table(engine::BlockPath::top(1), 1, 2);
    let mut e = engine_with(doc);
    caret_at(&mut e, cell(0, 1));
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "i1".into(),
        },
    );
    apply(&mut e, Command::SplitParagraph { at: None });
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "i2".into(),
        },
    );
    let second = |offset: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row: 0, col: 1 },
                BridgePathStep::Block { idx: 1 },
            ],
        },
        offset,
    };
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(BridgeLogicalRange {
                start: cell(0, 1),
                end: second(2),
            }),
            kind: ListKind::Number,
        },
    );
    let level = |e: &Engine| {
        e.undo
            .current()
            .paragraph_at_path(&bridge_to_engine_path(second(0).path))
            .and_then(|p| p.list_item)
            .map(|i| i.ilvl)
    };
    caret_at(&mut e, second(0));
    tab(&mut e, false);
    assert_eq!(level(&e), Some(1), "demoted inside the cell");
    assert_eq!(caret_cell(&e), Some((0, 1)), "the caret stays in the cell");
    tab(&mut e, true);
    assert_eq!(level(&e), Some(0));
    tab(&mut e, true);
    assert_eq!(level(&e), Some(0));
    assert_eq!(
        caret_cell(&e),
        Some((0, 0)),
        "Shift+Tab on a level-0 item goes to the previous cell"
    );
}
