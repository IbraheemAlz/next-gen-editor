//! Issue #930 — a page break in a header, a footer, a note or a text box does
//! what it does in a table cell (#256): nothing. The text keeps it and it saves
//! back.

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

fn stop(lines: &[LineGeom], byte: u32) -> f32 {
    let slot = lines[0].slots.iter().find(|s| s.byte == byte);
    slot.unwrap_or_else(|| panic!("no stop at {byte}")).x
}

#[test]
fn a_page_break_in_a_story_does_nothing() {
    for area in AREAS {
        for (before, after) in [("before", "after"), ("قبل", "بعد")] {
            let whole = format!("{before}{after}");
            let broken = format!("{before}\u{000C}{after}");
            let (mut e, lines, home) = story_with(area, &broken);
            let (_, plain, _) = story_with(area, &whole);
            assert_eq!((lines.len(), plain.len()), (1, 1), "{area:?}: no new line");
            assert_eq!(lines[0].height, plain[0].height);
            let (at, end) = (home + before.len() as u32, home + whole.len() as u32);
            assert_eq!(stop(&lines, at), stop(&lines, at + 1), "{area:?}");
            let far = |lines: &[LineGeom], end| (stop(lines, end) - stop(lines, home)).abs();
            assert!((far(&lines, end + 1) - far(&plain, end)).abs() < 0.01);

            let tree = format!("{:?}", apply(&mut e, Command::RequestAccessibilityDelta));
            assert!(tree.contains(&whole), "{area:?}: {tree}");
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
