//! Issue #1205 — the lock of a field, `w:fldLock`: read from every spelling,
//! and in the saved file whatever is edited.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, DocumentTree, LogicalPos};

const STYLES_XML: &str = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#;

const LOCKS: [(&str, bool); 8] = [
    ("", false),
    (r#" w:dirty="true""#, false),
    (r#" w:fldLock="0""#, false),
    (r#" w:fldLock="false""#, false),
    (r#" w:fldLock="off""#, false),
    (r#" w:fldLock="1""#, true),
    (r#" w:fldLock="true""#, true),
    (r#" w:fldLock="on""#, true),
];

fn open(paragraph: &str) -> (String, DocxArchive) {
    let xml = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Text </w:t></w:r>{paragraph}</w:p><w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read");
    (xml, archive)
}

/// A field of `code` with a result, in both spellings.
fn spellings(lock: &str, code: &str) -> [String; 2] {
    let mark =
        |kind: &str, lock: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"{lock}/></w:r>"#);
    let result = "<w:r><w:t>old</w:t></w:r>";
    let instruction = format!("<w:r><w:instrText> {code} </w:instrText></w:r>");
    let marks = [mark("begin", lock), instruction, mark("separate", "")];
    [
        [&marks.concat(), result, &mark("end", "")].concat(),
        format!(r#"<w:fldSimple w:instr=" {code} "{lock}>{result}</w:fldSimple>"#),
    ]
}

/// The first field is locked or not in `doc` and in the file made of it.
fn assert_locked(archive: &DocxArchive, doc: &DocumentTree, locked: bool) -> String {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    let xml = document_xml_of(&bytes);
    let again = read_docx(&bytes).expect("reopen").document;
    for tree in [doc, &again] {
        let first = &tree.nth_paragraph(0).expect("a paragraph").fields[0];
        assert_eq!(first.is_locked(), locked, "{xml}");
    }
    xml
}

#[test]
fn every_spelling_of_the_lock_is_read_and_kept() {
    for (lock, locked) in LOCKS {
        for code in ["DATE", r"TOC \u", "PAGE"] {
            for field in spellings(lock, code) {
                let (xml, archive) = open(&field);
                let doc = &archive.document;
                assert_eq!(assert_locked(&archive, doc, locked), xml, "untouched");

                /* Text is typed in front of it: the field is what it was. */
                let at = LogicalPos::new(BlockPath::top(0), 2);
                let edited = assert_locked(&archive, &doc.insert_text(at, "X"), locked);
                /* A table of contents has two ends, never one element. */
                if !(code.starts_with("TOC") && field.starts_with("<w:fldSimple")) {
                    assert_eq!(edited, xml.replace("Text ", "TeXxt "), "its bytes");
                }
            }
        }
    }
}

/// Another code is a new `begin` mark, which says the same about the lock.
#[test]
fn another_code_has_the_lock_of_the_old_one() {
    for (lock, locked) in LOCKS {
        for field in spellings(lock, "DATE") {
            let (_, archive) = open(&field);
            let at = LogicalPos::new(BlockPath::top(0), 6);
            let doc = archive.document.set_field_instruction(at, "TIME");
            let xml = assert_locked(&archive, &doc.expect("a field"), locked);
            let marks = xml
                .matches(r#"w:fldCharType="begin" w:fldLock="1""#)
                .count();
            assert_eq!(marks, usize::from(locked), "{xml}");
            assert_eq!(
                xml.matches("w:fldLock").count(),
                usize::from(locked),
                "{xml}"
            );
            assert!(xml.contains(">TIME<") && !xml.contains("DATE"), "{xml}");
        }
    }
}

/// An empty page number gets a number, a locked one has none to show.
#[test]
fn an_empty_locked_page_number_stays_empty() {
    let simple = |lock: &str| format!(r#"<w:fldSimple w:instr="PAGE"{lock}"#);
    for (lock, locked) in LOCKS {
        let tags = [simple(lock) + "/>", simple(lock) + "></w:fldSimple>"];
        let [marks, _] = spellings(lock, "PAGE");
        let marks = marks.replace("<w:r><w:t>old</w:t></w:r>", "");
        for field in tags.into_iter().chain([marks]) {
            let (xml, archive) = open(&field);
            let paragraph = archive.document.nth_paragraph(0).expect("a paragraph");
            let shown = if locked { ("Text ", 0) } else { ("Text 1", 1) };
            assert_eq!((paragraph.text.as_str(), paragraph.fields.len()), shown);
            if locked {
                let at = LogicalPos::new(BlockPath::top(0), 2);
                let doc = archive.document.insert_text(at, "X");
                let bytes = write_docx(&archive, &doc).expect("write");
                let edited = document_xml_of(&bytes);
                assert_eq!(edited.matches(lock).count(), 1, "{edited}");
                assert_eq!(edited.matches("PAGE").count(), xml.matches("PAGE").count());
            }
        }
    }
}
