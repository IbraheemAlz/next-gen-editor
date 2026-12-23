//! Issue #460 — uneven text columns: `<w:cols w:equalWidth="0">` with one
//! `<w:col w:w w:space>` per column, `w:sep`, and the section's `<w:bidi/>`
//! through the reader and the writer (a zero-edit save keeps the
//! `<w:sectPr>` bytes; a page-setup change regenerates them faithfully).

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, ColumnDef, LogicalPos};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

/// Word's "Left" preset with the line between, right to left; Word's own
/// attribute order, plus the children it always writes after `<w:cols>`.
const SECT_PR: &str = r#"<w:sectPr w:rsidR="00A1"><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/><w:cols w:num="2" w:sep="1" w:space="720" w:equalWidth="0"><w:col w:w="2880" w:space="720"/><w:col w:w="5426"/></w:cols><w:bidi/><w:docGrid w:linePitch="360"/></w:sectPr>"#;

fn document(sect_pr: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>columns</w:t></w:r></w:p>{sect_pr}</w:body></w:document>"#
    )
}

fn open(sect_pr: &str) -> DocxArchive {
    read_docx(&build_docx_with_styles(STYLES_XML, &document(sect_pr))).expect("read")
}

fn left_preset_cols() -> Vec<ColumnDef> {
    vec![
        ColumnDef {
            width_pt: 144.0,
            space_pt: 36.0,
        },
        ColumnDef {
            width_pt: 271.3,
            space_pt: 0.0,
        },
    ]
}

#[test]
fn the_reader_keeps_every_column_width_the_separator_and_the_direction() {
    let archive = open(SECT_PR);
    let s = &archive.document.body_section;
    assert_eq!(s.columns.count, 2);
    assert!(!s.columns.equal_width);
    assert_eq!(s.columns.cols, left_preset_cols());
    assert!(s.columns.separator);
    assert_eq!(s.columns.gutter_pt, 36.0);
    assert!(s.bidi, "`<w:bidi/>` makes the section right to left");
}

/// `<w:col>` children decide the count when the widths are explicit; with
/// `w:equalWidth` on they are ignored; a single explicit column is the
/// plain body.
#[test]
fn explicit_children_decide_the_count_only_while_equal_width_is_off() {
    let three = open(
        r#"<w:sectPr><w:cols w:num="2" w:equalWidth="false"><w:col w:w="2000" w:space="300"/><w:col w:w="3000" w:space="200"/><w:col w:w="2500"/></w:cols></w:sectPr>"#,
    );
    let c = &three.document.body_section.columns;
    assert_eq!(
        c.count, 3,
        "three `<w:col>` children, whatever `w:num` says"
    );
    assert_eq!(c.column_count(), 3);
    assert_eq!(c.cols[1].space_pt, 10.0);
    let equal = open(
        r#"<w:sectPr><w:cols w:num="2" w:space="360"><w:col w:w="2000"/><w:col w:w="3000"/></w:cols></w:sectPr>"#,
    );
    let e = &equal.document.body_section.columns;
    assert!(e.equal_width && e.cols.is_empty() && e.count == 2);
    let one = open(r#"<w:sectPr><w:cols w:equalWidth="0"><w:col w:w="9000"/></w:cols></w:sectPr>"#);
    assert!(!one.document.body_section.columns.is_multi());
}

/// A malformed width keeps the default (0; the layout falls back to equal
/// columns when nothing usable is left) and the list stops at Word's
/// 45-column limit.
#[test]
fn malformed_and_overlong_column_lists_stay_bounded() {
    let mut cols = String::new();
    for _ in 0..60 {
        cols.push_str(r#"<w:col w:w="NaN" w:space="-5"/>"#);
    }
    let archive = open(&format!(
        r#"<w:sectPr><w:cols w:equalWidth="0">{cols}</w:cols></w:sectPr>"#
    ));
    let c = &archive.document.body_section.columns;
    assert_eq!(c.cols.len(), engine::MAX_COLUMNS);
    assert!(
        c.cols
            .iter()
            .all(|d| d.width_pt.is_finite() && d.width_pt >= 0.0 && d.space_pt >= 0.0),
        "{:?}",
        c.cols
    );
}

/// A zero-edit save writes the source `<w:sectPr>` bytes verbatim (the
/// #112 verified passthrough re-derives the same columns from them).
#[test]
fn a_zero_edit_save_keeps_the_section_bytes() {
    let archive = open(SECT_PR);
    let saved = write_docx(&archive, &archive.document).expect("write");
    assert!(
        document_xml_of(&saved).contains(SECT_PR),
        "{}",
        document_xml_of(&saved)
    );
}

/// A page-setup change regenerates the section: the explicit widths, the
/// separator and the direction are written in Word's spelling and read
/// back unchanged.
#[test]
fn a_regenerated_section_writes_the_uneven_columns_back() {
    let archive = open(SECT_PR);
    let edited = archive.document.set_section_margins_at(
        LogicalPos::new(BlockPath::top(0), 0),
        72.0,
        72.0,
        72.0,
        90.0,
    );
    let saved = write_docx(&archive, &edited).expect("write");
    let xml = document_xml_of(&saved);
    assert!(
        xml.contains(r#"<w:cols w:num="2" w:sep="1" w:space="720" w:equalWidth="0"><w:col w:w="2880" w:space="720"/><w:col w:w="5426"/></w:cols>"#),
        "{xml}"
    );
    assert!(xml.contains("<w:bidi/></w:sectPr>"), "{xml}");
    let reread = read_docx(&saved).expect("reread");
    let s = &reread.document.body_section;
    assert_eq!(s.columns, edited.body_section.columns);
    assert!(s.bidi);
    assert_eq!(s.geometry.margin_left, 90.0);
}

/// An interior (paragraph-mark) section carries its own uneven columns,
/// and the trailing section keeps its equal ones.
#[test]
fn an_interior_section_keeps_its_own_columns() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:sectPr><w:type w:val="continuous"/><w:cols w:num="2" w:space="720" w:equalWidth="0"><w:col w:w="5426" w:space="720"/><w:col w:w="2880"/></w:cols></w:sectPr></w:pPr><w:r><w:t>first</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p><w:sectPr><w:cols w:num="3" w:space="360"/></w:sectPr></w:body></w:document>"#;
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, xml)).expect("read");
    let sections = archive.document.effective_sections();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].columns.cols.len(), 2);
    assert_eq!(sections[0].columns.cols[0].width_pt, 271.3);
    assert!(sections[1].columns.equal_width);
    assert_eq!(sections[1].columns.count, 3);
    let saved = write_docx(&archive, &archive.document).expect("write");
    assert_eq!(
        document_xml_of(&saved),
        xml,
        "zero-edit save is byte-identical"
    );
}
