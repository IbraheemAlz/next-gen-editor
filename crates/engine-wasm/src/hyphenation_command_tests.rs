//! Issue #1215 — `SetAutoHyphenation`: one element of `settings.xml`, one
//! undo step, the lines at once, and what a recovery makes of "off".

use super::*;
use crate::review_record_tests::{caret, done, open, parts, save};
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::hyphenation_docx;
use layout::LineHyphen;

fn switch(e: &mut Engine, on: bool) -> bool {
    match apply(e, Command::SetAutoHyphenation { on }) {
        Event::SelectionChanged {
            auto_hyphenation, ..
        } => auto_hyphenation,
        other => panic!("{other:?}"),
    }
}

/// How many lines of each paragraph end in an automatic hyphen.
fn divided(e: &Engine) -> Vec<usize> {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let blocks = pages.iter().flat_map(|page| page.blocks.iter());
    let paragraphs = blocks.filter_map(|b| b.as_paragraph());
    let hyphens = |p: &ParagraphBox| {
        let lines = p.lines.iter();
        lines.filter(|l| l.hyphen == LineHyphen::Auto).count()
    };
    paragraphs.map(hyphens).collect()
}

#[test]
fn switching_it_changes_one_element_and_the_lines() {
    let off = hyphenation_docx(false);
    let mut e = open(&off);
    caret(&mut e, 0, 0);
    let before = parts(&save(&mut e));
    assert_eq!(divided(&e), [0, 0, 0, 0, 0]);
    let steps = e.undo.depth();
    assert!(!switch(&mut e, false));
    assert_eq!(e.undo.depth(), steps, "it was off");

    assert!(switch(&mut e, true));
    assert_eq!(e.undo.depth(), steps + 1);
    /* The held one, the capitals, the Arabic and the French stay whole. */
    let lines = divided(&e);
    assert!(lines[0] > 0 && lines[1..] == [0, 0, 0, 0], "{lines:?}");
    assert_eq!(lines, divided(&open(&hyphenation_docx(true))));
    let saved = parts(&save(&mut e));
    for (name, bytes) in &before {
        let same = saved[name] == *bytes;
        assert_eq!(same, name != "word/settings.xml", "{name}");
    }
    let settings = &saved["word/settings.xml"];
    let place = "<w:defaultTabStop w:val=\"720\"/><w:autoHyphenation/><w:hyphenationZone";
    assert!(settings.contains(place), "{settings}");

    done(apply(&mut e, Command::Undo));
    assert_eq!(divided(&e), [0, 0, 0, 0, 0]);
    done(apply(&mut e, Command::Redo));
    assert!(!switch(&mut e, false));
    assert_eq!(
        parts(&save(&mut e)),
        before,
        "off again: the file as it was"
    );
}

/// A session of this build says "off" where the file says "on": the
/// recovery keeps the answer.
#[test]
fn a_recovery_keeps_it_off() {
    let mut e = open(&hyphenation_docx(true));
    caret(&mut e, 0, 0);
    assert!(!switch(&mut e, false));
    let bytes = e.snapshot_bytes().expect("snapshot");
    let mut back = open(&hyphenation_docx(true));
    back.restore_from_bytes(&bytes).expect("restore");
    assert!(!back.undo.current().settings.auto_hyphenation);
    assert_eq!(divided(&back), [0, 0, 0, 0, 0]);
    let saved = parts(&save(&mut back));
    assert!(!saved["word/settings.xml"].contains("autoHyphenation"));
}
