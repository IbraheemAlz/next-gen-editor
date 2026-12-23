//! Issue #730 — a document in Word's own symbol-font shape: the stock
//! bullet lists (`lvlText` U+F0B7 in `Symbol`, `o` in `Courier New`, U+F0A7
//! in `Wingdings`, the Wingdings check mark / arrowhead), a run set in
//! Symbol whose text is the private-use code, and a `<w:sym>` in
//! Wingdings. Hand-written OOXML as Word saves it (the numbering levels
//! carry `<w:rPr><w:rFonts w:hint="default">`, the indents are Word's
//! 720 / 360); the source of `tools/roundtrip`'s `symbol_bullets.docx`,
//! the engine-wasm display-list / a11y / clipboard tests and the
//! `symbol-bullets.spec.ts` e2e (which builds the same package in TS).

use super::{W_NS, rels, zip_entries};

/// The list paragraphs of [`symbol_bullets_docx`] (paragraphs 0..=4): the
/// level's marker, in document order, is `•`, `o`, `▪`, `✔`, `➢` once the
/// symbol codes are read through their fonts ([`SYMBOL_BULLET_MARKERS`]).
pub const SYMBOL_BULLET_ITEMS: [&str; 5] = [
    "Symbol bullet item",
    "Courier New o item",
    "Wingdings square item",
    "Wingdings check item",
    "Wingdings arrowhead item",
];

/// What each list paragraph's marker reads as, in the same order — and
/// what is stored: U+F0B7 / `o` / U+F0A7 / U+F0FC / U+F0D8.
pub const SYMBOL_BULLET_MARKERS: [&str; 5] = ["\u{2022}", "o", "\u{25AA}", "\u{2714}", "\u{27A2}"];

/// The private-use codes `numbering.xml` stores for the five levels.
pub const SYMBOL_BULLET_STORED: [&str; 5] = ["\u{F0B7}", "o", "\u{F0A7}", "\u{F0FC}", "\u{F0D8}"];

/// Paragraph 5: a run set in Symbol whose text is the bullet's code, then
/// plain text. Stored U+F0B7; read as `•`.
pub const SYMBOL_RUN_TEXT: &str = "\u{F0B7} after the symbol run";

/// Paragraph 6: a Wingdings `<w:sym w:char="F0A7">` (a U+FFFC anchor in
/// the stored text), then plain text. Read as `▪`.
pub const SYMBOL_SYM_TEXT: &str = "\u{FFFC} after the sym";

const NUMBERING_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/>",
    "<w:lvlText w:val=\"\u{F0B7}\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>",
    "<w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\" w:hint=\"default\"/></w:rPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/>",
    "<w:lvlText w:val=\"o\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"1440\" w:hanging=\"360\"/></w:pPr>",
    "<w:rPr><w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\" w:hint=\"default\"/></w:rPr></w:lvl>",
    "<w:lvl w:ilvl=\"2\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/>",
    "<w:lvlText w:val=\"\u{F0A7}\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"2160\" w:hanging=\"360\"/></w:pPr>",
    "<w:rPr><w:rFonts w:ascii=\"Wingdings\" w:hAnsi=\"Wingdings\" w:hint=\"default\"/></w:rPr></w:lvl>",
    "</w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/>",
    "<w:lvlText w:val=\"\u{F0FC}\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>",
    "<w:rPr><w:rFonts w:ascii=\"Wingdings\" w:hAnsi=\"Wingdings\" w:hint=\"default\"/></w:rPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/>",
    "<w:lvlText w:val=\"\u{F0D8}\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"1440\" w:hanging=\"360\"/></w:pPr>",
    "<w:rPr><w:rFonts w:ascii=\"Wingdings\" w:hAnsi=\"Wingdings\" w:hint=\"default\"/></w:rPr></w:lvl>",
    "</w:abstractNum>",
    "<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>",
    "<w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num>",
    "</w:numbering>"
);

/// `numbering.xml` of [`symbol_bullets_docx`], byte for byte (a test that
/// re-reads the saved package compares against it).
pub fn symbol_bullets_numbering_xml() -> &'static str {
    NUMBERING_XML
}

/// The package: five list paragraphs (the markers above), a Symbol-font
/// run paragraph and a `<w:sym>` paragraph, `numbering.xml` related and
/// declared the way Word writes it. A4, 1 in margins.
pub fn symbol_bullets_docx() -> Vec<u8> {
    let item = |num_id: u8, ilvl: u8, text: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:numPr><w:ilvl w:val=\"{ilvl}\"/>\
             <w:numId w:val=\"{num_id}\"/></w:numPr></w:pPr>\
             <w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let mut body = String::new();
    body.push_str(&item(1, 0, SYMBOL_BULLET_ITEMS[0]));
    body.push_str(&item(1, 1, SYMBOL_BULLET_ITEMS[1]));
    body.push_str(&item(1, 2, SYMBOL_BULLET_ITEMS[2]));
    body.push_str(&item(2, 0, SYMBOL_BULLET_ITEMS[3]));
    body.push_str(&item(2, 1, SYMBOL_BULLET_ITEMS[4]));
    body.push_str(
        "<w:p><w:r><w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\" w:hint=\"default\"/></w:rPr>\
         <w:t>\u{F0B7}</w:t></w:r><w:r><w:t xml:space=\"preserve\"> after the symbol run</w:t></w:r></w:p>",
    );
    body.push_str(
        "<w:p><w:r><w:sym w:font=\"Wingdings\" w:char=\"F0A7\"/></w:r>\
         <w:r><w:t xml:space=\"preserve\"> after the sym</w:t></w:r></w:p>",
    );
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>\
         </w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering",
        "numbering.xml",
    )]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/numbering.xml", NUMBERING_XML.as_bytes()),
    ])
}
