//! Issue #1306 — which font files are read from a document.

use super::*;
use crate::test_fixtures::{EMBEDDED_FONT_KEY, embedded_font_docx, mixed_with_key};

const FONT: &[u8] = include_bytes!("../../../../ts/fonts/LiberationSans-Regular.ttf");
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn package(rows: &str, rels: &str, parts: &[(&str, Vec<u8>)]) -> SourcePackage {
    let table = format!(r#"<w:fonts xmlns:w="{W}" xmlns:r="{R}">{rows}</w:fonts>"#);
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
    );
    let mut entries = vec![
        ("word/fontTable.xml", table.into_bytes()),
        ("word/_rels/fontTable.xml.rels", rels.into_bytes()),
    ];
    entries.extend(parts.iter().cloned());
    SourcePackage::from_entries(entries.into_iter().map(|(n, d)| (n.to_string(), d)))
}

fn rel(id: &str, target: &str) -> String {
    format!(r#"<Relationship Id="{id}" Type="{R}/font" Target="{target}"/>"#)
}

#[test]
fn a_font_of_the_file_is_read_with_its_first_bytes_put_right() {
    let mixed = mixed_with_key(FONT, EMBEDDED_FONT_KEY);
    assert_ne!(mixed[..32], FONT[..32]);
    assert_eq!(mixed[32..], FONT[32..]);
    let rows = format!(
        r#"<w:font w:name="House &amp; Co"><w:altName w:val="House, Maison"/><w:embedRegular r:id="rId1" w:fontKey="{EMBEDDED_FONT_KEY}"/><w:embedBoldItalic r:id="rId2"/></w:font><w:font w:name="Maison"/>"#
    );
    let rels = rel("rId1", "fonts/font1.odttf") + &rel("rId2", "/word/fonts/font2.ttf");
    let read = embedded_fonts(&package(
        &rows,
        &rels,
        &[
            ("word/fonts/font1.odttf", mixed),
            ("word/fonts/font2.ttf", FONT.to_vec()),
        ],
    ));
    assert!(read.left_out.is_empty());
    let font = |bold, italic| EmbeddedFont {
        /* "Maison" is another font of the table. */
        names: vec!["House & Co".into(), "House".into()],
        bold,
        italic,
        data: FONT.to_vec(),
    };
    assert_eq!(read.fonts, [font(false, false), font(true, true)]);
}

#[test]
fn the_key_is_mixed_in_from_its_last_pair_of_digits_on() {
    /* ECMA-376 Part 1, 17.8.1: the GUID's bytes in reverse order, over the
    bytes 0 to 15 and again over 16 to 31. */
    let key = key_bytes("{00112233-4455-6677-8899-AABBCCDDEEFF}").expect("a key");
    assert_eq!(key[0], 0xff);
    assert_eq!(key[15], 0x00);
    let zeros = mixed_with_key(&[0; 40], "{00112233-4455-6677-8899-AABBCCDDEEFF}");
    assert_eq!(zeros[..16], key);
    assert_eq!(zeros[16..32], key);
    assert_eq!(zeros[32..], [0; 8]);
    assert_eq!(key_bytes("{short}"), None);
    assert_eq!(key_bytes("{0011223344556677889\u{e9}AABBCCDDEEFF}"), None);
}

#[test]
fn what_is_not_there_or_too_much_is_left_out_by_name() {
    let one = |id: &str, name: &str| {
        format!(r#"<w:font w:name="{name}"><w:embedRegular r:id="{id}"/></w:font>"#)
    };
    let rows = one("rId1", "Gone") + &one("rId2", "Elsewhere") + &one("rId3", "Outside");
    let rels = rel("rId1", "fonts/none.odttf")
        + r#"<Relationship Id="rId2" Type="x" Target="http://example.com/a.ttf" TargetMode="External"/>"#
        + &rel("rId3", "../../../etc/font.ttf");
    let read = embedded_fonts(&package(&rows, &rels, &[]));
    assert!(read.fonts.is_empty());
    assert_eq!(read.left_out, ["Gone", "Elsewhere", "Outside"]);

    /* One large file named a hundred times: every use counts. */
    let rows: String = (0..100).map(|i| one("rId1", &format!("F{i}"))).collect();
    let big = vec![0u8; 20 * 1024 * 1024];
    let read = embedded_fonts(&package(
        &rows,
        &rel("rId1", "fonts/a.ttf"),
        &[("word/fonts/a.ttf", big)],
    ));
    assert_eq!((read.fonts.len(), read.left_out.len()), (3, 97));
    let read = embedded_fonts(&package(
        &rows,
        &rel("rId1", "fonts/a.ttf"),
        &[("word/fonts/a.ttf", vec![1; 10])],
    ));
    assert_eq!(read.fonts.len(), MAX_EMBEDDED_FONTS);
}

/// Issue #1395 — each file carries all names of its font, and every row was
/// compared with all before it.
#[test]
fn a_table_without_end_is_read_so_far() {
    let others: String = (0..100).map(|i| format!(", O{i}")).collect();
    let long = "x".repeat(MAX_NAME_CHARS + 1);
    let file = r#"<w:embedRegular r:id="rId1"/>"#;
    let row = format!(
        r#"<w:font w:name="A{long}"><w:altName w:val="{long}{others}"/><w:altName w:val="More"/>{file}{file}</w:font>"#
    );
    let (rels, parts) = (
        rel("rId1", "fonts/a.ttf"),
        [("word/fonts/a.ttf", vec![1; 10])],
    );
    let read = embedded_fonts(&package(&row, &rels, &parts));
    let [font] = &read.fonts[..] else {
        panic!("one file for a place: {}", read.fonts.len());
    };
    assert_eq!(font.names[0].len(), MAX_NAME_CHARS);
    assert_eq!(font.names[1..3], ["O0", "O1"]);
    assert_eq!(font.names.len(), 1 + MAX_OTHER_NAMES);

    let rows: String = (0..2 * MAX_LISTED_FONTS)
        .map(|i| format!(r#"<w:font w:name="F{i}">{file}</w:font>"#))
        .collect();
    let read = embedded_fonts(&package(&rows, "", &[]));
    assert_eq!(read.listed.len(), MAX_LISTED_FONTS);
    let names: Vec<_> = read.listed.into_iter().map(|font| font.name).collect();
    assert_eq!(read.left_out, names, "each is told of, once");
}

#[test]
fn a_document_without_fonts_and_a_damaged_table_bring_none() {
    let none = |listed: &[&str]| EmbeddedFonts {
        listed: listed.iter().map(|name| listed_font(name)).collect(),
        ..EmbeddedFonts::default()
    };
    assert_eq!(embedded_fonts(&SourcePackage::default()), none(&[]));
    let table = r#"<w:font w:name="Arial"><w:charset w:val="00"/></w:font>"#;
    assert_eq!(embedded_fonts(&package(table, "", &[])), none(&["Arial"]));
    let mut broken = package(table, "", &[]);
    broken.entries[0].data = b"<w:fonts><w:font w:name='A'><w:embedRegular r:id="
        .to_vec()
        .into();
    assert_eq!(embedded_fonts(&broken), none(&["A"]));
}

fn listed_font(name: &str) -> ListedFont {
    ListedFont {
        name: name.to_string(),
        ..ListedFont::default()
    }
}

/// Issue #1288 — what a row says of its font decides what stands in for it: a
/// list of other names is none to Word, and a value nobody can read is not
/// said.
#[test]
fn a_row_says_what_may_stand_in_for_its_font() {
    let rows = r#"<w:font w:name="A"><w:altName w:val=" Arial "/><w:charset w:val="B2"/><w:family w:val="roman"/></w:font>
        <w:font w:name="B"><w:altName w:val="Arial, Georgia"/><w:charset w:val="nonsense"/><w:family w:val="swiss"/></w:font>
        <w:font w:name="C"/>"#;
    let read = embedded_fonts(&package(rows, "", &[]));
    let a = ListedFont {
        other_name: Some("Arial".into()),
        charset: 0xB2,
        roman: true,
        ..listed_font("A")
    };
    assert_eq!(read.listed, [a, listed_font("B"), listed_font("C")]);
}

#[test]
fn a_copied_part_of_the_document_names_no_font_file() {
    let table = br#"<w:fonts><w:font w:name="A"><w:embedRegular r:id="rId1"/><w:sig/><w:embedBold r:id="rId2"></w:embedBold></w:font></w:fonts>"#;
    let text = String::from_utf8(without_font_files(table)).expect("text");
    assert_eq!(
        text,
        r#"<w:fonts><w:font w:name="A"><w:sig/></w:font></w:fonts>"#
    );
}

#[test]
fn the_font_of_an_opened_file_is_there_and_saved_byte_for_byte() {
    let file = embedded_font_docx("House", FONT, "Letters of the house");
    let archive = crate::read_docx(&file).expect("opens");
    let package = archive.document.source_package.as_deref().expect("kept");
    let read = embedded_fonts(package);
    assert_eq!(read.fonts.len(), 1);
    assert_eq!(read.fonts[0].names, ["House"]);
    assert_eq!(read.fonts[0].data, FONT);
    let saved = crate::save_docx(&archive.document).expect("saves");
    let again = crate::read_docx(&saved).expect("opens again");
    let part = |a: &crate::DocxArchive| {
        let package = a.document.source_package.clone().expect("kept");
        let entry = package.entries.iter().find(|e| e.name.ends_with(".odttf"));
        entry.map(|e| e.data.clone())
    };
    assert!(part(&archive).is_some());
    assert_eq!(part(&archive), part(&again));
}
