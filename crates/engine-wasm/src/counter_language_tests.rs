//! Issue #889 — page numbers and note marks written in words are in the
//! language of the document's text, a list's number in its paragraph's.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{BlockPath, LogicalPos, PageNumFormat, TextDirection};

/// "Page {PAGE}" in a section numbered in `format`, with a footnote and an
/// endnote behind it.
fn numbered(format: PageNumFormat, direction: Option<TextDirection>) -> Engine {
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let mut doc = DocumentTree::from_text("Page ").insert_field_at(at(5), "PAGE", "1");
    doc.body_section.page_num.format = format;
    doc.footnote_props.num_format = Some(format);
    doc.style_defaults.direction = direction;
    let mut e = engine_with(doc);
    for note in [
        Command::InsertFootnote {
            at: Some(bpos_top(0, 0)),
        },
        Command::InsertEndnote {
            at: Some(bpos_top(0, 0)),
        },
    ] {
        let reply = apply(&mut e, note);
        assert!(!matches!(reply, Event::Error { .. }), "{reply:?}");
        apply(&mut e, Command::ExitHeaderFooter);
    }
    e
}

fn marks(e: &Engine) -> [String; 2] {
    use engine::{NoteAnchor, NoteKind};
    let markers = e.undo.current().note_markers();
    [NoteKind::Footnote, NoteKind::Endnote].map(|kind| markers[&NoteAnchor { kind, id: 1 }].clone())
}

#[test]
fn page_and_note_numbers_in_words_speak_the_documents_language() {
    let text = |e: &Engine| e.undo.current().nth_paragraph(0).expect("p").text.clone();
    for (direction, page, note) in [
        (None, "Page First", "First"),
        (Some(TextDirection::Rtl), "Page الأول", "الأول"),
    ] {
        let mut e = numbered(PageNumFormat::OrdinalText, direction);
        /* An endnote says nothing about its format: Word counts i, ii, iii. */
        assert_eq!(marks(&e), [note, "i"]);
        apply(&mut e, Command::UpdateFields);
        let text = text(&e);
        assert!(text.ends_with(page), "{text:?}");
    }
    /* Word counts notes in decimal where the format is a bullet. */
    let e = numbered(PageNumFormat::Bullet, None);
    assert_eq!(marks(&e), ["1", "i"]);
}
