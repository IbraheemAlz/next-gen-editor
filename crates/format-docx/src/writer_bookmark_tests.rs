//! Bookmarks through the package (issue #866): one added to a document
//! read from Word is written as its two elements and nothing else, what an
//! edit does to one is what the next reader sees, and deleting it gives the
//! source bytes back.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, DocumentTree, LogicalPos, PathStep, StoryRef};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

/// Word's own spelling: run ids, a spelling mark at the end of the word, a
/// bookmark already there and the mark of the last edit.
const BODY: &str = concat!(
    r#"<w:p w:rsidR="00A1B2C3" w:rsidRDefault="00A1B2C3"><w:r w:rsidRPr="00112233"><w:t xml:space="preserve">See </w:t></w:r>"#,
    r#"<w:bookmarkStart w:id="3" w:name="Totals"/><w:proofErr w:type="spellStart"/><w:r w:rsidR="00445566"><w:rPr><w:b/></w:rPr><w:t>totls</w:t></w:r><w:proofErr w:type="spellEnd"/><w:bookmarkEnd w:id="3"/>"#,
    r#"<w:r><w:t xml:space="preserve"> below</w:t></w:r></w:p>"#,
    r#"<w:p><w:r><w:t>Second</w:t></w:r><w:bookmarkStart w:id="0" w:name="_GoBack"/><w:bookmarkEnd w:id="0"/></w:p>"#,
);

fn open() -> (String, DocxArchive) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{BODY}<w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read");
    (xml, archive)
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset,
    }
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> (String, DocumentTree) {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    let reread = read_docx(&bytes).expect("re-read").document;
    (document_xml_of(&bytes), reread)
}

/// `name start..end` of every bookmark of the body, as `block:offset`.
fn list(doc: &DocumentTree) -> Vec<String> {
    let place = |at: &LogicalPos| match at.path.steps.as_slice() {
        [PathStep::Block(i)] => format!("{i}:{}", at.offset),
        steps => panic!("not a body paragraph: {steps:?}"),
    };
    doc.bookmarks()
        .iter()
        .map(|b| format!("{} {}..{}", b.name, place(&b.start), place(&b.end)))
        .collect()
}

#[test]
fn a_new_bookmark_is_its_two_elements_and_nothing_else() {
    let (xml, archive) = open();
    let body = StoryRef::body();
    assert_eq!(
        list(&archive.document),
        ["Totals 0:4..0:9", "_GoBack 1:6..1:6"]
    );

    let doc = &archive.document;
    let both = doc
        .with_bookmark(&body, "Everything", &at(0, 0), &at(1, 6))
        .expect("added");
    let (saved, reread) = save(&archive, &both);
    let want = xml
        .replacen(
            r#"<w:r w:rsidRPr="00112233">"#,
            r#"<w:bookmarkStart w:id="4" w:name="Everything"/><w:r w:rsidRPr="00112233">"#,
            1,
        )
        .replacen(
            r#"<w:bookmarkEnd w:id="0"/>"#,
            r#"<w:bookmarkEnd w:id="0"/><w:bookmarkEnd w:id="4"/>"#,
            1,
        );
    assert_eq!(saved, want);
    assert_eq!(list(&reread), list(&both));

    /* An Arabic name, over part of a run: the run is cut, its text is not. */
    let part = doc
        .with_bookmark(&body, "المجموع_1", &at(1, 0), &at(1, 3))
        .expect("added");
    let (saved, reread) = save(&archive, &part);
    let cut = concat!(
        r#"<w:p><w:bookmarkStart w:id="4" w:name="المجموع_1"/><w:r><w:t>Sec</w:t></w:r>"#,
        r#"<w:bookmarkEnd w:id="4"/><w:r><w:t>ond</w:t></w:r>"#,
    );
    assert_eq!(
        saved,
        xml.replacen("<w:p><w:r><w:t>Second</w:t></w:r>", cut, 1)
    );
    assert_eq!(list(&reread), list(&part));

    let gone = part.without_bookmark("المجموع_1").expect("deleted");
    assert_eq!(save(&archive, &gone).0, xml, "the source bytes again");
}

#[test]
fn typing_at_the_ends_of_a_word_bookmark_saves_as_word_would() {
    let (xml, archive) = open();
    let doc = &archive.document;

    let behind = doc.insert_text(at(0, 9), "!");
    let (saved, reread) = save(&archive, &behind);
    assert_eq!(list(&reread)[0], "Totals 0:4..0:9", "{saved}");
    let inside = doc.insert_text(at(0, 4), "sub");
    let (saved, reread) = save(&archive, &inside);
    assert_eq!(list(&reread)[0], "Totals 0:4..0:12", "{saved}");
    /* The mark of the last edit keeps the run whole. */
    let end = doc.insert_text(at(1, 6), "X");
    let (saved, _) = save(&archive, &end);
    assert_eq!(saved, xml.replacen(">Second<", ">SecondX<", 1));

    let gone = doc.delete_range(at(0, 4), at(0, 9));
    let (saved, reread) = save(&archive, &gone);
    assert_eq!(list(&reread), ["_GoBack 1:6..1:6"], "{saved}");
    assert!(!saved.contains("Totals") && !saved.contains(r#"w:id="3""#));
}

/// A document made in the editor has no package to patch.
#[test]
fn a_bookmark_in_a_new_document_is_saved() {
    let doc = DocumentTree::from_paragraphs(["One".to_string(), "Two".to_string()]);
    let doc = doc
        .with_bookmark(&StoryRef::body(), "Both", &at(0, 1), &at(1, 2))
        .expect("added");
    let bytes = build_minimal_docx(&doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    let reread = read_docx(&bytes).expect("re-read").document;
    assert_eq!(list(&reread), ["Both 0:1..1:2"]);
}
