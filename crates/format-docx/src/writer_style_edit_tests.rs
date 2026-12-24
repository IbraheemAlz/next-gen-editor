//! Issues #840 / #841 — a paragraph's `<w:pPr>` says what the paragraph
//! itself says, no more and no less: its own `<w:widowControl>` is read and
//! kept, and neither an edit of its style nor another style writes the
//! style's values into it.

use super::paragraph_format_tests::package;
use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use engine::{Alignment, BlockPath, DocumentTree, LogicalPos, ParaProperties};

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

/// 24 pt before, centred: what the user sets on "heading 1".
fn heading_patch() -> ParaProperties {
    ParaProperties {
        alignment: Some(Alignment::Center),
        spacing: engine::Spacing {
            before_twips: 480,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn typing_after_a_style_edit_changes_the_text_only() {
    let (archive, xml) = open();
    let doc = archive
        .document
        .modify_style("Heading1", Some(heading_patch()), None, None, None);
    assert_eq!(props(&doc, 0).spacing.before_twips, 480);
    let (out, reopened) = save(&archive, &type_everywhere(&doc));
    assert_eq!(out, typed(&xml));
    for i in 0..4 {
        assert_eq!(props(&reopened, i), props(&doc, i), "paragraph {i}");
    }

    /* And a second edit of the style still reaches the heading in the
    saved file. */
    let left = ParaProperties {
        alignment: Some(Alignment::Start),
        ..Default::default()
    };
    let again = reopened.modify_style("Heading1", Some(left), None, None, None);
    assert_eq!(props(&again, 0).alignment, Some(Alignment::Start));
    assert_eq!(
        props(&again, 1).alignment,
        Some(Alignment::Center),
        "its own"
    );
}

/// What the PARAGRAPH changed is written, whatever its style said before.
#[test]
fn a_change_of_the_paragraph_is_written_after_a_style_edit() {
    let (archive, xml) = open();
    /* The quote's style is centred. The user sends the paragraph to the
    right by hand, and makes the quote's style left-aligned afterwards. */
    let doc = archive
        .document
        .set_paragraph_style(at(3, 0), at(3, 0), Some("Quoted".into()));
    let doc = doc.set_alignment(at(3, 0), at(3, 0), Alignment::End);
    let left = ParaProperties {
        alignment: Some(Alignment::Start),
        ..Default::default()
    };
    let doc = doc.modify_style("Quoted", Some(left), None, None, None);
    assert_eq!(props(&doc, 3).alignment, Some(Alignment::End));
    let (out, reopened) = save(&archive, &doc);
    assert_eq!(props(&reopened, 3), props(&doc, 3));
    assert_eq!(
        out,
        xml.replace(
            "<w:p><w:r><w:t>Plain",
            "<w:p><w:pPr><w:pStyle w:val=\"Quoted\"/><w:jc w:val=\"right\"/></w:pPr>\
             <w:r><w:t>Plain"
        )
    );

    /* A change of one child leaves the paragraph's other ones alone. */
    let doc = archive
        .document
        .modify_style("Heading1", Some(heading_patch()), None, None, None)
        .set_line_spacing(at(0, 0), at(1, 0), 2.0);
    let (out, reopened) = save(&archive, &doc);
    for i in 0..4 {
        assert_eq!(props(&reopened, i), props(&doc, i), "paragraph {i}");
    }
    assert_eq!(
        out,
        xml.replacen(
            "<w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>",
            "<w:pPr><w:pStyle w:val=\"Heading1\"/>\
             <w:spacing w:line=\"480\" w:lineRule=\"auto\"/></w:pPr>",
            1
        )
        .replace(
            "w:beforeLines=\"10\"/>",
            "w:line=\"480\" w:lineRule=\"auto\" w:beforeLines=\"10\"/>"
        )
    );
}

/// Another style is another `<w:pStyle>`, as in Word.
#[test]
fn applying_a_style_writes_its_name_only() {
    let (archive, xml) = open();
    let doc = archive
        .document
        .set_paragraph_style(at(0, 0), at(0, 0), Some("Quoted".into()));
    let doc = doc.set_paragraph_style(at(3, 0), at(3, 0), Some("Heading1".into()));
    let (out, reopened) = save(&archive, &doc);
    let want = xml.replacen("\"Heading1\"", "\"Quoted\"", 1).replace(
        "<w:p><w:r><w:t>Plain",
        "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Plain",
    );
    assert_eq!(out, want);
    for i in 0..4 {
        assert_eq!(props(&reopened, i), props(&doc, i), "paragraph {i}");
    }
}

/// A package without a style table gets the definition with the style.
#[test]
fn a_style_applied_in_a_file_without_styles_keeps_its_look() {
    let body = "<w:p><w:r><w:t>Plain</w:t></w:r></w:p>";
    let archive = read_docx(&crate::test_fixtures::docx_with_body(body)).expect("read");
    let doc = archive
        .document
        .set_paragraph_style(at(0, 0), at(0, 0), Some("Heading1".into()));
    let (_, reopened) = save(&archive, &doc);
    assert_ne!(props(&doc, 0).spacing, engine::Spacing::default());
    assert_eq!(props(&reopened, 0), props(&doc, 0));
}
