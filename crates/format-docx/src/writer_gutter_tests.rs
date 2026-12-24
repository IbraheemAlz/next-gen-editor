//! Issue #610 — the binding gutter: `<w:pgMar w:gutter>`,
//! `<w:rtlGutter/>` and settings.xml's `<w:gutterAtTop/>` through the reader
//! and the writer. A zero-edit save keeps the `<w:sectPr>` bytes; a page
//! setup change writes `<w:pgMar>` with the gutter in, where it used to lose
//! it.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, GutterSide, LogicalPos};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

fn document(sect_pr: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>bound</w:t></w:r></w:p>{sect_pr}</w:body></w:document>"#
    )
}

/// A Letter section with 1 in margins, `gutter` spelled as the attribute's
/// text and `extra` children after `<w:cols>`.
fn sect_pr(gutter: &str, extra: &str) -> String {
    format!(
        r#"<w:sectPr w:rsidR="00B2"><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720"{gutter}/><w:cols w:space="720"/>{extra}</w:sectPr>"#
    )
}

fn open(sect_pr: &str) -> DocxArchive {
    let docx = build_docx_with_styles(STYLES_XML, &document(sect_pr));
    let archive = read_docx(&docx).expect("read");
    let saved = write_docx(&archive, &archive.document).expect("write");
    assert_eq!(
        document_xml_of(&saved),
        document(sect_pr),
        "a zero-edit save keeps the section bytes"
    );
    archive
}

fn start() -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), 0)
}

/// The gutter narrows the text area on the binding edge; the margins stay
/// what the file says.
#[test]
fn the_reader_keeps_the_gutter_beside_the_margins() {
    let archive = open(&sect_pr(r#" w:gutter="720""#, ""));
    let s = &archive.document.body_section;
    assert_eq!(s.geometry.gutter, 36.0);
    assert!(!s.geometry.rtl_gutter);
    assert_eq!(s.geometry.margin_left, 72.0);
    let page = archive.document.effective_sections()[0].page_geometry();
    assert_eq!((page.margin_left, page.margin_right), (108.0, 72.0));
    assert_eq!(page.content_width(), 432.0);
    assert_eq!(archive.document.text_width_of(s.geometry), 432.0);
}

/// `<w:rtlGutter/>` is an on / off element: bound on the right, unless it
/// says no.
#[test]
fn a_right_to_left_gutter_binds_on_the_right() {
    for (extra, side) in [
        ("<w:rtlGutter/>", GutterSide::Right),
        (r#"<w:rtlGutter w:val="1"/>"#, GutterSide::Right),
        (r#"<w:rtlGutter w:val="0"/>"#, GutterSide::Left),
        (r#"<w:rtlGutter w:val="false"/>"#, GutterSide::Left),
        (r#"<w:bidi/><w:rtlGutter/>"#, GutterSide::Right),
        /* A right-to-left section is not bound on the right by itself. */
        ("<w:bidi/>", GutterSide::Left),
    ] {
        let archive = open(&sect_pr(r#" w:gutter="720""#, extra));
        let section = &archive.document.effective_sections()[0];
        assert_eq!(section.gutter_side(), side, "{extra}");
    }
}

/// A gutter that is no measure, or outside Word's 0 .. 22 in, is reported
/// and read as something usable; one that is a measure but would leave this
/// page no text stays what the file says (another paper size may hold it)
/// and the page takes the part of it that leaves a tenth of an inch.
#[test]
fn a_hostile_gutter_leaves_a_text_area() {
    for (value, read, reported) in [
        ("NaN", 0.0, true),
        ("-720", 0.0, true),
        ("99999999", 1584.0, true),
        ("11000", 550.0, false),
        ("0", 0.0, false),
    ] {
        let archive = open(&sect_pr(&format!(r#" w:gutter="{value}""#), ""));
        let g = archive.document.body_section.geometry;
        assert_eq!(g.gutter, read, "{value}");
        let page = archive.document.effective_sections()[0].page_geometry();
        assert!(page.content_width() >= 7.19, "{value}: {page:?}");
        assert_eq!(
            !archive.warnings.is_empty(),
            reported,
            "{value}: {:?}",
            archive.warnings
        );
    }
}

/// The defect: any page-setup change rebuilt `<w:pgMar>` from the margins
/// alone, so the binding edge was lost with the first margin typed. The
/// changed element says the gutter; one that has none says what the file
/// said about it, a zero or nothing.
#[test]
fn a_page_setup_change_writes_the_gutter_back() {
    let edit = |archive: &DocxArchive| {
        archive
            .document
            .set_section_margins_at(start(), 54.0, 54.0, 54.0, 90.0)
    };
    let bound = open(&sect_pr(
        r#" w:gutter="567""#,
        "<w:titlePg/><w:bidi/><w:rtlGutter/>",
    ));
    let edited = edit(&bound);
    let saved = write_docx(&bound, &edited).expect("write");
    let xml = document_xml_of(&saved);
    assert!(
        xml.contains(
            r#"<w:pgMar w:top="1080" w:right="1080" w:bottom="1080" w:left="1800" w:header="720" w:footer="720" w:gutter="567"/>"#
        ),
        "{xml}"
    );
    assert!(
        xml.contains("<w:titlePg/><w:bidi/><w:rtlGutter/></w:sectPr>"),
        "CT_SectPr order: {xml}"
    );
    let reread = read_docx(&saved).expect("reread");
    let (a, b) = (
        reread.document.body_section.geometry,
        edited.body_section.geometry,
    );
    assert!((a.gutter - b.gutter).abs() < 1e-3 && a.rtl_gutter == b.rtl_gutter);

    for none in [r#" w:gutter="0""#, ""] {
        let plain = open(&sect_pr(none, ""));
        let saved = write_docx(&plain, &edit(&plain)).expect("write");
        let xml = document_xml_of(&saved);
        assert!(
            xml.contains(&format!(
                r#"w:left="1800" w:header="720" w:footer="720"{none}/>"#
            )),
            "{xml}"
        );
    }
}

/// `<w:gutterAtTop/>` lives in settings.xml, applies to every section of
/// the document and is not written by the page setup.
#[test]
fn the_settings_part_says_a_gutter_is_at_the_top() {
    let docx = crate::test_fixtures::gutter_docx(false, true);
    let archive = read_docx(&docx).expect("read");
    let doc = &archive.document;
    assert!(doc.settings.gutter_at_top && doc.settings.gutter_on_top());
    let section = &doc.effective_sections()[0];
    assert_eq!(section.gutter_side(), GutterSide::Top);
    let page = section.page_geometry();
    assert_eq!((page.margin_top, page.margin_left), (108.0, 72.0));
    /* Under mirror margins Word binds on the inside edge. */
    let both = read_docx(&crate::test_fixtures::gutter_docx(true, true)).expect("read");
    let doc = &both.document;
    assert!(doc.settings.gutter_at_top && !doc.settings.gutter_on_top());
    assert_eq!(doc.effective_sections()[0].gutter_side(), GutterSide::Left);
    /* Both parts survive a page-setup edit byte for byte. */
    let settings = |zip: &[u8]| {
        use std::io::Read;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip)).expect("zip");
        let mut s = String::new();
        z.by_name("word/settings.xml")
            .expect("settings part")
            .read_to_string(&mut s)
            .expect("utf-8");
        s
    };
    let edited = doc.set_section_margins_at(start(), 54.0, 54.0, 54.0, 54.0);
    let saved = write_docx(&both, &edited).expect("write");
    let source = settings(&crate::test_fixtures::gutter_docx(true, true));
    assert_eq!(settings(&saved), source);
    assert!(source.contains("<w:mirrorMargins/><w:gutterAtTop/>"));
}
