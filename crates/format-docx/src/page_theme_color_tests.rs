//! Issue #938 — a page colour that is a colour of the theme: the theme of the
//! document decides what it looks like, and the file keeps saying so.

use crate::reader::read_docx;
use crate::test_fixtures::{
    docx_with_body, theme_settings_xml, with_theme_parts, word_default_theme_xml,
};
use crate::writer::save_docx;
use engine::{DocumentTree, ThemeColorRef};

const REFERENCE: &str =
    "<w:background w:color=\"D9E2F3\" w:themeColor=\"accent1\" w:themeTint=\"33\"/>";

/// A document with `background` in front of its body, under a theme whose
/// first accent is `accent`.
fn letter(background: &str, accent: Option<&str>) -> Vec<u8> {
    let docx = docx_with_body("<w:p><w:r><w:t>Text</w:t></w:r></w:p>");
    let document = document(&docx).replace("<w:body>", &format!("{background}<w:body>"));
    let settings = theme_settings_xml().replace("<w:zoom", "<w:displayBackgroundShape/><w:zoom");
    let theme = word_default_theme_xml().replace("4472C4", accent.unwrap_or("4472C4"));
    let docx = with_theme_parts(&docx, &theme, Some(&settings));
    with_part(&docx, "word/document.xml", &document)
}

fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut entry = zip.by_name(name).expect("part");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut entry, &mut out).expect("utf-8");
    out
}

fn document(docx: &[u8]) -> String {
    part(docx, "word/document.xml")
}

fn with_part(docx: &[u8], name: &str, text: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for entry in names {
        let options = zip::write::SimpleFileOptions::default();
        out.start_file(entry.as_str(), options).expect("entry");
        let mut bytes = Vec::new();
        let mut source = zip.by_name(&entry).expect("part");
        std::io::Read::read_to_end(&mut source, &mut bytes).expect("bytes");
        let bytes = if entry == name {
            text.as_bytes()
        } else {
            &bytes
        };
        std::io::Write::write_all(&mut out, bytes).expect("write");
    }
    out.finish().expect("package").into_inner()
}

fn open(docx: &[u8]) -> DocumentTree {
    read_docx(docx).expect("read").document
}

fn saved(doc: &DocumentTree) -> String {
    document(&save_docx(doc).expect("save"))
}

fn accent(tint: Option<&str>) -> Option<ThemeColorRef> {
    Some(ThemeColorRef {
        color: "accent1".into(),
        tint: tint.map(str::to_owned),
        shade: None,
    })
}

#[test]
fn the_theme_decides_the_colour() {
    let doc = open(&letter(REFERENCE, None));
    assert_eq!(doc.settings.shown_page_color(), Some([0xD9, 0xE2, 0xF3]));
    assert_eq!(doc.settings.page_color_theme, accent(Some("33")));
    /* The value beside the reference is of an older theme. */
    let teal = letter(REFERENCE, Some("0B7A75"));
    let doc = open(&teal);
    let shown = doc.settings.shown_page_color().expect("a colour");
    assert_ne!(shown, [0xD9, 0xE2, 0xF3]);
    let [r, g, b] = shown;
    assert!(g > r && b > r, "a light teal: {shown:02X?}");
    /* Opened and saved, it is the same file. */
    assert_eq!(saved(&doc), document(&teal));
    /* A theme colour nobody knows shows the value. */
    let odd = letter(&REFERENCE.replace("accent1", "accent9"), None);
    let doc = open(&odd);
    assert_eq!(doc.settings.shown_page_color(), Some([0xD9, 0xE2, 0xF3]));
    assert_eq!(saved(&doc), document(&odd));
}

#[test]
fn another_colour_replaces_the_reference() {
    let source = letter(REFERENCE, None);
    let doc = open(&source);
    let plain = doc.try_set_page_color(Some([1, 2, 3]), None).expect("new");
    assert_eq!(plain.settings.page_color_theme, None);
    let element = "<w:background w:color=\"010203\"/>";
    assert_eq!(saved(&plain), document(&source).replace(REFERENCE, element));
    /* The same place of the palette again changes nothing. */
    let shown = doc.settings.shown_page_color();
    assert!(doc.try_set_page_color(shown, accent(Some("33"))).is_none());
    /* A plain colour that looks like one of the theme becomes the theme's. */
    let source = letter("<w:background w:color=\"4472C4\"/>", None);
    let doc = open(&source);
    assert_eq!(doc.settings.page_color_theme, None);
    let blue = Some([0x44, 0x72, 0xC4]);
    let themed = doc.try_set_page_color(blue, accent(None)).expect("new");
    assert_eq!(
        saved(&themed),
        document(&source).replace(
            "w:color=\"4472C4\"/>",
            "w:color=\"4472C4\" w:themeColor=\"accent1\"/>"
        )
    );
    let none = themed.try_set_page_color(None, None).expect("none");
    assert_eq!(none.settings.page_color_theme, None);
    assert!(!saved(&none).contains("w:background"));
}
