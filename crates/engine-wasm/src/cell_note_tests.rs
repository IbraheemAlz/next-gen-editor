//! Issue #131 — a footnote or an endnote referred to from a table cell, at any
//! depth: Insert Footnote works there as in the body, the note stands on the
//! page that shows the reference, and it is numbered with the others in
//! document order. The notes of rows that a page cuts:
//! `layout::paginate::row_note_tests`; the real-UI twin: `cell-footnotes.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::PathStep;
use engine::NoteKind;

pub(super) fn ok(e: &mut Engine, cmd: Command) -> Event {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
    evt
}

pub(super) fn typed(e: &mut Engine, text: &str) {
    let text = text.into();
    ok(e, Command::InsertText { at: None, text });
}

/// `offset` in block 0 of the cell at each `(block, row, col)`, outermost
/// first.
pub(super) fn in_cell(cells: &[(u32, u32, u32)], offset: u32) -> BridgeLogicalPos {
    let mut steps = Vec::new();
    for &(idx, row, col) in cells {
        steps.extend([PathStep::Block { idx }, PathStep::Cell { row, col }]);
    }
    steps.push(PathStep::Block { idx: 0 });
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset,
    }
}

pub(super) fn caret_at(e: &mut Engine, at: &BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    let caret = at.clone();
    ok(e, Command::SetSelection { range, caret });
}

pub(super) fn insert(e: &mut Engine, kind: NoteKind, note: &str) {
    ok(
        e,
        match kind {
            NoteKind::Footnote => Command::InsertFootnote { at: None },
            NoteKind::Endnote => Command::InsertEndnote { at: None },
        },
    );
    typed(e, note);
    ok(e, Command::ExitHeaderFooter);
}

fn text_at(e: &Engine, at: &BridgeLogicalPos) -> String {
    let path = to_engine_pos(at.clone()).path;
    let p = e.undo.current().paragraph_at_path(&path);
    p.expect("a paragraph").text.clone()
}

/// "Before", a table of `rows` rows with "cell" in the first, "after".
fn with_table(rows: u32) -> Engine {
    let mut e = engine_with(DocumentTree::from_text("before\nafter"));
    let at = BridgeBlockPath {
        steps: vec![PathStep::Block { idx: 1 }],
    };
    ok(&mut e, Command::InsertTable { at, rows, cols: 2 });
    caret_at(&mut e, &in_cell(&[(1, 0, 0)], 0));
    typed(&mut e, "cell");
    e
}

/// `(page, id, label)` of every note where it begins.
fn notes(e: &Engine) -> Vec<(usize, u32, String)> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("pages");
    let mut out = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let entries = page.footnotes.entries.iter().chain(&page.endnotes.entries);
        let begins = entries.filter(|n| !n.continued_from_previous);
        out.extend(begins.map(|n| (i, n.id, n.marker.clone())));
    }
    out
}

#[test]
fn a_note_goes_into_a_cell_and_the_caret_back_behind_its_reference() {
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        let mut e = with_table(2);
        let before = e.undo.current().clone();
        insert(&mut e, kind, "the note");
        let at = in_cell(&[(1, 0, 0)], 7);
        assert_eq!(e.selection.as_ref().expect("a caret").caret, at);
        typed(&mut e, "!");
        assert_eq!(text_at(&e, &at), "cell\u{FFFC}!");
        let shown = notes(&e);
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert_eq!(shown[0].0, 0);
        /* The text, the note's text, the reference: three steps. */
        for _ in 0..3 {
            ok(&mut e, Command::Undo);
        }
        let blocks = |doc: &DocumentTree| format!("{:?}", doc.blocks);
        assert_eq!(blocks(e.undo.current()), blocks(&before));
        assert!(notes(&e).is_empty());
    }
}

/// In document order, whatever container a reference is in, at any depth.
#[test]
fn notes_in_cells_are_numbered_with_the_others() {
    let mut e = with_table(2);
    caret_at(&mut e, &bpos_top(2, 5));
    insert(&mut e, NoteKind::Footnote, "behind the table");
    let host = in_cell(&[(1, 1, 1)], 0);
    let at = host.path.clone();
    let nested = Command::InsertTable {
        at,
        rows: 1,
        cols: 1,
    };
    ok(&mut e, nested);
    let inner = in_cell(&[(1, 1, 1), (0, 0, 0)], 0);
    caret_at(&mut e, &inner);
    insert(&mut e, NoteKind::Footnote, "in the nested table");
    caret_at(&mut e, &in_cell(&[(1, 0, 0)], 4));
    insert(&mut e, NoteKind::Footnote, "in the first cell");
    assert_eq!(text_at(&e, &inner), "\u{FFFC}");
    let labels: Vec<(u32, String)> = notes(&e).into_iter().map(|n| (n.1, n.2)).collect();
    let want = [(3, "1"), (2, "2"), (1, "3")].map(|(id, l)| (id, l.to_owned()));
    assert_eq!(labels, want);
}

/// A table over two pages: each note on the page of its row, numbered anew
/// on each when the document says so.
#[test]
fn each_page_shows_the_notes_of_its_rows() {
    for restart in [false, true] {
        let mut e = with_table(60);
        let mut doc = e.undo.current().clone();
        if restart {
            doc.footnote_props.num_restart = Some(engine::NoteNumRestart::EachPage);
        }
        e.undo = UndoStack::new(doc, 100);
        for row in [58, 1] {
            caret_at(&mut e, &in_cell(&[(1, row, 1)], 0));
            insert(&mut e, NoteKind::Footnote, "a note");
        }
        let second = if restart { "1" } else { "2" };
        let want = [(0, 2, "1"), (1, 1, second)].map(|(p, id, l)| (p, id, l.to_owned()));
        assert_eq!(notes(&e), want);
    }
}

#[test]
fn review_mode_records_a_note_in_a_cell_and_reject_takes_it_back() {
    let mut e = with_table(1);
    let before = e.undo.current().clone();
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    insert(&mut e, NoteKind::Footnote, "tracked");
    let at = in_cell(&[(1, 0, 0)], 0);
    assert_eq!(text_at(&e, &at), "cell\u{FFFC}");
    assert!(e.undo.current().has_revisions());
    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(text_at(&e, &at), "cell");
    assert!(!e.undo.current().has_revisions());
    assert_eq!(e.undo.current().blocks.len(), before.blocks.len());
    assert!(notes(&e).is_empty());
}

#[test]
fn a_note_in_an_arabic_cell_is_saved_and_read_back() {
    let mut e = with_table(2);
    let at = in_cell(&[(1, 1, 0)], 0);
    caret_at(&mut e, &at);
    typed(&mut e, "خلية");
    insert(&mut e, NoteKind::Footnote, "ملاحظة");
    typed(&mut e, " بعد");
    assert_eq!(text_at(&e, &at), "خلية\u{FFFC} بعد");
    let Event::DocumentSaved { bytes, .. } = ok(&mut e, Command::SaveDocx) else {
        panic!("not saved");
    };
    let doc = format_docx::read_docx(&bytes).expect("a document").document;
    let story = &doc.footnote_stories[&1];
    let shape = |s: &engine::NoteStory| {
        let p = s.body[0].as_paragraph().expect("text");
        (p.text.clone(), p.props.direction)
    };
    assert_eq!(shape(story), shape(&e.undo.current().footnote_stories[&1]));
    assert!(shape(story).0.ends_with("ملاحظة"));
    let again = engine_with(doc);
    assert_eq!(text_at(&again, &at), "خلية\u{FFFC} بعد");
    assert_eq!(notes(&again), notes(&e));
}
