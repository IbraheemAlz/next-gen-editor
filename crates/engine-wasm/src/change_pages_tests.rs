//! Issue #1206 — the page a card of the review pane names is the one its
//! change begins on. Issue #1282 — a caret set far below is on a page.

use super::*;
use crate::story_tab_tests::{apply, engine_with};
use bridge::{InsertSide, MarkupView as V};

const DATE: &str = "2026-12-24T07:00:00Z";
const WHO: &str = "Reviewer";

fn pos(block: u32, offset: u32) -> EnginePos {
    EnginePos::new(EngineBlockPath::top(block), offset)
}

fn lines(n: usize) -> DocumentTree {
    DocumentTree::from_paragraphs((1..=n).map(|i| format!("Line {i}")))
}

fn inserted(d: &DocumentTree, at: EnginePos, text: &str) -> DocumentTree {
    d.tracked_insert_text(at, text, WHO.into(), DATE.into())
}

/// Each change of the pane's list with its page, in the order of the cards.
fn listed(e: &mut Engine) -> Vec<(String, Option<u32>)> {
    let mut rows = revision_rows(e.undo.current());
    e.say_pages(&mut rows);
    let said = rows.into_iter().map(|r| {
        let row = r.row.map(|i| format!("row {i}"));
        (row.unwrap_or_else(|| r.text.trim().to_owned()), r.page)
    });
    said.collect()
}

fn go(e: &mut Engine, at: EnginePos) -> BridgeRect {
    let at = to_bridge_pos(at);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    match apply(e, Command::SetSelection { range, caret: at }) {
        Event::SelectionChanged { caret, .. } => caret,
        other => panic!("{other:?}"),
    }
}

/// The page the caret is drawn on at `at`, the first one is 1.
fn drawn_on(e: &mut Engine, at: EnginePos) -> Option<u32> {
    let caret = go(e, at);
    let snap = e.layout_snapshot.borrow();
    let snap = snap.as_ref().expect("a layout");
    let order = snap.order(render::scene::PAGE_GAP_PT * e.scale());
    let mut tops = (0..snap.pages.len()).filter(|&i| order.top_of(i) <= caret.y);
    tops.next_back().map(|i| i as u32 + 1)
}

fn laid_out(e: &mut Engine) {
    e.lazy_layout.min_target_y = f32::MAX;
}

#[test]
fn a_change_says_the_page_it_begins_on() {
    let d = lines(200);
    let d = d.insert_table(EngineBlockPath::top(100), 60, 2);
    let long = "many words of one long paragraph ".repeat(400);
    let d = d.insert_text(pos(120, 0), &long);
    let end = d.blocks[120].as_paragraph().map_or(0, |p| p.text.len()) as u32;
    let cell = |row, col| {
        let cell = EngineBlockPath::top(100).push(EnginePathStep::Cell { row, col });
        EnginePos::new(cell.push(EnginePathStep::Block(0)), 0)
    };
    let places = [
        (pos(0, 0), "first "),
        (pos(90, 0), "body "),
        (cell(2, 1), "above "),
        (cell(55, 0), "below "),
        (pos(120, 0), "begins "),
        (pos(120, end), "ends "),
        (pos(199, 0), "last "),
    ];
    /* From the end, so that no place moves. */
    let d = places
        .iter()
        .rev()
        .fold(d, |d, (at, text)| inserted(&d, at.clone(), text));
    let mut e = engine_with(d);
    laid_out(&mut e);

    let said = listed(&mut e);
    let words: Vec<_> = said.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(words, places.clone().map(|(_, text)| text.trim()));
    let mut pages = Vec::new();
    for ((at, text), (_, page)) in places.into_iter().zip(&said) {
        /* The first change of the long paragraph moved its end. */
        let moved = if text == "ends " { 7 } else { 0 };
        let at = EnginePos::new(at.path, at.offset + moved);
        assert_eq!(*page, drawn_on(&mut e, at), "{text}");
        pages.extend(*page);
    }
    assert!(pages.is_sorted() && pages[0] == 1, "{pages:?}");
    assert!(pages[2] < pages[3], "the table goes over a page: {pages:?}");
    assert!(pages[4] < pages[5], "so does the paragraph: {pages:?}");
}

#[test]
fn a_row_says_the_page_it_is_on_in_a_table_in_a_table_too() {
    let outer = EngineBlockPath::top(1);
    let inner = outer
        .clone()
        .push(EnginePathStep::Cell { row: 0, col: 0 })
        .push(EnginePathStep::Block(1));
    let d = lines(3).insert_table(outer.clone(), 1, 1);
    let mut e = engine_with(d.insert_table(inner.clone(), 80, 1));
    laid_out(&mut e);
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    for row in [70, 1] {
        let insert = Command::InsertRow {
            table_path: engine_to_bridge_path(inner.clone()),
            row,
            side: InsertSide::After,
        };
        let evt = apply(&mut e, insert);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    }
    let said = listed(&mut e);
    let cell = |row| {
        let cell = inner.clone().push(EnginePathStep::Cell { row, col: 0 });
        EnginePos::new(cell.push(EnginePathStep::Block(0)), 0)
    };
    let (near, far) = (drawn_on(&mut e, cell(2)), drawn_on(&mut e, cell(72)));
    assert_eq!(
        said,
        [("row 2".to_owned(), near), ("row 72".to_owned(), far)]
    );
    assert!(near < far, "the inner table goes over a page: {said:?}");
}

/// What a view does not show takes no room, and the pages it does not have
/// yet are not laid out for a list.
#[test]
fn a_view_has_pages_of_its_own_and_a_far_page_is_none_yet() {
    let d = inserted(&lines(3000), pos(2900, 0), "far ");
    let d = inserted(&d, pos(120, 0), "near ");
    let gone = d.tracked_delete_range(pos(0, 0), pos(100, 0), WHO.into(), DATE.into());
    let mut e = engine_with(gone);
    e.lazy_layout.min_target_y = 5_000.0;

    let marked = listed(&mut e);
    let near = |said: &[(String, Option<u32>)]| {
        let row = said.iter().find(|(text, _)| text == "near");
        row.expect("the change near the start").1.expect("a page")
    };
    assert_eq!(marked[0].1, Some(1));
    assert_eq!(marked.last(), Some(&("far".to_owned(), None)));
    apply(&mut e, Command::SetMarkupView { view: V::NoMarkup });
    let clean = listed(&mut e);
    assert!(
        near(&clean) < near(&marked),
        "{} {}",
        near(&clean),
        near(&marked)
    );

    /* Issue #1282 — going there lays the pages out, and then it is known. */
    let page = drawn_on(&mut e, pos(2900, 0));
    assert!(page > Some(30), "{page:?}");
    assert_eq!(listed(&mut e).last(), Some(&("far".to_owned(), page)));
}
