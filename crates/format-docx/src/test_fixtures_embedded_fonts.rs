//! Issue #1306 — documents that bring their fonts along.

use super::{ns_decls, rels, zip_entries};

/// The key the font files of these documents are mixed with.
pub const EMBEDDED_FONT_KEY: &str = "{1DFC96A9-B7F4-4C32-92A5-1A5B5D1B2A0E}";

const FONT_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/font";
const FONT_TABLE_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable";

/// `font` as Word stores it (ECMA-376 Part 1, 17.8.1), written on its own:
/// byte `i` of the first 32 with the digits of byte `15 - i % 16` of the key.
pub fn mixed_with_key(font: &[u8], key: &str) -> Vec<u8> {
    let digits: String = key.chars().filter(char::is_ascii_hexdigit).collect();
    let pair = |i: usize| u8::from_str_radix(&digits[2 * i..2 * i + 2], 16).expect("a digit");
    let mut out = font.to_vec();
    for (i, byte) in out.iter_mut().take(32).enumerate() {
        *byte ^= pair(15 - i % 16);
    }
    out
}

/// A document with this body and these font files: `(family, element, file)`,
/// the element one of `embedRegular`, `embedBold`, `embedItalic`,
/// `embedBoldItalic`.
pub fn embedded_fonts_docx(files: &[(&str, &str, &[u8])], body: &str) -> Vec<u8> {
    let ns = ns_decls();
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let document = format!(
        "{head}<w:document {ns}><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let mut rows = String::new();
    let mut families: Vec<&str> = files.iter().map(|(family, ..)| *family).collect();
    families.dedup();
    let mut font_rels: Vec<(String, String)> = Vec::new();
    for family in families {
        rows.push_str(&format!("<w:font w:name=\"{family}\">"));
        for (_, element, _) in files.iter().filter(|(f, ..)| *f == family) {
            let n = font_rels.len() + 1;
            rows.push_str(&format!(
                "<w:{element} r:id=\"rId{n}\" w:fontKey=\"{EMBEDDED_FONT_KEY}\"/>"
            ));
            font_rels.push((format!("rId{n}"), format!("fonts/font{n}.odttf")));
        }
        rows.push_str("</w:font>");
    }
    let table = format!("{head}<w:fonts {ns}>{rows}</w:fonts>");
    let table_rels: Vec<(&str, &str, &str)> = font_rels
        .iter()
        .map(|(id, target)| (id.as_str(), FONT_REL, target.as_str()))
        .collect();
    let content_types = format!(
        "{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Default Extension=\"odttf\" ContentType=\"application/vnd.openxmlformats-officedocument.obfuscatedFont\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         <Override PartName=\"/word/fontTable.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml\"/>\
         </Types>"
    );
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[("rId1", FONT_TABLE_REL, "fontTable.xml")]);
    let table_rels = rels(&table_rels);
    let mixed: Vec<(String, Vec<u8>)> = files
        .iter()
        .zip(&font_rels)
        .map(|((_, _, file), (_, target))| {
            let data = mixed_with_key(file, EMBEDDED_FONT_KEY);
            (format!("word/{target}"), data)
        })
        .collect();
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/fontTable.xml", table.as_bytes()),
        ("word/_rels/fontTable.xml.rels", table_rels.as_bytes()),
    ];
    entries.extend(mixed.iter().map(|(name, data)| (name.as_str(), &data[..])));
    zip_entries(entries)
}

/// One paragraph of `text` in the font `family`, for all scripts.
pub fn paragraph_in_font(family: &str, text: &str) -> String {
    format!(
        "<w:p><w:r><w:rPr><w:rFonts w:ascii=\"{family}\" w:hAnsi=\"{family}\" \
         w:cs=\"{family}\"/></w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>"
    )
}

/// A document of one line of `text` in the font `family`, which it brings.
pub fn embedded_font_docx(family: &str, font: &[u8], text: &str) -> Vec<u8> {
    embedded_fonts_docx(
        &[(family, "embedRegular", font)],
        &paragraph_in_font(family, text),
    )
}
