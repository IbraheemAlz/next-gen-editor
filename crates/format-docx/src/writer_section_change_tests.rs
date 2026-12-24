//! Issues #865 / #967 — a tracked section change (`<w:sectPrChange>`) holds
//! the page setup the section HAD. The reader took that one for the section: a
//! page turned to landscape under Track Changes opened upright, in the old
//! columns, and the next save wrote it so. Now it is the section's record, for
//! a reviewer to accept or reject, and one made here is written the same way.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, LogicalPos, ReviewStamp, RevisionSlot, SectionChange};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const TURNED: &str = r#"<w:sectPr w:rsidR="00B2"><w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:cols w:space="720"/><w:sectPrChange w:id="7" w:author="Ada" w:date="2026-01-02T03:04:05Z"><w:sectPr w:rsidR="00A1"><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="720" w:footer="720" w:gutter="0"/><w:cols w:num="2" w:space="720"/></w:sectPr></w:sectPrChange></w:sectPr>"#;

/// `one` ends a section, `two` is in the last one; both say `sect_pr`.
fn two_sections(sect_pr: &str) -> String {
    let one = format!("<w:p><w:pPr>{sect_pr}</w:pPr><w:r><w:t>one</w:t></w:r></w:p>");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{one}<w:p><w:r><w:t>two</w:t></w:r></w:p>{sect_pr}</w:body></w:document>"#
    )
}

fn open(xml: &str) -> DocxArchive {
    read_docx(&build_docx_with_styles(STYLES_XML, xml)).expect("read")
}

fn saved(archive: &DocxArchive, doc: &DocumentTree) -> String {
    document_xml_of(&write_docx(archive, doc).expect("write"))
}

/// The changes `doc` records of its sections.
fn changes(doc: &DocumentTree) -> Vec<&SectionChange> {
    doc.section_props()
        .filter_map(|s| s.change.as_deref())
        .collect()
}

#[test]
fn a_tracked_section_change_is_not_the_section() {
    let xml = two_sections(TURNED);
    let archive = open(&xml);
    let sections = archive.document.effective_sections();
    assert_eq!(sections.len(), 2);
    for s in &sections {
        assert_eq!((s.geometry.width, s.geometry.height), (792.0, 612.0));
        assert_eq!(s.geometry.margin_left, 72.0);
        assert_eq!(s.columns.count, 1);
    }
    assert_eq!(saved(&archive, &archive.document), xml);
    /* Typing leaves both sections and their records alone. */
    let typed = archive
        .document
        .insert_text(LogicalPos::new(BlockPath::top(1), 3), "!");
    assert_eq!(saved(&archive, &typed), xml.replace("two<", "two!<"));
}

#[test]
fn a_change_read_from_a_file_can_be_decided() {
    let xml = two_sections(TURNED);
    let archive = open(&xml);
    let doc = &archive.document;
    let entries = doc.revision_entries();
    let slots: Vec<_> = entries.iter().map(|e| e.at.slot).collect();
    assert_eq!(slots, [RevisionSlot::Section, RevisionSlot::BodySection]);
    for e in &entries {
        let r = e.revision;
        assert_eq!((r.author.as_str(), r.id), ("Ada", Some(7)));
        assert_eq!(r.date, "2026-01-02T03:04:05Z");
    }
    let (before, change) = TURNED.split_once("<w:sectPrChange").expect("a change");
    let was = &change[change.find("<w:sectPr ").expect("what it was")..];
    let was = was.strip_suffix("</w:sectPrChange></w:sectPr>");
    let rejected = doc.resolve_all_revisions(false);
    for s in rejected.effective_sections() {
        assert_eq!((s.geometry.width, s.geometry.margin_left), (612.0, 36.0));
        assert_eq!(s.columns.count, 2);
    }
    let expected = two_sections(was.expect("closed"));
    assert_eq!(saved(&archive, &rejected), expected);
    let accepted = doc.resolve_all_revisions(true);
    let expected = two_sections(&format!("{before}</w:sectPr>"));
    assert_eq!(saved(&archive, &accepted), expected);
}

#[test]
fn a_change_made_here_is_written_and_read_back() {
    let plain = r#"<w:sectPr w:rsidR="00B2"><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708"/><w:docGrid w:linePitch="360"/></w:sectPr>"#;
    let xml = two_sections(plain);
    let archive = open(&xml);
    let review = ReviewStamp {
        author: "A \"B\" & C",
        date: "2026-12-24T09:00:00Z",
    };
    let doc = &archive.document;
    let mut changed = doc.clone();
    for block in [0, 1] {
        let at = LogicalPos::new(BlockPath::top(block), 0);
        changed = changed.set_section_margins_at(at, 36.0, 36.0, 36.0, 36.0);
    }
    let made = changed.settle_section_changes(doc, Some(review));
    assert_eq!(changes(&made).len(), 2);
    let written = saved(&archive, &made);
    /* What is written anew has the gutter the schema asks for. */
    let narrow = plain
        .replace("1440", "720")
        .replace(r#"w:footer="708"/>"#, r#"w:footer="708" w:gutter="0"/>"#);
    let narrow = narrow.strip_suffix("</w:sectPr>").expect("closed");
    let record = |id| {
        format!(
            r#"{narrow}<w:sectPrChange w:id="{id}" w:author="A &quot;B&quot; &amp; C" w:date="2026-12-24T09:00:00Z">{plain}</w:sectPrChange></w:sectPr>"#
        )
    };
    let expected = two_sections("@").replacen('@', &record(1), 1);
    assert_eq!(written, expected.replacen('@', &record(2), 1));
    /* What comes back decides the same way. */
    let again = open(&written);
    for (accept, expected) in [(false, doc), (true, &changed)] {
        let decided = again.document.resolve_all_revisions(accept);
        assert_eq!(saved(&again, &decided), saved(&archive, expected));
    }
}

/// A record that says nothing about the section was made of one the file says
/// nothing about; a record in the recorded section is none.
#[test]
fn an_empty_and_a_nested_record() {
    let record = r#"w:id="1" w:author="Ada""#;
    let size = r#"<w:pgSz w:w="8000" w:h="8000"/>"#;
    let columns = r#"<w:cols w:num="2" w:space="720"/>"#;
    let nested = format!("<w:sectPrChange {record}><w:sectPr/></w:sectPrChange>");
    for (what, count) in [
        (format!("<w:sectPrChange {record}/>"), 1),
        (format!("<w:sectPrChange {record}></w:sectPrChange>"), 1),
        (
            format!("<w:sectPrChange {record}><w:sectPr/></w:sectPrChange>"),
            1,
        ),
        (
            format!(
                "<w:sectPrChange {record}><w:sectPr>{columns}{nested}</w:sectPr></w:sectPrChange>"
            ),
            2,
        ),
    ] {
        let xml = two_sections(&format!("<w:sectPr>{size}{what}</w:sectPr>"));
        let archive = open(&xml);
        assert_eq!(saved(&archive, &archive.document), xml);
        let recorded = changes(&archive.document);
        assert_eq!(recorded.len(), 2, "{what}");
        for change in recorded {
            assert!(change.before.change.is_none(), "{what}");
            assert_eq!(change.before.columns.count, count, "{what}");
        }
        let rejected = archive.document.resolve_all_revisions(false);
        assert!(!rejected.has_revisions());
        let a4 = engine::PageGeometry::a4();
        assert!(rejected.section_props().all(|s| s.geometry == a4), "{what}");
        assert!(!saved(&archive, &rejected).contains("8000"), "{what}");
    }
}
