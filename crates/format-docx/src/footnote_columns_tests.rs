//! Issue #929 — `<w:sectPr><w15:footnoteColumns>`: read, kept as it stands
//! through an edit of the section, brought back to a session of a build that
//! did not read it.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, LogicalPos, PageSetupChange, PageVAlign};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const PAGE: &str = r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>"#;

/// Two sections: `first` and `last` stand behind their `<w:cols>`.
fn docx(first: &str, last: &str) -> Vec<u8> {
    let sect = |own: &str| {
        format!(
            r#"<w:sectPr>{PAGE}<w:cols w:num="2" w:space="708"/>{own}<w:docGrid w:linePitch="360"/></w:sectPr>"#
        )
    };
    let (first, last) = (sect(first), sect(last));
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w:body><w:p><w:pPr>{first}</w:pPr><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>{last}</w:body></w:document>"#
    );
    build_docx_with_styles(STYLES_XML, &xml)
}

fn said(count: &str) -> String {
    format!(r#"<w15:footnoteColumns w:val="{count}"/>"#)
}

fn counts(doc: &DocumentTree) -> Vec<u8> {
    let sections = doc.effective_sections();
    sections.iter().map(|s| s.note_columns).collect()
}

fn saved(doc: &DocumentTree) -> Vec<u8> {
    let docx = save_docx(doc).expect("save");
    crate::check_document_xml_well_formed(&docx).expect("well-formed");
    docx
}

#[test]
fn every_value_is_read_and_a_file_nobody_edits_keeps_its_bytes() {
    for (value, count) in [
        ("0", 0),
        ("1", 1),
        ("3", 3),
        ("45", 45),
        ("4000000000000", 45),
        ("-1", 0),
        ("three", 0),
        ("", 0),
    ] {
        let docx = docx(&said(value), "");
        let doc = read_docx(&docx).expect("read").document;
        assert_eq!(counts(&doc), [count, 0], "{value:?}");
        assert_eq!(document_xml_of(&saved(&doc)), document_xml_of(&docx));
    }
}

/// What the section says about its page changes, what it says about its
/// footnotes stays as the file has it.
#[test]
fn an_edit_of_the_section_leaves_the_element_alone() {
    let doc = read_docx(&docx(&said("3"), &said("0"))).expect("read");
    let change = PageSetupChange {
        v_align: Some(PageVAlign::Center),
        ..PageSetupChange::default()
    };
    let mut edited = doc.document;
    for at in [0, 1] {
        edited = edited
            .try_set_page_setup_at(LogicalPos::new(BlockPath::top(at), 0), &change)
            .expect("room")
            .expect("a change");
    }
    let out = saved(&edited);
    let center = r#"<w:vAlign w:val="center"/>"#;
    let expected = docx(
        &format!("{}{center}", said("3")),
        &format!("{}{center}", said("0")),
    );
    assert_eq!(document_xml_of(&out), document_xml_of(&expected));
    let back = read_docx(&out).expect("reopen").document;
    assert_eq!(counts(&back), [3, 0]);
}

/// A section without bytes of its own (one put together here) says it too,
/// in a document that does not bind the prefix.
#[test]
fn a_section_made_here_says_it_too() {
    let mut doc = DocumentTree::from_text("text");
    doc.body_section.note_columns = 2;
    let back = read_docx(&saved(&doc)).expect("reopen").document;
    assert_eq!(counts(&back), [2]);
}

/// No command changes it, so what the file says is what an older session
/// lacks, whatever build wrote it.
#[test]
fn an_older_session_gets_it_from_the_file() {
    let doc = read_docx(&docx(&said("3"), &said("1")));
    let doc = doc.expect("read").document;
    let mut old = doc.clone();
    old.complete_sections(|s| s.note_columns = 0);
    assert_eq!(counts(&old), [0, 0]);
    for format in [3, 5, 6, 7] {
        let mut history = [old.clone(), old.clone()];
        crate::complete_restored_settings(&mut history, format);
        for d in &history {
            assert_eq!(counts(d), [3, 1], "format {format}");
        }
    }
}
