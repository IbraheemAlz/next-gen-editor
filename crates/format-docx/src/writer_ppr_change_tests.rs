//! Issue #382 — a paragraph's tracked property change (`<w:pPrChange>`) is
//! read into the model (author / date / `w:id` and the recorded `<w:pPr>`),
//! saves byte-identical while untouched, keeps package-unique ids when a
//! paragraph split duplicates it, and accept / reject — single or all —
//! leave no `<w:pPrChange>` in the saved file: accepted, the current
//! properties stay; rejected, the recorded ones come back.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{Alignment, BlockPath, LogicalPos};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/></w:pPr></w:style></w:styles>"#;

/// Centred now; before the change it was a right-aligned `Quote`
/// paragraph with a frame (unmodeled, `<w:framePr>`). The mark is bold.
const CHANGED: &str = r#"<w:p><w:pPr><w:jc w:val="center"/><w:rPr><w:b/></w:rPr><w:pPrChange w:id="7" w:author="Ann" w:date="2026-03-01T00:00:00Z"><w:pPr><w:pStyle w:val="Quote"/><w:framePr w:w="2880"/><w:jc w:val="right"/></w:pPr></w:pPrChange></w:pPr><w:r><w:t>changed</w:t></w:r></w:p>"#;
const PLAIN: &str = r#"<w:p><w:r><w:t>plain</w:t></w:r></w:p>"#;

fn document(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    )
}

fn open(body: &str) -> (String, DocxArchive) {
    let xml = document(body);
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read fixture");
    (xml, archive)
}

fn save(archive: &DocxArchive, doc: &engine::DocumentTree) -> String {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    document_xml_of(&bytes)
}

fn reread(archive: &DocxArchive, doc: &engine::DocumentTree) -> engine::DocumentTree {
    read_docx(&write_docx(archive, doc).expect("write"))
        .expect("re-read")
        .document
}

#[test]
fn the_reader_models_the_change_and_an_untouched_save_is_identical() {
    let (xml, archive) = open(&format!("{CHANGED}{PLAIN}"));
    let doc = &archive.document;
    let p = doc.nth_paragraph(0).unwrap();
    assert_eq!(p.props.alignment, Some(Alignment::Center));
    let change = p.props_change().expect("pPrChange modeled");
    assert_eq!(
        (
            change.revision.author.as_str(),
            change.revision.date.as_str(),
            change.revision.id
        ),
        ("Ann", "2026-03-01T00:00:00Z", Some(7))
    );
    assert_eq!(change.style_id.as_deref(), Some("Quote"));
    assert_eq!(change.props.alignment, Some(Alignment::End));
    let frame = engine::GrabBag::fragments_of(&change.props.grab_bag);
    assert_eq!(frame, [br#"<w:framePr w:w="2880"/>"#.to_vec()]);
    assert!(doc.nth_paragraph(1).unwrap().props_change().is_none());
    assert!(doc.has_revisions());
    /* Listed once, as the paragraph's property change. */
    let entries = doc.revision_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].at.slot, engine::RevisionSlot::Props);
    assert_eq!(save(&archive, doc), xml);
}

#[test]
fn accepting_keeps_the_properties_and_drops_the_record() {
    let (_, archive) = open(&format!("{CHANGED}{PLAIN}"));
    let accepted = archive.document.resolve_all_revisions(true);
    assert!(!accepted.has_revisions());
    let xml = save(&archive, &accepted);
    assert!(!xml.contains("pPrChange"), "{xml}");
    assert!(xml.contains(r#"<w:jc w:val="center"/>"#), "{xml}");
    assert!(
        xml.contains("<w:rPr><w:b/></w:rPr>"),
        "the mark keeps its run properties: {xml}"
    );
    let again = reread(&archive, &accepted);
    let p = again.nth_paragraph(0).unwrap();
    assert_eq!(p.props.alignment, Some(Alignment::Center));
    assert!(p.props_change().is_none());
}

#[test]
fn rejecting_restores_the_recorded_properties() {
    let (_, archive) = open(&format!("{CHANGED}{PLAIN}"));
    let rejected = archive.document.resolve_all_revisions(false);
    assert!(!rejected.has_revisions());
    let p = rejected.nth_paragraph(0).unwrap();
    assert_eq!(p.style_id.as_deref(), Some("Quote"));
    assert_eq!(p.props.alignment, Some(Alignment::End));
    assert_eq!(
        p.props.indent.start_twips, 720,
        "the Quote style cascades again"
    );
    let xml = save(&archive, &rejected);
    assert!(!xml.contains("pPrChange"), "{xml}");
    assert!(xml.contains(r#"<w:pStyle w:val="Quote"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:framePr w:w="2880"/>"#), "{xml}");
    /* The writer spells the end alignment `end` (`jc_val`); the re-read
    below proves it reads back as the recorded `right`. */
    assert!(xml.contains(r#"<w:jc w:val="end"/>"#), "{xml}");
    assert!(
        xml.contains("<w:rPr><w:b/></w:rPr>"),
        "the mark keeps its run properties: {xml}"
    );
    let again = reread(&archive, &rejected);
    let p = again.nth_paragraph(0).unwrap();
    assert_eq!(p.style_id.as_deref(), Some("Quote"));
    assert_eq!(p.props.alignment, Some(Alignment::End));
    assert!(p.props_change().is_none());
    assert!(!again.has_revisions());
}

#[test]
fn a_single_resolution_addresses_the_change_by_its_entry() {
    let (_, archive) = open(&format!("{PLAIN}{CHANGED}"));
    let doc = &archive.document;
    let entry = doc.revision_entries().into_iter().next().expect("entry");
    assert_eq!(entry.at.path, BlockPath::top(1));
    let id = entry.id;
    let at = doc.revision_by_id(id).expect("by id");
    let rejected = doc.resolve_revision(&at, false).expect("resolved");
    assert_eq!(
        rejected.nth_paragraph(1).unwrap().props.alignment,
        Some(Alignment::End)
    );
    assert!(!rejected.has_revisions());
}

#[test]
fn a_split_paragraph_keeps_unique_change_ids() {
    let (_, archive) = open(&format!("{CHANGED}{PLAIN}"));
    let split = archive.document.split_paragraph(LogicalPos {
        path: BlockPath::top(0),
        offset: 3,
    });
    let xml = save(&archive, &split);
    let ids: Vec<&str> = xml
        .match_indices("<w:pPrChange w:id=\"")
        .map(|(at, m)| {
            let v = &xml[at + m.len()..];
            &v[..v.find('"').unwrap()]
        })
        .collect();
    assert_eq!(ids.len(), 2, "{xml}");
    assert_ne!(ids[0], ids[1], "{xml}");
    assert!(ids.contains(&"7"), "{xml}");
}

#[test]
fn a_change_nested_in_a_recorded_ppr_is_not_read() {
    /* Hostile: a pPrChange inside the recorded pPr. Read once, never
    recursively; the bytes still round-trip. */
    let body = r#"<w:p><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="1" w:author="A"><w:pPr><w:jc w:val="left"/><w:pPrChange w:id="2" w:author="B"><w:pPr><w:jc w:val="right"/></w:pPr></w:pPrChange></w:pPr></w:pPrChange></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#;
    let (xml, archive) = open(body);
    let p = archive.document.nth_paragraph(0).unwrap();
    let change = p.props_change().expect("outer change");
    assert_eq!(change.revision.id, Some(1));
    assert!(change.props.change.is_none());
    assert_eq!(save(&archive, &archive.document), xml);
}
