//! Issue #930 — a page break in a header, a footer, a note or a text box ends
//! its line (measured in Word on 2026-12-24): the words behind it stand one line
//! lower, no page ends, and the break saves back.

use super::story_tab_tests::{apply, engine_with};
use super::tracked_story_tests::enter_story;
use super::*;
use bridge::HeaderFooterArea as Area;

const AREAS: [Area; 5] = [
    Area::Header,
    Area::Footer,
    Area::Footnote,
    Area::Endnote,
    Area::TextBox,
];

/// The lines of the story of `area` once `text` is typed there, and where the
/// text begins in it.
fn story_with(area: Area, text: &str) -> (Engine, Vec<LineGeom>, u32) {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    enter_story(&mut e, area);
    let home = e.selection.as_ref().expect("a caret").caret.offset;
    let text = text.to_owned();
    let evt = apply(&mut e, Command::InsertText { at: None, text });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    let lines = e.document_geometry().expect("a layout");
    (e, lines, home)
}

#[test]
fn a_page_break_in_a_story_ends_its_line() {
    for area in AREAS {
        for (before, after) in [("before", "after"), ("قبل", "بعد")] {
            let whole = format!("{before}{after}");
            let broken = format!("{before}\u{000C}{after}");
            let (mut e, lines, home) = story_with(area, &broken);
            let (_, plain, _) = story_with(area, &whole);
            assert_eq!((lines.len(), plain.len()), (2, 1), "{area:?}: one new line");
            assert_eq!(lines[1].y_top - lines[0].y_top, plain[0].height, "{area:?}");
            let has = |line: &LineGeom, byte| line.slots.iter().any(|s| s.byte == byte);
            let behind = home + before.len() as u32 + 1;
            assert!(has(&lines[0], home) && has(&lines[1], behind), "{area:?}");
            let pages = |e: &Engine| e.layout_snapshot.borrow().as_ref().map(|s| s.pages.len());
            assert_eq!(pages(&e), Some(1), "{area:?}: the page goes on");

            let tree = format!("{:?}", apply(&mut e, Command::RequestAccessibilityDelta));
            assert!(!tree.contains(&whole), "{area:?}: two lines: {tree}");
            assert!(!tree.contains("PageBreak"), "{area:?}: no page: {tree}");
            let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
                panic!("not saved");
            };
            let again = format_docx::read_docx(&bytes).expect("a document").document;
            let stories = again.story_refs().into_iter();
            let kept = stories
                .filter_map(|at| again.story_blocks(&at))
                .any(|blocks| {
                    let mut paragraphs = blocks.iter().filter_map(engine::Block::as_paragraph);
                    paragraphs.any(|p| p.text.contains(&broken))
                });
            assert!(kept, "{area:?}: the break is saved");
        }
    }
}
