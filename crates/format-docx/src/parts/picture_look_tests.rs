//! Issue #1338 — what the `<pic:spPr>` of a picture says about its look.

use crate::opc::archive::DocxArchive;
use crate::test_fixtures::{border_look, pictures_in_looks_docx};
use crate::{read_docx, write_docx};
use engine::drawing::{LineStripes, Shape, ShapeFill, ShapeLine, ShapeLineJoin};

fn read(looks: &[&str]) -> DocxArchive {
    let looks: Vec<(&str, &str)> = looks.iter().map(|l| ("", *l)).collect();
    read_docx(&pictures_in_looks_docx(&looks)).expect("read")
}

/// The look of every picture, one a paragraph.
fn looks(archive: &DocxArchive) -> Vec<Option<Shape>> {
    let paragraphs = archive
        .document
        .blocks
        .iter()
        .filter_map(|b| b.as_paragraph());
    paragraphs
        .flat_map(|p| &p.inline_objects)
        .map(|o| {
            assert!(o.drawing.is_none(), "it is a picture");
            o.look.as_deref().cloned()
        })
        .collect()
}

fn line(look: &Option<Shape>) -> ShapeLine {
    look.clone().and_then(|l| l.line).expect("a border")
}

#[test]
fn a_border_is_read_like_the_line_of_a_shape() {
    let borders = [
        r#"<a:ln w="76200" cap="sq" cmpd="thickThin"><a:solidFill><a:srgbClr val="C00000"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:effectLst/>"#,
        r#"<a:ln w="12700"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:prstDash val="dash"/></a:ln>"#,
        r#"<a:ln><a:solidFill><a:schemeClr val="accent1"><a:alpha val="50000"/></a:schemeClr></a:solidFill></a:ln>"#,
    ]
    .map(border_look);
    let archive = read(&borders.each_ref().map(String::as_str));
    let looks = looks(&archive);
    let first = line(&looks[0]);
    assert_eq!(
        (first.width_emu, &first.paint, first.join, first.stripes),
        (
            76_200,
            &ShapeFill::Solid([0xC0, 0, 0, 255]),
            ShapeLineJoin::Miter,
            LineStripes::ThickThin
        )
    );
    assert!(first.dash.is_empty());
    let theme = line(&looks[1]);
    assert_eq!(theme.paint, ShapeFill::Solid([0, 0, 0, 255]));
    assert_eq!(
        (theme.width_emu, &theme.dash[..]),
        (12_700, &[4_000, 3_000][..])
    );
    let accent = line(&looks[2]);
    assert_eq!(accent.width_emu, 9_525, "a line that names no width");
    assert_eq!(accent.paint, ShapeFill::Solid([0x44, 0x72, 0xC4, 128]));
}

#[test]
fn a_picture_without_a_border_has_no_look() {
    let plain = [
        /* What Word writes for a picture that was pasted. */
        "<a:noFill/><a:ln><a:noFill/></a:ln>",
        "<a:ln w=\"9525\"/>",
        "",
    ]
    .map(border_look);
    let archive = read(&plain.each_ref().map(String::as_str));
    assert_eq!(looks(&archive), [None, None, None]);
}

#[test]
fn a_save_without_an_edit_keeps_every_byte() {
    let look = border_look(
        r#"<a:ln w="28575" cmpd="dbl"><a:solidFill><a:srgbClr val="C00000"/></a:solidFill></a:ln>"#,
    );
    let source = pictures_in_looks_docx(&[(" rot=\"1800000\"", look.as_str())]);
    let part = |docx: &[u8]| {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
        let mut xml = String::new();
        let mut entry = zip.by_name("word/document.xml").unwrap();
        std::io::Read::read_to_string(&mut entry, &mut xml).unwrap();
        xml
    };
    let archive = read_docx(&source).unwrap();
    assert!(looks(&archive)[0].is_some());
    assert_eq!(part(&write_docx(&archive, &archive.document).unwrap()), part(&source));
}
