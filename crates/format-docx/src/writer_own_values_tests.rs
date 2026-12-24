//! Issue #1103 — the `<w:pPr>` children the reader keeps as bytes
//! (`ct_ppr::ppr_child_is_read_only`) are written from the model where no
//! bytes say them: the paragraph's own values, never the ones it inherits.

use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, LogicalPos, ParagraphStyle};

fn five() -> ParaProperties {
    ParaProperties {
        outline_level: Some(2),
        widow_control: Some(false),
        contextual_spacing: Some(true),
        suppress_auto_hyphens: Some(true),
        suppress_line_numbers: Some(false),
        ..ParaProperties::default()
    }
}

/// A document of paragraphs with these own values, all in the style `Five`,
/// which gives [`five`].
fn document(own: &[ParaProperties]) -> DocumentTree {
    let mut doc = DocumentTree::new_document();
    let style = ParagraphStyle {
        id: "Five".into(),
        name: "Five".into(),
        based_on: Some("Normal".into()),
        para: five(),
        ..ParagraphStyle::default()
    };
    doc.styles.insert("Five".into(), style);
    let cascaded = |own: &ParaProperties| {
        let mut p = Paragraph {
            style_id: Some("Five".into()),
            direct_overrides: own.clone(),
            ..Paragraph::typed("text")
        };
        doc.style_cascade().recompute(&mut p, &doc.style_defaults);
        Block::Paragraph(p)
    };
    let blocks: Vec<Block> = own.iter().map(cascaded).collect();
    doc.blocks = blocks.into_iter().collect();
    doc
}

/// The children of each `<w:pPr>` of the saved body but for the style's name.
fn written(docx: &[u8]) -> Vec<String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(docx)).expect("a zip");
    let mut part = zip.by_name("word/document.xml").expect("the body");
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut part, &mut xml).expect("utf8");
    let props = xml.split("<w:pPr>").skip(1);
    let own = props.map(|p| p.split("</w:pPr>").next().unwrap_or_default());
    own.map(|p| p.replace("<w:pStyle w:val=\"Five\"/>", ""))
        .collect()
}

#[test]
fn a_paragraphs_own_values_are_written_and_inherited_ones_are_not() {
    /* The other value of each, for a paragraph that differs from its style. */
    let off = ParaProperties {
        outline_level: Some(9),
        widow_control: Some(true),
        contextual_spacing: Some(false),
        ..ParaProperties::default()
    };
    let own = [ParaProperties::default(), five(), off];
    let doc = document(&own);
    let saved = save_docx(&doc).expect("a package");
    let archive = read_docx(&saved).expect("a document");
    let shown = |doc: &DocumentTree| {
        let paras = doc.blocks.iter().filter_map(Block::as_paragraph);
        let bare = |p: &ParaProperties| ParaProperties {
            grab_bag: None,
            ..p.clone()
        };
        paras
            .map(|p| (bare(&p.props), bare(&p.direct_overrides)))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&archive.document), shown(&doc));
    assert_eq!(
        written(&saved),
        [
            "",
            "<w:widowControl w:val=\"0\"/><w:suppressLineNumbers w:val=\"0\"/>\
             <w:suppressAutoHyphens/><w:contextualSpacing/><w:outlineLvl w:val=\"2\"/>",
            "<w:widowControl/><w:contextualSpacing w:val=\"0\"/><w:outlineLvl w:val=\"9\"/>",
        ]
    );
    /* What was read has them as bytes: an edit writes each of them once. */
    let at = LogicalPos::new(BlockPath::top(1), 0);
    let edited = archive.document.insert_text(at, "more ");
    let again = save_docx(&edited).expect("a package");
    assert_eq!(written(&again), written(&saved));
}
