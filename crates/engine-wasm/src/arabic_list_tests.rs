//! The Numbering button in Arabic text, by keys: `١.` and `أ.` below it, on an
//! empty page too, where the first letter turns the line (the owner's choice,
//! 2026-12-25). The rule is the model's (`engine/src/arabic_list_tests.rs`).

use super::review_record_tests::{caret, check, done, open, parts, save};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{HeaderFooterArea as Area, SelectionFormat};

const FIRST: &str = "\u{0623}\u{0648}\u{0644}\u{0627}";
const SECOND: &str = "\u{062B}\u{0627}\u{0646}\u{064A}\u{0627}";

fn number(e: &mut Engine) {
    let op = SelectionFormat::NumberedList;
    done(apply(e, Command::FormatSelection { op }));
}

fn typed(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.into(),
    }
}

/// Typed, `\n` and `\t` as their keys.
fn keys(e: &mut Engine, text: &str) {
    for c in text.chars() {
        let cmd = match c {
            '\n' => Command::SplitParagraph { at: None },
            '\t' => Command::TabKey { shift: false },
            c => typed(&c.to_string()),
        };
        done(apply(e, cmd));
    }
}

/// The markers of the open story, `|` for none.
fn markers(e: &Engine) -> String {
    let doc = e.format_doc().expect("the story");
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| {
        out.push(p.resolved_marker.clone().unwrap_or_else(|| "|".into()));
    });
    out.join(" ")
}

#[test]
fn the_button_on_an_empty_page_then_arabic() {
    let mut e = engine_with(DocumentTree::from_text(""));
    number(&mut e);
    assert_eq!(markers(&e), "1.");
    let depth = e.undo.depth();
    done(apply(&mut e, typed(FIRST)));
    assert_eq!(markers(&e), "١.");
    assert_eq!(e.undo.depth(), depth + 1, "one step with the word");
    done(apply(&mut e, Command::Undo));
    assert_eq!(markers(&e), "1.");
    done(apply(&mut e, Command::Redo));
    keys(&mut e, "\n");
    keys(&mut e, SECOND);
    keys(&mut e, "\n\t");
    keys(&mut e, FIRST);
    assert_eq!(markers(&e), "١. ٢. أ.");

    let package = save(&mut e);
    let numbering = parts(&package)
        .remove("word/numbering.xml")
        .expect("the part");
    assert_eq!(
        numbering.matches("<w:abstractNum ").count(),
        1,
        "the list it began as is not in the file: {numbering}"
    );
    assert!(numbering.contains("w:format=\"١, ٢, ٣, ...\""));
    assert_eq!(markers(&open(&package)), "١. ٢. أ.");
}

#[test]
fn in_a_line_that_is_arabic_already_and_out_of_the_list_again() {
    let mut e = engine_with(DocumentTree::from_text(""));
    keys(&mut e, FIRST);
    keys(&mut e, "\n");
    number(&mut e);
    assert_eq!(markers(&e), "| ١.", "an empty line behind Arabic text");
    keys(&mut e, "Word");
    assert_eq!(markers(&e), "| ١.");
    number(&mut e);
    assert_eq!(markers(&e), "| |", "it is lit: off again");
    /* English text counts as before. */
    let mut e = engine_with(DocumentTree::from_text(""));
    number(&mut e);
    keys(&mut e, "One\n\tTwo");
    assert_eq!(markers(&e), "1. a.");
}

/// The button for the direction, and lines pasted into the empty item.
#[test]
fn turned_by_the_button_and_by_a_paste() {
    let mut e = engine_with(DocumentTree::from_text(""));
    number(&mut e);
    let turn = |direction| Command::SetParagraphDirection {
        range: None,
        direction,
    };
    done(apply(&mut e, turn(Direction::Rtl)));
    assert_eq!(markers(&e), "١.");
    done(apply(&mut e, turn(Direction::Ltr)));
    assert_eq!(markers(&e), "1.");

    let mut e = engine_with(DocumentTree::from_text(""));
    number(&mut e);
    let text = format!("{FIRST}\n{SECOND}\n{FIRST}");
    done(apply(&mut e, Command::PastePlain { text }));
    assert_eq!(markers(&e), "١. ٢. ٣.");
}

#[test]
fn in_a_cell_a_header_and_a_note() {
    let mut cell = engine_with(DocumentTree::from_text("x"));
    let (at, rows, cols) = (BridgeBlockPath::top(0), 1, 2);
    done(apply(&mut cell, Command::InsertTable { at, rows, cols }));
    let mut header = engine_with(DocumentTree::from_text("x"));
    let (page, area, slot) = (0, Area::Header, None);
    let enter = Command::EnterHeaderFooter { page, area, slot };
    done(apply(&mut header, enter));
    let mut note = engine_with(DocumentTree::from_text("x"));
    done(apply(&mut note, Command::InsertFootnote { at: None }));
    for (what, mut e) in [("cell", cell), ("header", header), ("note", note)] {
        number(&mut e);
        assert!(markers(&e).starts_with("1."), "{what}: {}", markers(&e));
        keys(&mut e, FIRST);
        keys(&mut e, "\n");
        keys(&mut e, SECOND);
        let shown = markers(&e);
        assert!(shown.starts_with("١. ٢."), "{what}: {shown}");
        let again = open(&save(&mut e));
        let used = again.undo.current().list_markers_in_use(9);
        let first: Vec<_> = used.into_iter().map(|own| own.first).collect();
        assert_eq!(first, [["١.", "٢.", "٣."]], "{what}: reopened");
    }
}

/// Recorded, given back exactly by a rejection, and one step.
#[test]
fn it_is_recorded_in_review_mode() {
    let mut e = engine_with(DocumentTree::from_text(""));
    number(&mut e);
    let source = save(&mut e);
    check(&source, &|e| {
        caret(e, 0, 0);
        assert_eq!(markers(e), "1.");
        done(apply(e, typed(FIRST)));
        assert_eq!(markers(e), "١.");
    });
}

#[test]
fn a_recovered_session_has_it() {
    let e = engine_with(DocumentTree::from_text(""));
    let base = e.snapshot_bytes().expect("snapshot");
    let mut s = crate::replay_journal_tests::Session::new(e);
    let op = SelectionFormat::NumberedList;
    for cmd in [
        Command::FormatSelection { op },
        typed(FIRST),
        Command::SplitParagraph { at: None },
        Command::TabKey { shift: false },
        typed(SECOND),
    ] {
        s.run(cmd);
    }
    assert_eq!(markers(&s.e), "١. أ.");
    let (again, reply) = crate::replay_journal_tests::recover_from(&base, &s.journal);
    done(reply);
    assert_eq!(markers(&again), "١. أ.");
}
