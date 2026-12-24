//! Issue #1080 — `<w:sectPr><w:vAlign>`: read, written where it changes and
//! nowhere else, brought back to a session of a build that did not read it.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, LogicalPos, PageSetupChange, PageVAlign};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const PAGE: &str = r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/><w:cols w:space="708"/>"#;

/// Two sections: `first` and `last` are what their `<w:sectPr>` say besides
/// the page.
fn docx(first: &str, last: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:sectPr>{PAGE}{first}<w:titlePg/><w:docGrid w:linePitch="360"/></w:sectPr></w:pPr><w:r><w:t>cover</w:t></w:r></w:p><w:p><w:r><w:t>text</w:t></w:r></w:p><w:sectPr>{PAGE}{last}<w:docGrid w:linePitch="360"/></w:sectPr></w:body></w:document>"#
    );
    build_docx_with_styles(STYLES_XML, &xml)
}

fn aligned(doc: &DocumentTree) -> Vec<PageVAlign> {
    doc.effective_sections().iter().map(|s| s.v_align).collect()
}

/// The document with the section of block `at` aligned, saved from the tree
/// alone, as the editor saves.
fn set(doc: &DocumentTree, at: u32, v_align: PageVAlign) -> DocumentTree {
    let change = PageSetupChange {
        v_align: Some(v_align),
        ..PageSetupChange::default()
    };
    doc.try_set_page_setup_at(LogicalPos::new(BlockPath::top(at), 0), &change)
        .expect("room")
        .expect("a change")
}

fn saved(doc: &DocumentTree) -> Vec<u8> {
    let docx = save_docx(doc).expect("save");
    crate::check_document_xml_well_formed(&docx).expect("well-formed");
    docx
}

use PageVAlign::{Both, Bottom, Center, Top};

const CENTER: &str = r#"<w:vAlign w:val="center"/>"#;

#[test]
fn every_value_is_read_and_a_file_nobody_edits_keeps_its_bytes() {
    let val = |v: &str| format!("<w:vAlign w:val=\"{v}\"/>");
    for (xml, v_align) in [
        (String::new(), Top),
        (val("top"), Top),
        (val("center"), Center),
        (val("both"), Both),
        (val("bottom"), Bottom),
        (val("sideways"), Top),
        ("<w:vAlign/>".into(), Top),
    ] {
        let docx = docx(&xml, "");
        let doc = read_docx(&docx).expect("read").document;
        assert_eq!(aligned(&doc), [v_align, Top], "{xml}");
        assert_eq!(document_xml_of(&saved(&doc)), document_xml_of(&docx));
    }
}

#[test]
fn a_change_writes_the_element_and_nothing_else() {
    let docx_with = |first: &str, last: &str| document_xml_of(&docx(first, last));
    let doc = read_docx(&docx(CENTER, "")).expect("read").document;
    let bottom = r#"<w:vAlign w:val="bottom"/>"#;
    for (at, v_align, expected) in [
        (0, Bottom, docx_with(bottom, "")),
        (0, Top, docx_with("", "")),
        (1, Bottom, docx_with(CENTER, bottom)),
    ] {
        let edited = set(&doc, at, v_align);
        let out = saved(&edited);
        assert_eq!(document_xml_of(&out), expected, "{at} {v_align:?}");
        let back = read_docx(&out).expect("reopen").document;
        assert_eq!(aligned(&back), aligned(&edited));
    }
}

/// A document made here has no `<w:sectPr>` of its own to put it into.
#[test]
fn a_new_document_says_it_too() {
    let mut doc = set(&DocumentTree::from_text("cover"), 0, Center);
    let back = read_docx(&saved(&doc)).expect("reopen").document;
    assert_eq!(aligned(&back), [Center]);
    doc.body_section = engine::SectionProps {
        v_align: Both,
        ..Default::default()
    };
    let back = read_docx(&saved(&doc)).expect("reopen").document;
    assert_eq!(aligned(&back), [Both], "beside a stock page");
}

/// `<w:sectPrChange>` holds what it was.
#[test]
fn a_recorded_change_keeps_what_it_was() {
    let doc = read_docx(&docx(CENTER, "")).expect("read").document;
    let review = engine::ReviewStamp {
        author: "Ada",
        date: "2026-12-24T09:00:00Z",
    };
    let edited = set(&doc, 0, Bottom).settle_section_changes(&doc, Some(review));
    let out = saved(&edited);
    let xml = document_xml_of(&out);
    let (now, was) = xml.split_once("<w:sectPrChange ").expect("a record");
    assert!(now.contains(r#"<w:vAlign w:val="bottom"/>"#), "{now}");
    assert!(was.contains(CENTER), "{was}");
    let back = read_docx(&out).expect("reopen").document;
    assert_eq!(aligned(&back.resolve_all_revisions(true)), [Bottom, Top]);
    assert_eq!(aligned(&back.resolve_all_revisions(false)), [Center, Top]);
}

/// The snapshot of a build that did not read it says nothing, and the writer
/// would take that for a user who set the page back to the top.
#[test]
fn an_older_session_gets_it_from_the_file() {
    let recorded = format!(
        r#"{CENTER}<w:docGrid w:linePitch="300"/><w:sectPrChange w:id="1" w:author="Ada" w:date="2026-01-02T03:04:05Z"><w:sectPr>{PAGE}<w:vAlign w:val="bottom"/></w:sectPr></w:sectPrChange>"#
    );
    let last = r#"<w:vAlign w:val="both"/>"#;
    let docx = docx(CENTER, last);
    let mut xml = document_xml_of(&docx);
    let at = xml.rfind(last).expect("the last section");
    let end = xml.rfind("</w:sectPr>").expect("its end");
    xml.replace_range(at..end, &recorded);
    let docx = build_docx_with_styles(STYLES_XML, &xml);
    let doc = read_docx(&docx).expect("read").document;
    assert_eq!(aligned(&doc), [Center, Center]);
    let mut old = doc.clone();
    old.complete_sections(|s| {
        s.v_align = Top;
        if let Some(change) = s.change.as_deref_mut() {
            change.before.v_align = Top;
        }
    });
    assert_eq!(aligned(&old), [Top, Top]);
    for (format, stands) in [(4, [Center, Center]), (5, [Top, Top])] {
        let mut history = [old.clone(), old.clone()];
        crate::complete_restored_settings(&mut history, format);
        for d in &history {
            assert_eq!(aligned(d), stands, "format {format}");
        }
        let [d, _] = history;
        if format == 4 {
            assert_eq!(d.body_section, doc.body_section);
            assert_eq!(document_xml_of(&saved(&d)), document_xml_of(&docx));
        }
    }
}
