//! Issue #840 — a paragraph's `<w:pPr>` says what the paragraph itself says:
//! its own `<w:widowControl>` is read and kept.

use super::paragraph_format_tests::package;
use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, DocumentTree, LogicalPos, ParaProperties};

/// Word's default template in small: 8 pt after; "heading 1" is 12 pt
/// before; "Quoted" is centred, indented, and lets its lines part.
const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="240"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Quoted"><w:name w:val="Quoted"/><w:basedOn w:val="Normal"/><w:pPr><w:widowControl/><w:ind w:left="720"/><w:jc w:val="center"/></w:pPr></w:style></w:styles>"#;

/// 0: a heading that says nothing itself; 1: one centred on its own, in the
/// old spelling, with an attribute the model does not know; 2: a quote that
/// switches widow control off and is `right` aligned; 3: plain text.
const BODY: &str = r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Chapter</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading1"/><w:spacing w:before="480" w:beforeLines="10"/><w:jc w:val="center"/></w:pPr><w:r><w:t>Centred</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Quoted"/><w:widowControl w:val="0"/><w:jc w:val="right"/></w:pPr><w:r><w:t>Quote</w:t></w:r></w:p><w:p><w:r><w:t>Plain</w:t></w:r></w:p>"#;

fn open() -> (DocxArchive, String) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{BODY}<w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&package(STYLES_XML, &xml)).expect("read");
    (archive, xml)
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> (String, DocumentTree) {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    let reopened = read_docx(&bytes).expect("reopen").document;
    (document_xml_of(&bytes), reopened)
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn props(doc: &DocumentTree, i: u32) -> &ParaProperties {
    &doc.nth_paragraph(i).expect("a paragraph").props
}

/// One letter typed at the start of every paragraph.
fn type_everywhere(doc: &DocumentTree) -> DocumentTree {
    (0..4).fold(doc.clone(), |d, i| d.insert_text(at(i, 0), "x"))
}

/// The source with that letter in it, and nothing else changed.
fn typed(xml: &str) -> String {
    xml.replace("<w:t>", "<w:t>x")
}

#[test]
fn a_paragraphs_own_widow_control_is_read_and_kept() {
    let (archive, xml) = open();
    let doc = &archive.document;
    let p = doc.nth_paragraph(2).expect("the quote");
    assert_eq!(p.props.widow_control, Some(false), "its own word wins");
    assert_eq!(p.direct_overrides.widow_control, Some(false));
    assert_eq!(props(doc, 0).widow_control, None, "nobody says anything");
    assert_eq!(save(&archive, doc).0, xml, "a zero-edit save");
    assert_eq!(save(&archive, &type_everywhere(doc)).0, typed(&xml));

    /* It is the paragraph's own formatting: another style, or an edit of
    this one, leaves it. */
    let restyled = doc.set_paragraph_style(at(2, 0), at(2, 0), Some("Heading1".into()));
    assert_eq!(props(&restyled, 2).widow_control, Some(false));
    let on = ParaProperties {
        widow_control: Some(true),
        ..Default::default()
    };
    let edited = doc.modify_style("Heading1", Some(on), None, None, None);
    assert_eq!(props(&edited, 0).widow_control, Some(true));
    assert_eq!(props(&edited, 2).widow_control, Some(false));
    let (_, reopened) = save(&archive, &type_everywhere(&restyled));
    assert_eq!(props(&reopened, 2).widow_control, Some(false));
}
