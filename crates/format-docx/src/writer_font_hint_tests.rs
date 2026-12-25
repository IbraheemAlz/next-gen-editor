//! Issue #1235 — `<w:rFonts w:hint="eastAsia"/>` is read, and written from what
//! was read: a run keeps it through an edit, text without its source spells it,
//! and what clears the fonts takes it away.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, ClearScope, LogicalPos};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const TEXT: &str = "\u{201c}\u{4e1c}\u{4eac}\u{201d}";

/// One run of [`TEXT`] that says `rfonts`.
fn open(rfonts: &str) -> (String, DocxArchive) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr>{rfonts}</w:rPr><w:t>{TEXT}</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read");
    (xml, archive)
}

fn whole() -> [LogicalPos; 2] {
    [0, TEXT.len() as u32].map(|offset| LogicalPos {
        path: BlockPath::top(0),
        offset,
    })
}

fn restyled(archive: &DocxArchive, style: SpanStyle) -> String {
    let [start, end] = whole();
    let edited = archive.document.apply_style(start, end, style);
    document_xml_of(&write_docx(archive, &edited).expect("write"))
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    }
}

const ALL_SLOTS: &str =
    r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="SimSun" w:hint="eastAsia"/>"#;

#[test]
fn a_run_keeps_its_hint_through_an_edit() {
    for (rfonts, hinted) in [
        (ALL_SLOTS, true),
        (r#"<w:rFonts w:hint="eastAsia"/>"#, true),
        (r#"<w:rFonts w:hint="eastAsia" w:ascii="Arial"/>"#, true),
        (
            r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:hint="eastAsia"/>"#,
            true,
        ),
        (
            r#"<w:rFonts w:asciiTheme="minorEastAsia" w:hint="eastAsia"/>"#,
            true,
        ),
        (r#"<w:rFonts w:hint="default"/>"#, false),
        (
            r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:hint="cs"/>"#,
            false,
        ),
    ] {
        let (source, archive) = open(rfonts);
        let read = archive.document.nth_paragraph(0).expect("text").style_at(0);
        assert_eq!(read.hints_east_asia(), hinted, "{rfonts}");
        let saved = write_docx(&archive, &archive.document).expect("write");
        assert_eq!(document_xml_of(&saved), source, "no edit");
        let expected = source.replace(rfonts, &format!("{rfonts}<w:b/>"));
        assert_eq!(restyled(&archive, bold()), expected);
    }
}

/// Text that comes without its source (pasted, or out of a snapshot).
#[test]
fn a_run_without_its_source_spells_the_hint() {
    let (_, archive) = open(ALL_SLOTS);
    let style = archive.document.nth_paragraph(0).expect("text").style_at(0);
    let mut out = String::new();
    emit_rpr(&style, &mut out);
    assert_eq!(out, format!("<w:rPr>{ALL_SLOTS}</w:rPr>"));
    let (_, bare) = open(r#"<w:rFonts w:hint="eastAsia"/>"#);
    let style = bare.document.nth_paragraph(0).expect("text").style_at(0);
    let mut out = String::new();
    emit_rpr(&style, &mut out);
    assert_eq!(out, r#"<w:rPr><w:rFonts w:hint="eastAsia"/></w:rPr>"#);
}

/// Another font keeps the hint; Clear All Formatting takes both away, and a
/// save does not bring the hint back from the source.
#[test]
fn another_font_keeps_it_and_clearing_takes_it_away() {
    let (_, archive) = open(ALL_SLOTS);
    let verdana = SpanStyle {
        font_family: engine::FontFamily::from_display_name("Verdana"),
        ..SpanStyle::default()
    };
    let xml = restyled(&archive, verdana);
    let expected = ALL_SLOTS.replace("Arial", "Verdana");
    assert!(xml.contains(&expected), "{xml}");

    for rfonts in [ALL_SLOTS, r#"<w:rFonts w:hint="eastAsia"/>"#] {
        let (_, archive) = open(rfonts);
        let [start, end] = whole();
        let targets = archive.document.range_targets(&start, &end);
        let cleared = archive
            .document
            .try_clear_formatting(&targets, ClearScope::All, None)
            .expect("something to clear");
        let xml = document_xml_of(&write_docx(&archive, &cleared).expect("write"));
        assert!(!xml.contains("w:rFonts"), "{xml}");
    }
}
