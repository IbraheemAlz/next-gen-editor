//! Issue #865 — a tracked section change (`<w:sectPrChange>`) holds the page
//! setup the section HAD. The reader took that one for the section: a page
//! turned to landscape under Track Changes opened upright, in the old columns,
//! and the next save wrote it so.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, LogicalPos};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const TURNED: &str = r#"<w:sectPr w:rsidR="00B2"><w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:cols w:space="720"/><w:sectPrChange w:id="7" w:author="Ada" w:date="2026-01-02T03:04:05Z"><w:sectPr w:rsidR="00A1"><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="720" w:footer="720" w:gutter="0"/><w:cols w:num="2" w:space="720"/></w:sectPr></w:sectPrChange></w:sectPr>"#;

#[test]
fn a_tracked_section_change_is_not_the_section() {
    let one = format!("<w:p><w:pPr>{TURNED}</w:pPr><w:r><w:t>one</w:t></w:r></w:p>");
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{one}<w:p><w:r><w:t>two</w:t></w:r></w:p>{TURNED}</w:body></w:document>"#
    );
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read");
    let sections = archive.document.effective_sections();
    assert_eq!(sections.len(), 2);
    for s in &sections {
        assert_eq!((s.geometry.width, s.geometry.height), (792.0, 612.0));
        assert_eq!(s.geometry.margin_left, 72.0);
        assert_eq!(s.columns.count, 1);
    }
    let saved = |doc: &DocumentTree| document_xml_of(&write_docx(&archive, doc).expect("write"));
    assert_eq!(saved(&archive.document), xml);
    /* Typing leaves both sections and their records alone. */
    let typed = archive
        .document
        .insert_text(LogicalPos::new(BlockPath::top(1), 3), "!");
    assert_eq!(saved(&typed), xml.replace("two<", "two!<"));
}
