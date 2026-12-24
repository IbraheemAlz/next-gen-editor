//! Issue #1339 — the numbering of notes by command: what the dialog reads,
//! what the page shows, one undo step, the record of review mode, the file.
//! With real clicks: `note-options.spec.ts`.

use super::cell_note_tests::{caret_at, insert, ok};
use super::note_container_tests::marks_in;
use super::review_record_tests::{assert_same_package, check, open, p, parts, save, track};
use super::story_tab_tests::apply;
use super::*;
use bridge::{ErrorKind, LineNumberRestart as Restart, NoteNumbering};
use engine::NoteKind::{self, Endnote, Footnote};
use format_docx::test_fixtures as fixtures;

const DIGITS: &str = "\u{661}, \u{662}, \u{663}, ...";

fn numbering(format: &str, start_at: u32, restart: Restart) -> NoteNumbering {
    NoteNumbering {
        format: format.into(),
        pattern: (format == "custom").then(|| DIGITS.into()),
        start_at,
        restart,
    }
}

fn number(kind: NoteKind, numbering: NoteNumbering, whole_document: bool) -> Command {
    Command::SetNoteNumbering {
        endnotes: kind == Endnote,
        numbering,
        whole_document,
    }
}

const PAGE: &str = "<w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" \
    w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" \
    w:gutter=\"0\"/>";

/// Two sections of one page each, two notes of `kind` in each.
fn noted(kind: NoteKind) -> Engine {
    let first = format!(
        "<w:p><w:pPr><w:sectPr>{PAGE}</w:sectPr></w:pPr><w:r><w:t>one two</w:t></w:r></w:p>"
    );
    let body = format!("{first}{}", p("one two"));
    let last = format!("<w:sectPr>{PAGE}</w:sectPr>");
    let mut e = open(&fixtures::settings_docx(&body, &last, "", ""));
    for block in 0..2 {
        for offset in [7, 3] {
            caret_at(&mut e, &bpos_top(block, offset));
            insert(&mut e, kind, "note");
        }
    }
    e
}

/// The marks in the text, page by page.
fn marks(e: &Engine) -> Vec<Vec<String>> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let marks = pages.iter().map(|page| marks_in(&page.blocks));
    marks.filter(|marks| !marks.is_empty()).collect()
}

/// What the dialog reads with the caret in block `block`.
fn shown(e: &mut Engine, block: u32) -> [Option<NoteNumbering>; 2] {
    let at = bpos_top(block, 0);
    caret_at(e, &at);
    let g = e.section_geometry_for_caret(&at.path).expect("a section");
    [g.footnote_numbering, g.endnote_numbering]
}

#[test]
fn a_section_or_the_document_numbers_its_notes_as_chosen() {
    let mut e = noted(Footnote);
    assert_eq!(marks(&e), [["1", "2"], ["3", "4"]]);
    assert_eq!(shown(&mut e, 0), [None, None]);
    caret_at(&mut e, &bpos_top(1, 0));
    let depth = e.undo.depth();
    let letters = numbering("upperLetter", 3, Restart::EachSection);
    e.pending_announcements.clear();
    ok(&mut e, number(Footnote, letters.clone(), false));
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(marks(&e), [["1", "2"], ["C", "D"]]);
    assert_eq!(shown(&mut e, 0), [None, None]);
    assert_eq!(shown(&mut e, 1), [Some(letters.clone()), None]);
    /* The same again is no step, and nothing is said of it. */
    ok(&mut e, number(Footnote, letters, false));
    assert_eq!(e.undo.depth(), depth + 1);
    let said: Vec<&str> = (e.pending_announcements.iter())
        .map(|(_, words)| words.as_str())
        .collect();
    assert_eq!(said, ["Note numbering changed"]);
    let digits = numbering("custom", 1, Restart::Continuous);
    ok(&mut e, number(Footnote, digits.clone(), true));
    assert_eq!(marks(&e), [["١", "٢"], ["٣", "٤"]]);
    for block in 0..2 {
        assert_eq!(shown(&mut e, block), [Some(digits.clone()), None]);
    }
    let saved = save(&mut e);
    let mut again = open(&saved);
    assert_eq!(marks(&again), [["١", "٢"], ["٣", "٤"]]);
    assert_eq!(shown(&mut again, 1), [Some(digits), None]);
    assert_eq!(parts(&save(&mut again)), parts(&saved));
    apply(&mut e, Command::Undo);
    assert_eq!(marks(&e), [["1", "2"], ["C", "D"]]);
}

/// Pages say the numbers themselves, endnotes count by sections.
#[test]
fn notes_count_anew_where_it_was_chosen() {
    let mut e = noted(Footnote);
    let each_page = numbering("decimal", 1, Restart::EachPage);
    ok(&mut e, number(Footnote, each_page.clone(), true));
    assert_eq!(marks(&e), [["1", "2"], ["1", "2"]]);
    assert_eq!(shown(&mut e, 0), [Some(each_page.clone()), None]);

    let mut e = noted(Endnote);
    assert_eq!(marks(&e)[..2], [["i", "ii"], ["iii", "iv"]]);
    let each_section = numbering("decimal", 1, Restart::EachSection);
    ok(&mut e, number(Endnote, each_section.clone(), true));
    assert_eq!(marks(&e)[..2], [["1", "2"], ["1", "2"]]);
    assert_eq!(shown(&mut e, 0), [None, Some(each_section)]);

    /* What nobody can have changes nothing. */
    let depth = e.undo.depth();
    for (kind, wrong, why) in [
        (Endnote, each_page, ErrorKind::InvalidArgument),
        (
            Footnote,
            numbering("none", 1, Restart::Continuous),
            ErrorKind::InvalidArgument,
        ),
        (
            Footnote,
            numbering("runes", 1, Restart::Continuous),
            ErrorKind::InvalidArgument,
        ),
        (
            Footnote,
            numbering("decimal", 0, Restart::Continuous),
            ErrorKind::OutOfRange,
        ),
        (
            Footnote,
            numbering("decimal", 16_384, Restart::Continuous),
            ErrorKind::OutOfRange,
        ),
    ] {
        match apply(&mut e, number(kind, wrong.clone(), true)) {
            Event::Error { kind, .. } => assert_eq!(kind, Some(why), "{wrong:?}"),
            other => panic!("{wrong:?}: {other:?}"),
        }
    }
    assert_eq!(e.undo.depth(), depth);
}

/// From inside a note it is the section that refers to it.
#[test]
fn an_open_note_belongs_to_the_section_of_its_reference() {
    let mut e = noted(Footnote);
    caret_at(&mut e, &bpos_top(1, 3));
    ok(&mut e, Command::GoToNote);
    assert!(e.story_active());
    let romans = numbering("lowerRoman", 1, Restart::Continuous);
    let evt = ok(&mut e, number(Footnote, romans.clone(), false));
    let Event::SelectionChanged {
        section_geometry, ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    let section = section_geometry.expect("a section");
    assert_eq!(section.footnote_numbering, Some(romans));
    assert!(e.story_active(), "the note stays open");
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(marks(&e), [["1", "2"], ["iii", "iv"]]);
}

/// Recorded like every other choice for a section, and taken back exactly.
/// `settings.xml` has no record to be rejected by: a choice for the whole
/// document leaves it alone then, and the sections say the same.
#[test]
fn review_mode_records_it() {
    let source = save(&mut noted(Footnote));
    let before = parts(&source);
    for kind in [Footnote, Endnote] {
        let wanted = numbering("custom", 2, Restart::EachSection);
        check(&source, &|e| {
            caret_at(e, &bpos_top(0, 1));
            ok(e, number(kind, wanted.clone(), false));
        });

        let mut e = open(&source);
        track(&mut e, true);
        ok(&mut e, number(kind, wanted.clone(), true));
        track(&mut e, false);
        let made = marks(&e);
        assert_eq!(made[0] == ["٢", "٣"], kind == Footnote);
        ok(&mut e, Command::AcceptAllRevisions);
        assert_eq!(marks(&e), made);
        let accepted = parts(&save(&mut e));
        assert_eq!(accepted["word/settings.xml"], before["word/settings.xml"]);
        ok(&mut e, Command::Undo);
        ok(&mut e, Command::RejectAllRevisions);
        assert_same_package(&before, &parts(&save(&mut e)), "rejected");
    }
}
