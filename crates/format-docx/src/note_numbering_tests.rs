//! Issue #1339 — how notes are numbered: a pattern (Arabic digits) read, kept
//! and written as Word writes one, in a section and for the whole document.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::settings_docx;
use engine::{ARABIC_DIGITS, NoteKind, NoteNumbering, NoteProps, PageNumFormat, SectionScope};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const PAGE: &str = r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>"#;

const ARABIC: &str = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="w14" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:numFmt w:val="custom" w:format="١, ٢, ٣, ..."/></mc:Choice><mc:Fallback><w:numFmt w:val="decimal"/></mc:Fallback></mc:AlternateContent>"#;

fn docx(notes: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>text</w:t></w:r></w:p><w:sectPr w:rsidR="00A1B2C3">{notes}{PAGE}<w:cols w:space="708"/><w:docGrid w:linePitch="360"/></w:sectPr></w:body></w:document>"#
    );
    build_docx_with_styles(STYLES_XML, &xml)
}

fn digits() -> NoteProps {
    NoteProps {
        num_format: Some(PageNumFormat::Decimal),
        num_pattern: Some(ARABIC_DIGITS.into()),
        ..NoteProps::default()
    }
}

fn wanted() -> NoteNumbering {
    NoteNumbering {
        pattern: Some(ARABIC_DIGITS.into()),
        ..NoteNumbering::usual(NoteKind::Footnote)
    }
}

/// The document with its footnotes in Arabic digits, saved from the tree alone,
/// as the editor saves.
fn numbered(doc: &DocumentTree, scope: SectionScope) -> Vec<u8> {
    let doc = doc.try_set_note_numbering(&scope, NoteKind::Footnote, &wanted(), false);
    let docx = save_docx(&doc.expect("a change")).expect("save");
    crate::check_document_xml_well_formed(&docx).expect("well-formed");
    docx
}

/// A section gains the element and nothing else of it is written again.
#[test]
fn a_section_says_arabic_digits_as_word_does() {
    for (before, after) in [
        ("", format!("<w:footnotePr>{ARABIC}</w:footnotePr>")),
        (
            r#"<w:footnotePr><w:pos w:val="beneathText"/><w:numFmt w:val="upperRoman"/></w:footnotePr>"#,
            format!(r#"<w:footnotePr><w:pos w:val="beneathText"/>{ARABIC}</w:footnotePr>"#),
        ),
    ] {
        let source = docx(before);
        let doc = read_docx(&source).expect("read").document;
        let at = engine::LogicalPos::new(engine::BlockPath::top(0), 0);
        let saved = numbered(&doc, at.into());
        let same = document_xml_of(&source).replacen(
            &format!("{before}<w:pgSz"),
            &format!("{after}<w:pgSz"),
            1,
        );
        assert_eq!(document_xml_of(&saved), same);
        let back = read_docx(&saved).expect("reopen").document;
        let read = NoteProps {
            position: None,
            ..back.body_section.footnote_props.clone()
        };
        assert_eq!(read, digits());
        /* A file that is only opened keeps its bytes. */
        let again = save_docx(&back).expect("save");
        assert_eq!(document_xml_of(&again), document_xml_of(&saved));
    }
}

/// The settings part is there already, and says which stories are the
/// separators.
#[test]
fn the_whole_document_says_it_in_the_settings_too() {
    let separators =
        r#"<w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr>"#;
    let source = settings_docx("<w:p/>", "", separators, "");
    let doc = read_docx(&source).expect("read").document;
    let saved = read_docx(&numbered(&doc, SectionScope::Document)).expect("reopen");
    assert_eq!(saved.document.footnote_props, digits());
    assert_eq!(saved.document.body_section.footnote_props, digits());
    let (_, settings) = saved
        .other_entries
        .iter()
        .find(|(name, _)| name == "word/settings.xml")
        .expect("the part");
    let settings = String::from_utf8_lossy(settings);
    let element = separators.replacen("<w:footnotePr>", &format!("<w:footnotePr>{ARABIC}"), 1);
    assert!(settings.contains(&element), "{settings}");
}

/// The snapshot of a build that read a pattern as 1, 2, 3 would take it out of
/// the file.
#[test]
fn an_older_session_gets_the_pattern_from_the_file() {
    let source = docx(&format!("<w:footnotePr>{ARABIC}</w:footnotePr>"));
    let doc = read_docx(&source).expect("read").document;
    let mut old = doc.clone();
    old.complete_sections(|s| s.footnote_props.num_pattern = None);
    assert_ne!(old.body_section, doc.body_section);
    for (format, pattern) in [(6, true), (engine::snapshot::FORMAT_VERSION, false)] {
        let mut history = [old.clone()];
        crate::complete_restored_settings(&mut history, format);
        let [d] = history;
        assert_eq!(d.body_section == doc.body_section, pattern, "{format}");
    }
}
