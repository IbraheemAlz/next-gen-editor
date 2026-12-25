//! Issue #1244 — items pasted into another list of the document are items of
//! that list: in the page, a table, a header and a note, cut and copied, with
//! and without review mode.

use super::minted_paragraph_tests::open;
use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Block, Paragraph};

const PLACES: [&str; 4] = ["body", "cell", "header", "note"];
/// Two lists with a line around each; `a two` is line 2, `b two` line 6.
const LINES: [&str; 8] = [
    "A", "a one", "a two", "a three", "B", "b one", "b two", "End",
];
const A_TWO: usize = 2;
const B_ONE: usize = 5;
const B_TWO: usize = 6;
const END: usize = 7;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn pos(e: &Engine, line: usize, offset: usize) -> BridgeLogicalPos {
    let mut path = e.selection.as_ref().expect("a caret").caret.path.clone();
    let last = path.steps.last_mut().expect("a paragraph");
    *last = BridgePathStep::Block { idx: line as u32 };
    BridgeLogicalPos {
        path,
        offset: offset as u32,
    }
}

fn select(e: &mut Engine, from: (usize, usize), to: (usize, usize)) {
    let (start, caret) = (pos(e, from.0, from.1), pos(e, to.0, to.1));
    let range = BridgeLogicalRange {
        start,
        end: caret.clone(),
    };
    ok(e, Command::SetSelection { range, caret });
}

fn list(e: &mut Engine, from: usize, to: usize, kind: bridge::ListKind) {
    select(e, (from, 0), (to, 1));
    ok(e, Command::ToggleList { range: None, kind });
}

/// The two lists, the first numbered, the second a `kind` one.
fn opened(place: &str, kind: bridge::ListKind) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    match place {
        "cell" => {
            ok(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
        }
        "header" => {
            let enter = Command::EnterHeaderFooter {
                page: 0,
                area: bridge::HeaderFooterArea::Header,
                slot: None,
            };
            ok(&mut e, enter);
        }
        "note" => {
            ok(&mut e, Command::InsertFootnote { at: None });
        }
        _ => {}
    }
    for (i, line) in LINES.iter().enumerate() {
        if i > 0 {
            ok(&mut e, Command::SplitParagraph { at: None });
        }
        let text = (*line).to_string();
        ok(&mut e, Command::InsertText { at: None, text });
    }
    list(&mut e, 1, 3, bridge::ListKind::Number);
    list(&mut e, B_ONE, B_TWO, kind);
    e
}

fn lines(e: &Engine) -> Vec<Paragraph> {
    let doc = e.undo.current();
    let blocks = match e.active_story.part() {
        Some(at) => doc.story_blocks(&at).expect("the story"),
        None => doc.blocks.iter().cloned().collect(),
    };
    let blocks = match blocks.iter().find_map(Block::as_table) {
        Some(table) => table.rows[0].cells[0].blocks.clone(),
        None => blocks,
    };
    let lines = blocks.iter().filter_map(Block::as_paragraph);
    lines.cloned().collect()
}

/// Every item with its mark, deeper ones behind a `>`.
fn items(e: &Engine) -> String {
    let shown = lines(e).into_iter().filter_map(|p| {
        let mark = p.resolved_marker?;
        let deep = ">".repeat(p.list_item?.ilvl.into());
        Some(format!("{deep}{mark} {}", p.text))
    });
    shown.collect::<Vec<_>>().join(", ")
}

fn copied(e: &mut Engine) -> String {
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    match ok(e, copy) {
        Event::ClipboardPayload { html, .. } => html,
        other => panic!("expected ClipboardPayload, got {other:?}"),
    }
}

fn paste(e: &mut Engine, at: (usize, usize), html: &str) {
    select(e, at, at);
    let html = html.to_string();
    ok(
        e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
}

fn track(e: &mut Engine, on: bool) {
    ok(e, Command::ToggleTrackChanges { enabled: on });
}

#[test]
fn a_cut_item_counts_in_the_list_it_is_pasted_into() {
    for place in PLACES {
        for (kind, want) in [
            (
                bridge::ListKind::Number,
                "1. a one, 2. a three, 1. b one, 2. a two, 3. b two",
            ),
            (
                bridge::ListKind::Bullet,
                "1. a one, 2. a three, \u{2022} b one, \u{2022} a two, \u{2022} b two",
            ),
        ] {
            let mut e = opened(place, kind);
            select(&mut e, (A_TWO, 0), (A_TWO + 1, 0));
            let html = copied(&mut e);
            ok(
                &mut e,
                Command::DeleteAtCaret {
                    forward: false,
                    by_word: false,
                },
            );
            paste(&mut e, (B_TWO - 1, 0), &html);
            assert_eq!(items(&e), want, "{place}");
            ok(&mut e, Command::Undo);
            ok(&mut e, Command::Undo);
            assert!(items(&e).starts_with("1. a one, 2. a two, 3. a three"));
        }
    }
}

#[test]
fn copied_items_count_there_in_review_mode_too() {
    for place in PLACES {
        for tracked in [false, true] {
            let mut e = opened(place, bridge::ListKind::Number);
            select(&mut e, (A_TWO, 0), (A_TWO + 2, 0));
            let html = copied(&mut e);
            let before = items(&e);
            track(&mut e, tracked);
            paste(&mut e, (B_TWO, 0), &html);
            track(&mut e, false);
            let want = "1. a one, 2. a two, 3. a three, \
                        1. b one, 2. a two, 3. a three, 4. b two";
            assert_eq!(items(&e), want, "{place} {tracked}");
            if tracked {
                ok(&mut e, Command::RejectAllRevisions);
                assert_eq!(items(&e), before, "{place}");
            }
        }
    }
}

/// Only the text of an item, into an empty new one of the other list.
#[test]
fn the_text_of_an_item_makes_the_empty_item_it_goes_into() {
    for place in PLACES {
        let mut e = opened(place, bridge::ListKind::Number);
        select(&mut e, (A_TWO, 0), (A_TWO, 5));
        let html = copied(&mut e);
        select(&mut e, (B_ONE, 5), (B_ONE, 5));
        ok(&mut e, Command::SplitParagraph { at: None });
        ok(
            &mut e,
            Command::PasteHtml {
                html,
                media: Vec::new(),
            },
        );
        let want = "1. a one, 2. a two, 3. a three, 1. b one, 2. a two, 3. b two";
        assert_eq!(items(&e), want, "{place}");
    }
}

fn deeper(e: &mut Engine, line: usize) {
    select(e, (line, 0), (line, 0));
    let range = None;
    ok(e, Command::ChangeListLevel { range, delta: 1 });
}

#[test]
fn deeper_items_stay_deeper_than_the_others() {
    let mut e = opened("body", bridge::ListKind::Number);
    deeper(&mut e, A_TWO);
    select(&mut e, (1, 0), (A_TWO + 1, 0));
    let both = copied(&mut e);
    select(&mut e, (A_TWO, 0), (A_TWO + 1, 0));
    let deep = copied(&mut e);

    paste(&mut e, (B_TWO, 0), &both);
    let two = "1. a one, >a. a two, 2. a three, 1. b one, 2. a one, >a. a two, 3. b two";
    assert_eq!(items(&e), two);
    ok(&mut e, Command::Undo);
    /* Alone it stands where the item does that it goes into. */
    paste(&mut e, (B_TWO, 0), &deep);
    let one = "1. a one, >a. a two, 2. a three, 1. b one, 2. a two, 3. b two";
    assert_eq!(items(&e), one);
    ok(&mut e, Command::Undo);

    deeper(&mut e, B_TWO);
    paste(&mut e, (B_TWO, 0), &both);
    let under = "1. a one, >a. a two, 2. a three, 1. b one, >a. a one, >>i. a two, >b. b two";
    assert_eq!(items(&e), under);
}

/// What was right before: a list of its own between lines of text, in another
/// document, and in the list it is from.
#[test]
fn elsewhere_the_items_keep_their_list() {
    let mut e = opened("body", bridge::ListKind::Number);
    deeper(&mut e, A_TWO);
    select(&mut e, (A_TWO, 0), (A_TWO + 1, 0));
    let html = copied(&mut e);

    paste(&mut e, (END, 0), &html);
    let own = lines(&e)[A_TWO].list_item;
    assert_eq!(lines(&e)[END].list_item, own, "between lines of text");
    ok(&mut e, Command::Undo);
    paste(&mut e, (A_TWO + 1, 0), &html);
    assert_eq!(lines(&e)[A_TWO + 1].list_item, own, "in its own list");
    ok(&mut e, Command::Undo);

    /* A list of another document is a list of its own here (#970). */
    let mut other = opened("body", bridge::ListKind::Number);
    let last = other.undo.current().numbering.num_instances.len();
    let foreign = "<ol data-nge-list=\"1\" data-nge-list-id=\"1 2\"><li>x</li><li>y</li></ol>";
    paste(&mut other, (B_TWO, 0), foreign);
    let pasted = lines(&other)[B_TWO].list_item.expect("an item").num_id;
    assert_ne!(
        Some(pasted),
        lines(&other)[B_ONE].list_item.map(|i| i.num_id)
    );
    assert!(other.undo.current().numbering.num_instances.len() > last);
}

/// The numbers of the headings are the headings' own.
#[test]
fn a_numbered_heading_is_no_item_to_join() {
    let mut e = opened("body", bridge::ListKind::Number);
    for line in [0, 4] {
        select(&mut e, (line, 0), (line, 0));
        ok(
            &mut e,
            Command::ApplyStyle {
                range: None,
                style_id: Some("Heading1".into()),
            },
        );
    }
    ok(
        &mut e,
        Command::SetHeadingNumbers {
            numbers: Some(bridge::HeadingNumbers {
                word: String::new(),
                arabic_digits: false,
            }),
        },
    );
    let numbered = "1 A, 1. a one, 2. a two, 3. a three, 2 B, 1. b one, 2. b two";
    assert_eq!(items(&e), numbered);
    select(&mut e, (A_TWO, 0), (A_TWO + 1, 0));
    let item = copied(&mut e);
    paste(&mut e, (4, 0), &item);
    let beside = "1 A, 1. a one, 2. a two, 3. a three, 4. a two, 2 B, 1. b one, 2. b two";
    assert_eq!(items(&e), beside, "an item in front of a heading");
    ok(&mut e, Command::Undo);
    select(&mut e, (4, 0), (5, 0));
    let heading = copied(&mut e);
    paste(&mut e, (B_TWO, 0), &heading);
    let beside = "1 A, 1. a one, 2. a two, 3. a three, 2 B, 1. b one, 3 B, 2. b two";
    assert_eq!(items(&e), beside, "a heading in front of an item");
}

#[test]
fn the_saved_file_says_the_same() {
    let mut e = opened("body", bridge::ListKind::Number);
    select(&mut e, (A_TWO, 0), (A_TWO + 1, 0));
    let html = copied(&mut e);
    paste(&mut e, (B_TWO, 0), &html);
    let shown = items(&e);
    let Event::DocumentSaved { bytes, .. } = ok(&mut e, Command::SaveDocx) else {
        panic!("not saved");
    };
    assert_eq!(items(&open(bytes)), shown);
}
