//! Issue #889 — number formats beyond the decimals: what a list shows, and
//! what a save writes of a format of its own.

use super::tests::{at, saved};
use super::*;
use crate::test_fixtures::{LIST_FORMAT_ITEMS, list_formats_docx, list_formats_numbering_xml};
use crate::{read_docx, save_docx, write_docx};
use engine::numbering::NumFmt;
use engine::{BlockPath, DocumentTree};

fn shown(doc: &DocumentTree) -> Vec<String> {
    let paragraphs = doc.blocks.iter().filter_map(|b| b.as_paragraph());
    paragraphs
        .map(|p| p.resolved_marker.clone().unwrap_or_default())
        .collect()
}

#[test]
fn a_list_shows_its_numbers_in_their_format_and_language() {
    let archive = read_docx(&list_formats_docx()).expect("read");
    let doc = &archive.document;
    assert_eq!(shown(doc), LIST_FORMAT_ITEMS.map(|(_, _, marker)| marker));
    let custom = doc.numbering.level_for(1, 0).expect("level");
    assert_eq!(custom.num_fmt, NumFmt::Custom("001, 002, 003, ...".into()));

    /* An edit counts and spells the same way. */
    let split = doc.split_paragraph(at(3)).with_list_markers_refreshed();
    assert_eq!(
        shown(&split)[..7],
        [
            "001.",
            "002.",
            "First",
            "الثاني",
            "الثالث",
            "الرابع",
            "واحد)"
        ]
    );
    /* A paragraph turned right to left speaks Arabic from then on. */
    let rtl = engine::TextDirection::Rtl;
    let turned = doc.try_set_direction(at(2), at(2), rtl).expect("turned");
    assert_eq!(shown(&turned)[2], "الأول");
}

#[test]
fn a_format_of_its_own_survives_every_save() {
    let archive = read_docx(&list_formats_docx()).expect("read");
    let doc = &archive.document;
    let untouched = write_docx(&archive, doc).expect("write");
    let again = read_docx(&untouched).expect("re-read");
    let source = list_formats_numbering_xml();
    let part = |a: &crate::DocxArchive| {
        let part = a
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/numbering.xml");
        String::from_utf8(part.expect("the part").1.clone()).expect("utf-8")
    };
    assert_eq!(part(&again), source);

    /* The list moved: a num of its own with the level's bytes, the pattern
    and its fallback included. */
    let moved = doc
        .shift_list_indent_at(&BlockPath::top(0), 1)
        .expect("a move");
    let xml = saved(&archive, &moved);
    assert!(
        xml.matches("w:format=\"001, 002, 003, ...\"").count() >= 1,
        "{xml}"
    );
    assert_eq!(xml.matches("mc:Fallback>").count() % 2, 0);

    /* Without the source part the writer spells it, bindings included. */
    let mut alone = doc.clone();
    alone.source_package = None;
    let reread = read_docx(&save_docx(&alone).expect("save")).expect("re-read");
    assert_eq!(shown(&reread.document), shown(doc));
    let level = |d: &DocumentTree| d.numbering.level_for(8, 0).map(|l| l.num_fmt.clone());
    assert_eq!(level(&reread.document), level(doc));
    assert!(part(&reread).contains("<mc:Fallback><w:numFmt w:val=\"decimal\"/></mc:Fallback>"));
}

/// The pattern comes from the file: one that names no format, one that is
/// very long, a `custom` without any.
#[test]
fn a_damaged_format_is_bounded() {
    let read = |format: &str| {
        let xml = format!(
            "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
             <w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\">{format}\
             <w:lvlText w:val=\"%1.\"/></w:lvl></w:abstractNum></w:numbering>"
        );
        let defs = parse_numbering_xml(xml.as_bytes()).expect("read");
        defs.abstract_nums[&0].levels[0].num_fmt.clone()
    };
    let long = "0".repeat(100_000);
    let long = read(&format!("<w:numFmt w:val=\"custom\" w:format=\"{long}\"/>"));
    let english = engine::DateLanguage::English;
    assert!(matches!(&long, NumFmt::Custom(p) if p.len() == 255));
    assert_eq!(long.spell(7, english), "7");
    let bare = read("<w:numFmt w:val=\"custom\"/>");
    assert_eq!(
        (bare.token(), bare.spell(7, english)),
        ("custom", "7".into())
    );
    let other = read("<w:numFmt w:val=\"upperRoman\" w:format=\"001\"/>");
    assert_eq!(other, NumFmt::UpperRoman);
}
