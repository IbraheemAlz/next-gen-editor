//! Issue #1295 - what a saved file says about its page: a document made here
//! says size and margins, one that was opened says what its file said.

use crate::opc::archive::{read_docx, read_docx_with_settings};
use crate::test_fixtures::{document_xml_with_body, package_with_document_xml};
use crate::writer::{save_docx, write_docx};
use crate::{StoryPart, build_clipboard_fragment_docx};
use engine::{BlockPath, DefaultPageSize, DocumentTree, LogicalPos, PageGeometry};

fn main_part(docx: &[u8]) -> String {
    let parts = crate::word_file_tests::parts(docx);
    let part = crate::word_file_tests::part(&parts, "word/document.xml").expect("main part");
    String::from_utf8(part.to_vec()).expect("utf-8")
}

/// What stands behind the last paragraph.
fn section(docx: &[u8]) -> String {
    let xml = main_part(docx);
    let from = xml.rfind("</w:p>").expect("a paragraph") + "</w:p>".len();
    let to = xml.rfind("</w:body>").expect("a body");
    xml[from..to].to_string()
}

fn page(width: u32, height: u32) -> String {
    format!(
        "<w:pgSz w:w=\"{width}\" w:h=\"{height}\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" \
         w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>"
    )
}

/// The page of a document made here is in the file, whatever page the program
/// that opens it gives to one that says nothing.
#[test]
fn a_document_made_here_says_its_page() {
    for (geometry, width, height) in [
        (PageGeometry::a4(), 11906, 16838),
        (PageGeometry::letter(), 12240, 15840),
    ] {
        let mut doc = DocumentTree::from_text("one");
        doc.body_section.geometry = geometry;
        let saved = save_docx(&doc).expect("save");
        let said = format!("<w:sectPr>{}</w:sectPr>", page(width, height));
        assert_eq!(section(&saved), said);
        for host in [DefaultPageSize::A4, DefaultPageSize::Letter] {
            let again = read_docx_with_settings(&saved, host, true).expect("read");
            assert_eq!(again.document.body_section.geometry, geometry);
        }
    }
}

/// What a file can say about its last section without naming a page.
const SAYS_NOTHING: [&str; 4] = [
    "",
    "<w:sectPr/>",
    "<w:sectPr w:rsidR=\"00B2\"/>",
    "<w:sectPr w:rsidR=\"00B2\"></w:sectPr>",
];

fn silent_file(sect_pr: &str) -> Vec<u8> {
    let xml = document_xml_with_body("<w:p><w:r><w:t>one</w:t></w:r></w:p>")
        .replace("<w:sectPr/>", sect_pr);
    package_with_document_xml(&xml, &[])
}

/// A file that names no page gets none: not from a save, not from typing, on
/// no host.
#[test]
fn a_file_that_names_no_page_gets_none() {
    for sect_pr in SAYS_NOTHING {
        let file = silent_file(sect_pr);
        for host in [DefaultPageSize::A4, DefaultPageSize::Letter] {
            let opened = read_docx_with_settings(&file, host, true).expect("read");
            let same = write_docx(&opened, &opened.document).expect("write");
            assert_eq!(main_part(&same), main_part(&file), "{sect_pr}");

            let at = LogicalPos::new(BlockPath::top(0), 3);
            let typed = opened.document.insert_text(at, " more");
            for saved in [
                write_docx(&opened, &typed).expect("write"),
                save_docx(&typed).expect("save"),
            ] {
                assert!(main_part(&saved).contains("more"));
                assert_eq!(section(&saved), sect_pr, "typed into");
            }
        }
    }
}

/// What somebody sets goes in, and no page size with it that nobody set.
#[test]
fn only_what_was_set_goes_into_it() {
    for sect_pr in SAYS_NOTHING {
        let opened = read_docx(&silent_file(sect_pr)).expect("read");
        let open = match sect_pr.contains("rsidR") {
            true => "<w:sectPr w:rsidR=\"00B2\">",
            false => "<w:sectPr>",
        };
        let mut doc = opened.document.clone();
        doc.body_section.title_pg = true;
        let saved = write_docx(&opened, &doc).expect("write");
        assert_eq!(section(&saved), format!("{open}<w:titlePg/></w:sectPr>"));

        /* A page that was set is said whole: Word fills in the half that is
        missing its own way. */
        let mut doc = opened.document.clone();
        doc.body_section.geometry = PageGeometry::letter();
        let saved = write_docx(&opened, &doc).expect("write");
        let said = format!("{open}{}</w:sectPr>", page(12240, 15840));
        assert_eq!(section(&saved), said);
    }
}

/// Copied text on its way to another program has the page of its document.
#[test]
fn a_copy_has_the_page_of_its_document() {
    let mut doc = DocumentTree::from_text("one");
    doc.body_section.geometry = PageGeometry::letter();
    let copy = doc.clipboard_fragment(doc.blocks.iter().cloned().collect(), Vec::new());
    let docx = build_clipboard_fragment_docx(&copy, None, &StoryPart::Body).expect("fragment");
    let said = format!("<w:sectPr>{}</w:sectPr>", page(12240, 15840));
    assert_eq!(section(&docx), said);
}
