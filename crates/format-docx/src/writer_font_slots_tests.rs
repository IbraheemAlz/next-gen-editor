//! Issue #415 — `<w:rFonts>` slot by slot: a save writes the names a run had,
//! and an edit changes the slots it is about.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, LogicalPos};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

/// The ways a run names its fonts: `(element, after a bold run is written
/// without its source)`.
const FONTS: [(&str, &str); 7] = [
    (
        r#"<w:rFonts w:ascii="Arial" w:hAnsi="Georgia"/>"#,
        r#"<w:rFonts w:ascii="Arial" w:hAnsi="Georgia"/>"#,
    ),
    (
        r#"<w:rFonts w:ascii="Arial" w:eastAsia="SimSun" w:hAnsi="Arial" w:cs="Amiri"/>"#,
        r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Amiri" w:eastAsia="SimSun"/>"#,
    ),
    (
        r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="Arial"/>"#,
        r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="Arial"/>"#,
    ),
    (
        r#"<w:rFonts w:ascii="Arial"/>"#,
        r#"<w:rFonts w:ascii="Arial"/>"#,
    ),
    (
        r#"<w:rFonts w:hAnsi="Georgia" w:cs="Amiri"/>"#,
        r#"<w:rFonts w:hAnsi="Georgia" w:cs="Amiri"/>"#,
    ),
    (
        r#"<w:rFonts w:eastAsia="SimSun" w:hint="eastAsia"/>"#,
        r#"<w:rFonts w:eastAsia="SimSun" w:hint="eastAsia"/>"#,
    ),
    (
        r#"<w:rFonts w:ascii="Arial" w:hAnsiTheme="minorHAnsi" w:eastAsia="Yu Mincho" w:eastAsiaTheme="minorEastAsia"/>"#,
        r#"<w:rFonts w:ascii="Arial" w:eastAsiaTheme="minorEastAsia" w:hAnsiTheme="minorHAnsi"/>"#,
    ),
];

fn open(fonts: &str) -> DocxArchive {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr>{fonts}</w:rPr><w:t>naïve</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
    );
    read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read")
}

fn styled(archive: &DocxArchive, patch: SpanStyle) -> DocumentTree {
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    archive.document.apply_style(at(0), at(6), patch)
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..Default::default()
    }
}

fn picked(name: &str) -> SpanStyle {
    SpanStyle {
        font_family: engine::FontFamily::from_display_name(name),
        ..Default::default()
    }
}

/// The run's formatting as `edited` is saved and read again, and the element.
fn saved(archive: &DocxArchive, edited: &DocumentTree) -> (SpanStyle, String) {
    let bytes = write_docx(archive, edited).expect("write");
    let xml = document_xml_of(&bytes);
    let back = read_docx(&bytes).expect("reads back").document;
    (style_of(&back), rfonts(&xml))
}

fn style_of(doc: &DocumentTree) -> SpanStyle {
    doc.nth_paragraph(0).expect("a paragraph").style_at(0)
}

fn paragraph(doc: &mut DocumentTree) -> &mut engine::Paragraph {
    let block = doc.blocks.get_mut(0).and_then(|b| b.as_paragraph_mut());
    block.expect("a paragraph")
}

fn rfonts(xml: &str) -> String {
    let at = xml.find("<w:rFonts").expect("fonts");
    let end = xml[at..].find("/>").expect("an end") + 2;
    xml[at..at + end].to_string()
}

#[test]
fn an_edited_run_spells_its_slots_as_before() {
    for (fonts, _) in FONTS {
        let archive = open(fonts);
        let edited = styled(&archive, bold());
        let (style, xml) = saved(&archive, &edited);
        assert_eq!(xml, fonts);
        assert_eq!(style, style_of(&edited), "{fonts}");
    }
}

/// A run that comes from somewhere else (a paste, a new document) says the
/// same in our own words.
#[test]
fn a_run_without_a_source_names_the_same_slots() {
    for (fonts, own) in FONTS {
        let mut doc = styled(&open(fonts), bold());
        doc.source_package = None;
        paragraph(&mut doc).source_markup = None;
        let bytes = crate::save_docx(&doc).expect("save");
        assert_eq!(rfonts(&document_xml_of(&bytes)), own);
        let back = read_docx(&bytes).expect("reads back").document;
        let fonts_of = |s: SpanStyle| (s.font_family, s.font_family_cs, s.font_bindings);
        assert_eq!(fonts_of(style_of(&back)), fonts_of(style_of(&doc)), "{own}");
    }
}

/// A font picked for Latin text takes `ascii` and `hAnsi`; the East Asian name
/// stays, and goes when the font is one for that text.
#[test]
fn a_picked_font_takes_its_slots() {
    let named = |xml: &str, slot: &str| {
        let from = xml.split_once(&format!(" w:{slot}=\""))?.1;
        Some(from.split_once('"')?.0.to_string())
    };
    for (fonts, _) in FONTS {
        let archive = open(fonts);
        let some = |name: &str| Some(name.to_string());

        let (_, xml) = saved(&archive, &styled(&archive, picked("Verdana")));
        assert_eq!(named(&xml, "ascii"), some("Verdana"), "{xml}");
        assert_eq!(named(&xml, "hAnsi"), some("Verdana"), "{xml}");
        assert!(!xml.contains("w:hAnsiTheme"), "{xml}");
        for kept in ["eastAsia", "eastAsiaTheme", "cs", "hint"] {
            assert_eq!(named(&xml, kept), named(fonts, kept), "{kept}: {xml}");
        }

        let han = picked("Source Han Sans").with_cs_twins();
        let (_, xml) = saved(&archive, &styled(&archive, han.with_east_asian_font()));
        for slot in ["ascii", "hAnsi", "eastAsia", "cs"] {
            assert_eq!(named(&xml, slot), some("Source Han Sans"), "{slot}: {xml}");
        }
        assert!(!xml.contains("Theme"), "{xml}");
    }
}

/// A run that takes another one's look (the Format Painter) does not keep the
/// East Asian name it had.
#[test]
fn a_run_that_takes_another_look_keeps_no_name_of_its_own() {
    let archive = open(r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="SimSun"/>"#);
    let mut edited = archive.document.clone();
    let p = paragraph(&mut edited);
    p.spans[0].style = picked("Georgia");
    p.dirty = true;
    let (_, xml) = saved(&archive, &edited);
    assert_eq!(xml, r#"<w:rFonts w:ascii="Georgia" w:hAnsi="Georgia"/>"#);
}
