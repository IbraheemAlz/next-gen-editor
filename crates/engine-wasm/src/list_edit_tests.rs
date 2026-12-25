//! Engine-level list edits (oracle epic #733), driven through
//! `Engine::apply` like the shell drives them:
//!
//! - issue #752 — a collapsed Backspace at the start of a list item first
//!   removes the bullet (the text keeps its indent), then the indent, and
//!   only then joins the item to the previous paragraph (Word and Google
//!   Docs agree; it used to join on the first press);
//! - issue #744 — `SetListNumbering { Restart | Continue }`;
//! - issue #778 — an RTL list item is indented from the RIGHT with its
//!   marker in the right-hand gutter, clear of the text (the marker used to
//!   be drawn over the text, the indent on the left).

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{Direction, ListKind, ListNumbering};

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

/// The paragraphs `from..=to`: into the last one, which a range that ends in
/// front of it does not hold (issue #901).
fn range(from: u32, to: u32) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(from, 0),
        end: bpos_top(to, 1),
    }
}

fn list(e: &mut Engine, from: u32, to: u32, kind: ListKind) {
    apply(
        e,
        Command::ToggleList {
            range: Some(range(from, to)),
            kind,
        },
    );
}

fn backspace(e: &mut Engine) -> Event {
    apply(
        e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    )
}

fn markers(e: &Engine) -> Vec<String> {
    e.undo
        .current()
        .blocks
        .iter()
        .map(|b| {
            b.as_paragraph()
                .and_then(|p| p.resolved_marker.clone())
                .unwrap_or_default()
        })
        .collect()
}

fn texts(e: &Engine) -> Vec<String> {
    e.undo
        .current()
        .blocks
        .iter()
        .filter_map(|b| b.as_paragraph().map(|p| p.text.clone()))
        .collect()
}

fn start_indent(e: &Engine, idx: usize) -> i32 {
    e.undo.current().blocks[idx]
        .as_paragraph()
        .map_or(0, |p| p.props.indent.start_twips)
}

/// `a1`, `a2` (level 0) and `a3` (level 1) of one bullet list.
fn c4_engine() -> Engine {
    let mut e = engine_with(DocumentTree::from_paragraphs(
        ["a1", "a2", "a3"].iter().map(|t| t.to_string()),
    ));
    list(&mut e, 0, 2, ListKind::Bullet);
    apply(
        &mut e,
        Command::ChangeListLevel {
            range: Some(range(2, 2)),
            delta: 1,
        },
    );
    assert_eq!(markers(&e), ["•", "•", "◦"]);
    e
}

/// Oracle C4 — Backspace ×3 at the start of `a2`: bullet, indent, join.
#[test]
fn backspace_at_an_items_start_removes_the_bullet_then_the_indent_then_joins() {
    let mut e = c4_engine();
    caret_at(&mut e, bpos_top(1, 0));
    backspace(&mut e);
    assert_eq!(texts(&e), ["a1", "a2", "a3"], "press 1 joins nothing");
    assert_eq!(markers(&e), ["•", "", "◦"], "the bullet goes");
    assert_eq!(start_indent(&e, 1), 720, "the text keeps its list indent");
    assert_eq!(
        e.selection.as_ref().map(|s| s.caret.clone()),
        Some(bpos_top(1, 0))
    );
    backspace(&mut e);
    assert_eq!(texts(&e), ["a1", "a2", "a3"]);
    assert_eq!(start_indent(&e, 1), 0, "press 2 removes the indent");
    backspace(&mut e);
    assert_eq!(texts(&e), ["a1a2", "a3"], "press 3 joins");
    /* Each press is one undo step: a press that takes formatting back is
    never part of a delete burst (#774 groups consecutive Backspaces that
    DELETE). */
    apply(&mut e, Command::Undo);
    assert_eq!(texts(&e), ["a1", "a2", "a3"], "undo 1: the join");
    assert_eq!(start_indent(&e, 1), 0);
    apply(&mut e, Command::Undo);
    assert_eq!(start_indent(&e, 1), 720, "undo 2: the indent");
    assert_eq!(markers(&e), ["•", "", "◦"]);
    apply(&mut e, Command::Undo);
    assert_eq!(markers(&e), ["•", "•", "◦"], "undo 3: the bullet");
}

/// Oracle C5 — the level-2 item: the bullet goes and the text stays at
/// the level-2 indent; the next press reduces it a level (no join).
#[test]
fn backspace_at_a_level_2_item_keeps_its_indent() {
    let mut e = c4_engine();
    caret_at(&mut e, bpos_top(2, 0));
    backspace(&mut e);
    assert_eq!(texts(&e), ["a1", "a2", "a3"]);
    assert_eq!(markers(&e), ["•", "•", ""]);
    assert_eq!(start_indent(&e, 2), 1080);
    backspace(&mut e);
    assert_eq!(texts(&e), ["a1", "a2", "a3"]);
    assert_eq!(start_indent(&e, 2), 720, "the level-1 text position");
}

/// Backspace at the start of a plain paragraph still joins at once, and
/// a Backspace inside an item's text deletes a character.
#[test]
fn backspace_elsewhere_is_unchanged() {
    let mut e = c4_engine();
    caret_at(&mut e, bpos_top(1, 1));
    backspace(&mut e);
    assert_eq!(texts(&e), ["a1", "2", "a3"]);
    assert_eq!(markers(&e), ["•", "•", "◦"]);
    let mut plain = engine_with(DocumentTree::from_paragraphs(
        ["x", "y"].iter().map(|t| t.to_string()),
    ));
    caret_at(&mut plain, bpos_top(1, 0));
    backspace(&mut plain);
    assert_eq!(texts(&plain), ["xy"]);
}

/// Issue #744 — Restart at 1 and Continue numbering, each one undo step;
/// a request that changes nothing takes none.
#[test]
fn set_list_numbering_restarts_and_continues() {
    let mut e = engine_with(DocumentTree::from_paragraphs(
        ["a", "b", "c", "plain", "d", "e"]
            .iter()
            .map(|t| t.to_string()),
    ));
    list(&mut e, 0, 2, ListKind::Number);
    list(&mut e, 4, 5, ListKind::Number);
    assert_eq!(markers(&e), ["1.", "2.", "3.", "", "1.", "2."]);
    let numbering = |e: &mut Engine, at: u32, mode: ListNumbering| {
        apply(
            e,
            Command::SetListNumbering {
                at: Some(bpos_top(at, 1)),
                mode,
            },
        )
    };
    let depth = e.undo.depth();
    let evt = numbering(&mut e, 4, ListNumbering::Continue);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(markers(&e), ["1.", "2.", "3.", "", "4.", "5."]);
    assert_eq!(e.undo.depth(), depth + 1);
    numbering(&mut e, 1, ListNumbering::Restart);
    assert_eq!(markers(&e), ["1.", "1.", "2.", "", "3.", "4."]);
    assert_eq!(e.undo.depth(), depth + 2);
    /* Nothing to change: the first item, a plain paragraph. */
    numbering(&mut e, 0, ListNumbering::Restart);
    numbering(&mut e, 3, ListNumbering::Continue);
    numbering(&mut e, 0, ListNumbering::Continue);
    assert_eq!(
        e.undo.depth(),
        depth + 2,
        "no-op requests take no undo step"
    );
    apply(&mut e, Command::Undo);
    assert_eq!(markers(&e), ["1.", "2.", "3.", "", "4.", "5."]);
    /* The restart reaches the saved package: a fresh num with start
    overrides. */
    numbering(&mut e, 4, ListNumbering::Restart);
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("SaveDocx");
    };
    let numbering_xml = {
        use std::io::Read;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        let mut f = z.by_name("word/numbering.xml").expect("numbering.xml");
        let mut out = String::new();
        f.read_to_string(&mut out).expect("utf-8");
        out
    };
    assert!(
        numbering_xml.contains("<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/>"),
        "{numbering_xml}"
    );
}

/// Issue #778 (oracle J6) — a numbered RTL paragraph: its text is
/// indented from the RIGHT margin by the list's start indent, and the
/// marker sits right of the text in the hanging gutter (it used to be
/// drawn over the text, with the indent on the left).
#[test]
fn an_rtl_list_item_is_indented_from_the_right_with_its_marker_clear_of_the_text() {
    let mut e = engine_with(DocumentTree::from_paragraphs(
        ["abc def", "plain"].iter().map(|t| t.to_string()),
    ));
    apply(
        &mut e,
        Command::SetParagraphDirection {
            range: Some(range(0, 0)),
            direction: Direction::Rtl,
        },
    );
    list(&mut e, 0, 0, ListKind::Number);
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let layout::LayoutBlock::Paragraph(p) = &pages[0].blocks[0] else {
        panic!("first block is a paragraph");
    };
    let line = &p.lines[0];
    let text_left = line.origin.x;
    let text_right = line.origin.x + line.width;
    let start = twips_to_layout_px(720, 1.0);
    assert!(
        (p.size.width - start - text_right).abs() < 0.5,
        "the text ends `start` from the right edge: right {text_right}, width {}, start {start}",
        p.size.width
    );
    let marker = p.marker.as_ref().expect("a marker");
    assert_eq!(marker.text, "١.");
    let marker = &marker.line;
    assert!(
        marker.origin.x >= text_right,
        "the marker ({}) is right of the text (ends at {text_right})",
        marker.origin.x
    );
    assert!(marker.origin.x + marker.width <= p.size.width + 0.01);
    assert!(text_left > 0.0, "RTL text is right-aligned");
    /* The Ruler read-back agrees: the list's indent is the START (right). */
    let Event::SelectionChanged {
        paragraph_indent, ..
    } = apply(
        &mut e,
        Command::SetSelection {
            range: range(0, 0),
            caret: bpos_top(0, 0),
        },
    )
    else {
        panic!("selection");
    };
    assert_eq!(
        (paragraph_indent.start_pt, paragraph_indent.end_pt),
        (36.0, 0.0)
    );
}
