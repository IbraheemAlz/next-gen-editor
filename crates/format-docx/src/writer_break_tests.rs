//! Issue #871 — the breaks of a run through an edit and a save: each keeps its
//! kind, its formatting and what else its element said (`w:clear`).

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::text_input::{COLUMN_BREAK, LINE_BREAK, PAGE_BREAK};
use engine::{Block, BlockPath, DocumentTree, LogicalPos, SpanStyle};

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

/// Every spelling a break of the four kinds comes in, two of them side by side.
const BODY: &str = concat!(
    r#"<w:p><w:r w:rsidR="00A1"><w:rPr><w:b/></w:rPr><w:t>One</w:t>"#,
    r#"<w:br w:type="textWrapping" w:clear="all"/><w:t>two</w:t></w:r>"#,
    r#"<w:r><w:br w:clear="left"/><w:br/></w:r>"#,
    r#"<w:r><w:t>three</w:t><w:br  w:type="column" /><w:t>four</w:t></w:r>"#,
    r#"<w:r><w:br w:type="column"/><w:cr/><w:br w:type="page"/></w:r></w:p>"#,
);

fn open(body: &str) -> (String, DocxArchive) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&build_docx_with_styles(STYLES, &xml)).expect("read");
    (xml, archive)
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> String {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    document_xml_of(&bytes)
}

fn text(doc: &DocumentTree, block: usize) -> String {
    match &doc.blocks[block] {
        Block::Paragraph(p) => p.text.clone(),
        other => panic!("{other:?}"),
    }
}

/// The byte offset of `needle` in the first paragraph.
fn at(doc: &DocumentTree, needle: &str) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(0),
        offset: text(doc, 0).find(needle).expect("in the text") as u32,
    }
}

fn past(doc: &DocumentTree, needle: &str) -> LogicalPos {
    let mut pos = at(doc, needle);
    pos.offset += needle.len() as u32;
    pos
}

#[test]
fn an_edit_beside_a_break_leaves_its_element_alone() {
    let (xml, archive) = open(BODY);
    let doc = &archive.document;
    assert_eq!(
        text(doc, 0),
        format!(
            "One{LINE_BREAK}two{LINE_BREAK}{LINE_BREAK}three{COLUMN_BREAK}four{COLUMN_BREAK}\r{PAGE_BREAK}"
        )
    );
    assert_eq!(save(&archive, doc), xml, "nothing edited");
    for (word, typed) in [("One", "Oxne"), ("two", "txwo"), ("three", "txhree")] {
        let mut pos = at(doc, word);
        pos.offset += 1;
        assert_eq!(
            save(&archive, &doc.insert_text(pos, "x")),
            xml.replacen(word, typed, 1),
            "typed into {word}"
        );
    }
}

#[test]
fn a_break_takes_its_element_along() {
    let (_, archive) = open(BODY);
    let doc = &archive.document;
    let all = r#"<w:br w:type="textWrapping" w:clear="all"/>"#;
    let left = r#"<w:br w:clear="left"/>"#;

    /* Text in front of the first break, behind it, and a split on each side of
    it: the element stays with the character. */
    let first = past(doc, "One");
    let behind = LogicalPos {
        offset: first.offset + LINE_BREAK.len_utf8() as u32,
        ..first.clone()
    };
    for at in [&first, &behind] {
        let typed = save(&archive, &doc.insert_text(at.clone(), "xyz"));
        assert_eq!(typed.matches(all).count(), 1, "{typed}");
        let split = doc.split_paragraph(at.clone());
        let halves = save(&archive, &split);
        assert_eq!(halves.matches(all).count(), 1, "{halves}");
        let head = halves.split("</w:p>").next().expect("the first half");
        assert_eq!(head.contains(all), at.offset == behind.offset, "{head}");
        let joined = split.delete_range(
            at.clone(),
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0,
            },
        );
        assert_eq!(text(&joined, 0), text(doc, 0));
        let joined = save(&archive, &joined);
        assert_eq!(joined.matches(all).count(), 1, "{joined}");
        assert_eq!(joined.matches(left).count(), 1, "{joined}");
    }

    /* The first of the two breaks behind "two" is deleted: the second does not
    take over what the first one said. */
    let gone = past(doc, "two");
    let end = LogicalPos {
        offset: gone.offset + LINE_BREAK.len_utf8() as u32,
        ..gone.clone()
    };
    let one_left = save(&archive, &doc.delete_range(gone, end));
    assert!(!one_left.contains(left), "{one_left}");
    assert!(one_left.contains("<w:br/>"), "{one_left}");
    assert!(one_left.contains(all), "{one_left}");
    /* A replacement does not inherit it either. */
    let replaced = doc
        .delete_range(first.clone(), behind)
        .insert_text(first, &LINE_BREAK.to_string());
    let replaced = save(&archive, &replaced);
    assert!(!replaced.contains(all), "{replaced}");
}

/// A line of nothing but a break is as high as the break's own formatting
/// says, so a break the editor made is saved with it.
#[test]
fn a_break_made_here_keeps_its_formatting() {
    let big = SpanStyle {
        font_size: Some(40.0),
        ..SpanStyle::default()
    };
    for (kind, xml) in [
        (LINE_BREAK, "<w:br/>"),
        (PAGE_BREAK, r#"<w:br w:type="page"/>"#),
        (COLUMN_BREAK, r#"<w:br w:type="column"/>"#),
    ] {
        let (_, archive) = open("<w:p/>");
        let start = LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let typed = archive
            .document
            .insert_text(start.clone(), &format!("ab{kind}{kind}"));
        let end = LogicalPos {
            path: BlockPath::top(0),
            offset: text(&typed, 0).len() as u32,
        };
        let styled = typed.apply_style(start, end, big.clone());
        let saved = save(&archive, &styled);
        assert_eq!(
            saved
                .matches(&format!(r#"<w:rPr><w:sz w:val="80"/></w:rPr>{xml}</w:r>"#))
                .count(),
            2,
            "{saved}"
        );
        let back = read_docx(&build_docx_with_styles(STYLES, &saved)).expect("read again");
        let (Block::Paragraph(was), Block::Paragraph(is)) =
            (&styled.blocks[0], &back.document.blocks[0])
        else {
            panic!("a paragraph");
        };
        assert_eq!(is.text, was.text);
        assert_eq!(is.spans, was.spans);
    }
}
