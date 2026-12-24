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

/// A page-setup change writes the explicit widths and the separator in
/// Word's spelling, and they read back unchanged. Issue #705 — the wider left margin narrows the text area
/// from 9026 to 8666 twips, and the columns are written at the widths they
/// are laid out at (2880 + 720 + 5426, each × 8666 / 9026), not at the ones
/// of the old text area.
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
        xml.contains(r#"<w:cols w:num="2" w:sep="1" w:space="720" w:equalWidth="0"><w:col w:w="2765" w:space="691"/><w:col w:w="5210"/></w:cols>"#),
        "{xml}"
    );
    let rest = r#"<w:bidi/><w:docGrid w:linePitch="360"/></w:sectPr>"#;
    assert!(xml.contains(rest), "{xml}");
    let reread = read_docx(&saved).expect("reread");
    let s = &reread.document.body_section;
    assert_eq!(s.columns, edited.body_section.columns);
    assert!(s.bidi);
    assert_eq!(s.geometry.margin_left, 90.0);
}

/// What the reader reported about the columns, as the user reads it.
fn column_warnings(archive: &DocxArchive) -> Vec<String> {
    archive
        .warnings
        .iter()
        .map(crate::DocxWarning::detail)
        .filter(|d| d.contains("w:cols"))
        .collect()
}

/// Issue #729 — `w:num` is held to Word's 45 columns and says so; the old
/// `u8` parse took 60 columns as they came and read 300 — or any longer
/// digit string — as ONE. `0` is the plain body, no count at all is
/// reported as unusable, and the source bytes are kept whatever they say.
#[test]
fn a_column_count_past_words_limit_is_held_and_reported() {
    let huge = "9".repeat(40);
    for (num, count, report) in [
        ("45", 45, None),
        ("46", 45, Some(r#"w:cols/@w:num = "46" → 45 columns"#)),
        ("300", 45, Some(r#"w:cols/@w:num = "300" → 45 columns"#)),
        (huge.as_str(), 45, Some("→ 45 columns")),
        ("1", 1, None),
        ("0", 1, None),
        (" 2 ", 2, None),
        ("-3", 1, Some(r#"w:cols/@w:num = "-3""#)),
        ("two", 1, Some(r#"w:cols/@w:num = "two""#)),
    ] {
        let sect_pr = format!(r#"<w:sectPr><w:cols w:num="{num}" w:space="120"/></w:sectPr>"#);
        let archive = open(&sect_pr);
        let c = &archive.document.body_section.columns;
        assert_eq!(c.column_count(), count, "{num}");
        assert!(engine::column_count_in_bound(usize::from(c.count)), "{num}");
        let reported = column_warnings(&archive);
        match report {
            Some(text) => {
                assert_eq!(reported.len(), 1, "{num}: {reported:?}");
                assert!(reported[0].contains(text), "{num}: {reported:?}");
            }
            None => assert!(reported.is_empty(), "{num}: {reported:?}"),
        }
        let saved = write_docx(&archive, &archive.document).expect("write");
        assert_eq!(document_xml_of(&saved), document(&sect_pr), "{num}");
    }
}

/// Issue #729 — a `<w:col>` list past the limit loses its tail and says so
/// ONCE; with equal widths the list is not what the section lays out with,
/// so there is nothing to report.
#[test]
fn an_overlong_column_list_is_reported_once() {
    let list = r#"<w:col w:w="100" w:space="10"/>"#.repeat(60);
    for (attrs, count, reports) in [
        (r#"w:equalWidth="0""#, engine::MAX_COLUMNS, 1),
        (r#"w:num="2" w:space="360""#, 2, 0),
    ] {
        let archive = open(&format!(
            "<w:sectPr><w:cols {attrs}>{list}</w:cols></w:sectPr>"
        ));
        let c = &archive.document.body_section.columns;
        assert_eq!(c.column_count(), count, "{attrs}");
        let reported = column_warnings(&archive);
        assert_eq!(reported.len(), reports, "{attrs}: {reported:?}");
        assert!(
            reported
                .iter()
                .all(|r| r == "w:cols holds more than 45 columns; the first 45 are kept"),
            "{reported:?}"
        );
    }
}

/// Issue #705 — what a one-column section says about its next columns, the
/// space between them and the line between, waits for them, in Word and
/// here: it is read on a plain body, a page-setup change leaves the element
/// alone, and one written whole says it too.
#[test]
fn one_column_keeps_the_space_and_the_line_of_the_next_ones() {
    let line = r#"<w:cols w:sep="1" w:space="720"/>"#;
    let metric = r#"<w:cols w:space="708"/>"#;
    let none = r#"<w:cols w:space="0"/>"#;
    let listed = r#"<w:cols w:equalWidth="0"><w:col w:w="9360"/></w:cols>"#;
    for (cols, separator, gutter_pt, written) in [
        (line, true, 36.0, line),
        (metric, false, 35.4, metric),
        (none, false, 0.0, none),
        /* The default space is not worth an element. */
        ("", false, 36.0, ""),
        (r#"<w:cols w:space="720"/>"#, false, 36.0, ""),
        (listed, false, 36.0, ""),
    ] {
        let want = engine::ColumnSpec {
            separator,
            ..engine::ColumnSpec::equal(1, gutter_pt)
        };
        let archive = open(&format!(
            r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>{cols}</w:sectPr>"#
        ));
        assert_eq!(archive.document.body_section.columns, want, "{cols}");
        let at = LogicalPos::new(BlockPath::top(0), 0);
        let mut wider = archive
            .document
            .set_section_margins_at(at, 36.0, 36.0, 36.0, 36.0);
        for expected in [cols, written] {
            let saved = write_docx(&archive, &wider).expect("write");
            let xml = document_xml_of(&saved);
            assert!(
                xml.contains(&format!(r#"w:footer="720"/>{expected}</w:sectPr>"#)),
                "{cols}: {xml}"
            );
            let reread = read_docx(&saved).expect("reread");
            assert_eq!(reread.document.body_section.columns, want, "{cols}");
            wider.body_section.source_xml = None;
        }
    }
    /* A document built here says it too. */
    let mut fresh = engine::DocumentTree::from_text("fresh");
    fresh.body_section.columns.separator = true;
    let saved = crate::writer::build_minimal_docx(&fresh).expect("build");
    let reread = read_docx(&saved).expect("reread");
    assert!(reread.document.body_section.columns.separator);
}

/// A section that is back at one column is the one the file describes: its
/// bytes are written back (here with the `<w:docGrid>` no model holds),
/// whatever space the columns in between had. The same for a recovery
/// snapshot from before #705, which holds no space for one column.
#[test]
fn back_at_one_column_the_section_keeps_its_bytes() {
    let sect_pr = r#"<w:sectPr w:rsidR="00A1"><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/><w:cols w:space="708"/><w:docGrid w:linePitch="360"/></w:sectPr>"#;
    let archive = open(sect_pr);
    let at = || LogicalPos::new(BlockPath::top(0), 0);
    let two = archive.document.set_section_columns_at(at(), 2, 36.0);
    let one = two.set_section_columns_at(at(), 1, 36.0);
    assert_ne!(
        one.body_section.columns,
        archive.document.body_section.columns
    );
    let mut old = archive.document.clone();
    old.body_section.columns.gutter_pt = 0.0;
    for doc in [one, old] {
        let xml = document_xml_of(&write_docx(&archive, &doc).expect("write"));
        assert!(xml.contains(sect_pr), "{xml}");
    }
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
