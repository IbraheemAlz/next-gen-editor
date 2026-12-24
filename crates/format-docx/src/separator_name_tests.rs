//! Issues #1263 / #1269 — the separators over the notes: which ones
//! `settings.xml` names, and what a save adds.

use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{
    note_reference, note_separators, note_xml, notes_docx, unnamed_notes_docx,
};
use engine::{BlockPath, LogicalPos, NoteKind, NoteType};

const KINDS: [(NoteKind, &str); 2] = [
    (NoteKind::Footnote, "footnote"),
    (NoteKind::Endnote, "endnote"),
];
const NAMES: &str = "<w:footnote w:id=\"-1\"/><w:footnote w:id=\"0\"/>";

fn read(docx: &[u8]) -> DocumentTree {
    read_docx(docx).expect("read").document
}

fn part_of(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(docx)).expect("zip");
    let mut out = String::new();
    if let Ok(mut file) = zip.by_name(name) {
        std::io::Read::read_to_string(&mut file, &mut out).expect("utf-8");
    }
    out
}

/// `doc` with a first note of `kind` behind its word, as an edit.
fn noted(doc: &DocumentTree, kind: NoteKind) -> DocumentTree {
    let at = LogicalPos::new(BlockPath::top(0), 4);
    doc.insert_note_at(at, kind).0.with_side_of_first_notes(doc)
}

const WORD: &str = "<w:p><w:r><w:t>word</w:t></w:r></w:p><w:sectPr/>";
const WORD_ARABIC: &str =
    "<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:t>word</w:t></w:r></w:p><w:sectPr/>";

/// A text with one note, `notes` its part.
fn with_note(part: &str, notes: &str, name: bool, settings: &str) -> Vec<u8> {
    let body = format!(
        "<w:p><w:r><w:t>word</w:t></w:r>{}</w:p><w:sectPr/>",
        note_reference(part, 1)
    );
    let make = if name { notes_docx } else { unnamed_notes_docx };
    match part {
        "footnote" => make(&body, notes, "", "", settings),
        _ => make(&body, "", notes, "", settings),
    }
}

/// Named, not named, one of the two: what shows is what is named.
#[test]
fn a_separator_shows_when_the_settings_name_it() {
    for (kind, part) in KINDS {
        let notes = note_separators(part, "") + &note_xml(part, 1, "", "note");
        let one = format!("<w:{part}Pr><w:{part} w:id=\" 0 \"/></w:{part}Pr>");
        /* In the other kind's element, or outside of any, it says nothing. */
        let astray = format!(
            "<w:{part} w:id=\"-1\"/><w:compat><w:{part} w:id=\"0\"/></w:compat>\
             <w:{other}Pr><w:{part} w:id=\"-1\"/></w:{other}Pr>",
            other = if part == "footnote" {
                "endnote"
            } else {
                "footnote"
            }
        );
        for (settings, named, want) in [
            ("", true, [Some(-1), Some(0)]),
            ("", false, [None, None]),
            (one.as_str(), false, [None, Some(0)]),
            (astray.as_str(), false, [None, None]),
        ] {
            let docx = with_note(part, &notes, named, settings);
            let doc = read(&docx);
            let shown = [NoteType::Separator, NoteType::ContinuationSeparator]
                .map(|line| doc.special_note(kind, line).map(|story| story.id));
            assert_eq!(shown, want, "{part}: {settings}");
            assert_eq!(doc.note_stories(kind).len(), 3, "all of them stay");
            keeps_its_parts(&docx);
        }
    }
}

/// `docx` read and written again without an edit.
#[track_caller]
fn keeps_its_parts(docx: &[u8]) {
    let saved = save_docx(&read(docx)).expect("save");
    for name in ["settings", "footnotes", "endnotes", "document"] {
        let name = format!("word/{name}.xml");
        assert_eq!(part_of(&saved, &name), part_of(docx, &name), "{name}");
    }
}

/// The pair a save adds is named, at the end of what the element says, and in
/// its place in the part when there is none.
#[test]
fn what_a_save_adds_is_named() {
    for (settings, want) in [
        ("", format!("<w:footnotePr>{NAMES}</w:footnotePr>")),
        (
            "<w:zoom w:percent=\"90\"/><w:footnotePr/><w:compat/>",
            format!("<w:zoom w:percent=\"90\"/><w:footnotePr>{NAMES}</w:footnotePr><w:compat/>"),
        ),
        (
            "<w:footnotePr><w:numStart w:val=\"4\"/></w:footnotePr>",
            format!("<w:footnotePr><w:numStart w:val=\"4\"/>{NAMES}</w:footnotePr>"),
        ),
        (
            "<w:zoom w:percent=\"90\"/><w:compat/>",
            format!("<w:zoom w:percent=\"90\"/><w:footnotePr>{NAMES}</w:footnotePr><w:compat/>"),
        ),
        (
            "<w:footnotePr><w:footnote w:id=\"0\"/></w:footnotePr>",
            "<w:footnotePr><w:footnote w:id=\"0\"/><w:footnote w:id=\"-1\"/></w:footnotePr>".into(),
        ),
    ] {
        let docx = notes_docx(WORD, "", "", "", settings);
        let doc = noted(&read(&docx), NoteKind::Footnote);
        let saved = save_docx(&doc).expect("save");
        let written = part_of(&saved, "word/settings.xml");
        assert_eq!(
            written,
            part_of(&docx, "word/settings.xml").replace(
                &format!(">{settings}</w:settings>"),
                &format!(">{want}</w:settings>")
            ),
            "{settings}"
        );
        let again = read(&saved);
        for line in [NoteType::Separator, NoteType::ContinuationSeparator] {
            assert!(again.special_note(NoteKind::Footnote, line).is_some());
        }
        assert_eq!(save_docx(&again).expect("save"), saved, "stays so");
    }
}

/// A package without the part gets one that names them; the endnotes' beside
/// the footnotes'.
#[test]
fn a_document_made_here_names_them_too() {
    let mut doc = DocumentTree::from_text("word");
    for (kind, _) in KINDS {
        doc = noted(&doc, kind);
    }
    let saved = save_docx(&doc).expect("save");
    let written = part_of(&saved, "word/settings.xml");
    let both = format!(
        "<w:footnotePr>{NAMES}</w:footnotePr><w:endnotePr>{}</w:endnotePr>",
        NAMES.replace("footnote", "endnote")
    );
    assert!(written.contains(&both), "{written}");
}

/// The file's own separators keep the names they have, or have not, when the
/// part is written anew; so does the part of a note that was put in and taken
/// back.
#[test]
fn a_separator_of_the_file_gets_no_name() {
    let notes = note_separators("footnote", "") + &note_xml("footnote", 1, "", "note");
    let docx = with_note("footnote", &notes, false, "");
    let doc = read(&docx);
    let saved = save_docx(&noted(&doc, NoteKind::Footnote)).expect("save");
    let part = part_of(&saved, "word/footnotes.xml");
    assert_eq!(part.matches("w:type=").count(), 2, "{part}");
    assert!(part.contains("w:id=\"2\""), "{part}");
    let settings = "word/settings.xml";
    assert_eq!(part_of(&saved, settings), part_of(&docx, settings));

    let docx = notes_docx(WORD, "", "", "", "");
    let doc = noted(&read(&docx), NoteKind::Footnote);
    let gone = doc.delete_range(
        LogicalPos::new(BlockPath::top(0), 4),
        LogicalPos::new(BlockPath::top(0), 7),
    );
    let saved = save_docx(&gone).expect("save");
    for name in [settings, "word/footnotes.xml"] {
        assert_eq!(part_of(&saved, name), part_of(&docx, name), "{name}");
    }
}

/// The side the first note chose is in the file, of both separators, and only
/// of the notes it is one of.
#[test]
fn an_arabic_first_note_turns_the_pair() {
    for (kind, part) in KINDS {
        for (body, turned) in [(WORD, false), (WORD_ARABIC, true)] {
            let doc = read(&notes_docx(body, "", "", "", ""));
            let saved = save_docx(&noted(&doc, kind)).expect("save");
            let notes = part_of(&saved, &format!("word/{part}s.xml"));
            for line in ["separator", "continuationSeparator"] {
                let (_, story) = notes.split_once(&format!("w:type=\"{line}\"")).expect(line);
                let (story, _) = story.split_once(&format!("</w:{part}>")).expect("closed");
                assert!(story.contains(&format!("<w:{line}/>")), "{story}");
                assert_eq!(story.contains("<w:pPr><w:bidi/><w:spacing "), turned);
            }
            let again = read(&saved);
            let line = again.special_note(kind, NoteType::Separator).expect("one");
            let p = line.body[0].as_paragraph().expect("a paragraph");
            assert_eq!(p.props, noted(&doc, kind).own_separator(kind).props);
        }
    }
}

/// Their usual numbers belong to notes in some files: then they take others.
#[test]
fn a_number_a_note_has_is_not_taken() {
    let notes = note_xml("footnote", 0, "", "nought") + &note_xml("footnote", 1, "", "one");
    let body = format!(
        "<w:p><w:r><w:t>word</w:t></w:r>{}{}</w:p><w:sectPr/>",
        note_reference("footnote", 0),
        note_reference("footnote", 1)
    );
    let doc = read(&unnamed_notes_docx(&body, &notes, "", "", ""));
    let saved = save_docx(&noted(&doc, NoteKind::Footnote)).expect("save");
    let part = part_of(&saved, "word/footnotes.xml");
    let kept = "<w:footnote w:id=\"0\">";
    assert!(part.contains(kept), "{part}");
    for line in [
        "<w:footnote w:type=\"separator\" w:id=\"-1\">",
        "<w:footnote w:type=\"continuationSeparator\" w:id=\"-2\">",
    ] {
        assert!(part.contains(line), "{part}");
    }
    let settings = part_of(&saved, "word/settings.xml");
    assert!(settings.contains("<w:footnote w:id=\"-1\"/><w:footnote w:id=\"-2\"/>"));
}

/// A session saved in a crash by a build that did not read the names has them
/// from the file again.
#[test]
fn a_recovered_session_reads_the_names_again() {
    let notes = note_separators("footnote", "") + &note_xml("footnote", 1, "", "note");
    let doc = read(&with_note("footnote", &notes, true, ""));
    let mut old = doc.clone();
    old.settings.footnote_separators = Default::default();
    let mut history = [old];
    crate::complete_restored_settings(&mut history, 8);
    assert_eq!(history[0].settings, doc.settings);
}
