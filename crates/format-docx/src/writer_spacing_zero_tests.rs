//! Issue #623 — an explicit `<w:spacing w:after="0"/>` is a value: read
//! as one (it wins over docDefaults / the style it is based on, gap by
//! gap), and written back as one, so a regenerated paragraph or style
//! does not fall back to the template's 8 pt when the file is reopened.

use super::paragraph_format_tests::package;
use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use engine::{Alignment, Block, BlockPath, DocumentTree, LogicalPos, ParaProperties};

/// Word's default template: 8 pt after; "No Spacing" switches it off,
/// "heading 1" does so too and adds 12 pt before, "Lead" names only its
/// before.
const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="NoSpacing"><w:name w:val="No Spacing"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="240" w:after="0"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Lead"><w:name w:val="Lead"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="240"/></w:pPr></w:style></w:styles>"#;

const BODY: &str = r#"<w:p><w:r><w:t>normal</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="NoSpacing"/></w:pPr><w:r><w:t>none</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>heading</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Lead"/></w:pPr><w:r><w:t>lead</w:t></w:r></w:p><w:p><w:pPr><w:spacing w:after="0"/></w:pPr><w:r><w:t>direct</w:t></w:r></w:p>"#;

fn open() -> (DocxArchive, String) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{BODY}<w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&package(STYLES_XML, &xml)).expect("read");
    (archive, xml)
}

/// `(before, after)` twips of every paragraph.
fn gaps(doc: &DocumentTree) -> Vec<(i32, i32)> {
    doc.blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .map(|p| (p.props.spacing.before_twips, p.props.spacing.after_twips))
        .collect()
}

const WANT: [(i32, i32); 5] = [(0, 160), (0, 0), (240, 0), (240, 160), (0, 0)];

#[test]
fn an_explicit_zero_wins_and_the_zero_edit_save_is_identical() {
    let (archive, xml) = open();
    assert_eq!(gaps(&archive.document), WANT);
    let bytes = write_docx(&archive, &archive.document).expect("write");
    assert_eq!(document_xml_of(&bytes), xml);
}

/// A regenerated paragraph — its source markup gone, or only its `<w:jc>`
/// changed — spells its own zero and nothing it inherits.
#[test]
fn a_regenerated_paragraph_keeps_its_explicit_zero() {
    let (archive, _) = open();
    let at = |b: u32| LogicalPos::new(BlockPath::top(b), 0);
    let doc = archive
        .document
        .set_alignment(at(0), at(4), Alignment::Center);
    let mut bare = doc.clone();
    for b in bare.blocks.iter_mut() {
        if let Block::Paragraph(p) = b {
            p.source_markup = None;
            p.source_xml = None;
        }
    }
    for (what, doc) in [("spliced", doc), ("regenerated", bare)] {
        let bytes = write_docx(&archive, &doc).expect("write");
        let xml = document_xml_of(&bytes);
        assert_eq!(xml.matches("<w:spacing").count(), 1, "{what}: {xml}");
        assert!(
            xml.contains(r#"<w:spacing w:after="0"/><w:jc w:val="center"/>"#),
            "{what}: {xml}"
        );
        assert_eq!(gaps(&read_docx(&bytes).expect("reopen").document), WANT);
    }
}

/// Editing the style keeps the zero in `styles.xml`.
#[test]
fn an_edited_style_keeps_its_explicit_zero() {
    let (archive, _) = open();
    let patch = ParaProperties {
        alignment: Some(Alignment::Center),
        ..Default::default()
    };
    let doc = archive
        .document
        .modify_style("NoSpacing", Some(patch), None, None, None);
    let bytes = write_docx(&archive, &doc).expect("write");
    assert_eq!(gaps(&read_docx(&bytes).expect("reopen").document), WANT);
}
