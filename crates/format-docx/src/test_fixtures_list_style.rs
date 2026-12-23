//! Issues #630 / #451 / #432 — a document whose paragraph STYLES bind
//! lists (`Heading1` numbers its paragraphs through `numId` 1, `ListBullet`
//! bullets them through `numId` 2), a paragraph whose OWN `<w:numPr>`
//! carries a tracked numbering change (`<w:ins>`) and the legacy
//! `<w:numberingChange>`, and a style that draws a paragraph border
//! (`Boxed`: a top edge). Hand-written OOXML in Word's own shape (A4,
//! 1-inch margins); the source of `tools/roundtrip`'s
//! `list_style_numbering.docx`, the format-docx / engine-wasm pins and the
//! `list-style-borders.spec.ts` e2e.

use super::{W_NS, rels, zip_entries};

/// The paragraphs, in order (the manifest asserts them):
///
/// 0. unstyled body text — no list;
/// 1. `Heading1` — "1." through the style's `<w:numPr>` alone;
/// 2. a direct `<w:numPr>` (bullet list `numId` 2) holding a tracked
///    numbering change and a `<w:numberingChange>`;
/// 3. `ListBullet` — "•" through the style alone;
/// 4. unstyled body text — no list;
/// 5. `Boxed` — a top border through the style alone.
pub const LIST_STYLE_TEXTS: [&str; 6] = [
    "Introduction",
    "Chapter one",
    "Tracked bullet",
    "Styled bullet",
    "Plain body text",
    "Boxed paragraph",
];

/// `word/numbering.xml`: `numId` 1 = decimal `%1.` (text at 0.5 in, the
/// number hanging from the margin), `numId` 2 = a bullet (text at 0.5 in,
/// the bullet hanging 0.25 in).
pub const LIST_STYLE_NUMBERING_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"singleLevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"720\"/></w:pPr></w:lvl>",
    "</w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{2022}\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"o\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"1440\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "</w:abstractNum>",
    "<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>",
    "<w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num>",
    "</w:numbering>",
);

/// `word/styles.xml`: docDefaults (Liberation Sans 11 pt, 8 pt after),
/// `Normal` (default, empty), `Heading1` (numbered through `numId` 1,
/// bold 16 pt, `next` = `Normal`), `ListBullet` (bulleted through `numId`
/// 2) and `Boxed` (a single 1/2 pt top border).
pub const LIST_STYLE_STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:docDefaults><w:rPrDefault><w:rPr>",
    "<w:rFonts w:ascii=\"Liberation Sans\" w:hAnsi=\"Liberation Sans\" w:cs=\"Amiri\"/>",
    "<w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault>",
    "<w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>",
    "</w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/>",
    "<w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:uiPriority w:val=\"9\"/><w:qFormat/>",
    "<w:pPr><w:keepNext/><w:numPr><w:numId w:val=\"1\"/></w:numPr><w:spacing w:before=\"240\" w:after=\"120\"/>",
    "<w:outlineLvl w:val=\"0\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/></w:rPr></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"ListBullet\"><w:name w:val=\"List Bullet\"/>",
    "<w:basedOn w:val=\"Normal\"/><w:uiPriority w:val=\"99\"/><w:unhideWhenUsed/>",
    "<w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr><w:contextualSpacing/></w:pPr></w:style>",
    "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Boxed\"><w:name w:val=\"Boxed\"/>",
    "<w:basedOn w:val=\"Normal\"/><w:pPr><w:pBdr><w:top w:val=\"single\" w:sz=\"4\" w:space=\"1\" w:color=\"auto\"/></w:pBdr></w:pPr></w:style>",
    "</w:styles>",
);

/// The `<w:body>` blocks of [`list_style_numbering_docx`], in the writer's
/// own regeneration shape.
pub const LIST_STYLE_BODY: &str = concat!(
    "<w:p><w:r><w:t xml:space=\"preserve\">Introduction</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Chapter one</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/>",
    "<w:numberingChange w:id=\"8\" w:author=\"Reviewer\" w:date=\"2026-01-01T00:00:00Z\" w:original=\"\"/>",
    "<w:ins w:id=\"9\" w:author=\"Reviewer\" w:date=\"2026-01-01T00:00:00Z\"/></w:numPr></w:pPr>",
    "<w:r><w:t xml:space=\"preserve\">Tracked bullet</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"ListBullet\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Styled bullet</w:t></w:r></w:p>",
    "<w:p><w:r><w:t xml:space=\"preserve\">Plain body text</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"Boxed\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Boxed paragraph</w:t></w:r></w:p>",
);

/// The package: [`LIST_STYLE_BODY`] under an A4 section, with
/// [`LIST_STYLE_STYLES_XML`] and [`LIST_STYLE_NUMBERING_XML`].
pub fn list_style_numbering_docx() -> Vec<u8> {
    list_package(
        LIST_STYLE_BODY,
        LIST_STYLE_STYLES_XML,
        LIST_STYLE_NUMBERING_XML,
    )
}

/// Issue #651 — the body of [`list_level_docx`]: `ListBullet`, `ListBullet`
/// moved to level 1 by a `<w:numPr>` that holds only `<w:ilvl>`, the same
/// level through a style that holds only it (`ListBullet2`, based on
/// `ListBullet`), that style moved back to level 0, and a level with no list
/// anywhere below it.
pub const LIST_LEVEL_BODY: &str = concat!(
    "<w:p><w:pPr><w:pStyle w:val=\"ListBullet\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Top</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"ListBullet\"/><w:numPr><w:ilvl w:val=\"1\"/></w:numPr></w:pPr>",
    "<w:r><w:t xml:space=\"preserve\">Level by the paragraph</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"ListBullet2\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Level by the style</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"ListBullet2\"/><w:numPr><w:ilvl w:val=\"0\"/></w:numPr></w:pPr>",
    "<w:r><w:t xml:space=\"preserve\">Back to the top</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t xml:space=\"preserve\">No list</w:t></w:r></w:p>",
);

/// The style [`list_level_docx`] adds to [`LIST_STYLE_STYLES_XML`].
pub const LIST_LEVEL_STYLE: &str = concat!(
    "<w:style w:type=\"paragraph\" w:styleId=\"ListBullet2\"><w:name w:val=\"List Bullet 2\"/>",
    "<w:basedOn w:val=\"ListBullet\"/><w:uiPriority w:val=\"99\"/>",
    "<w:pPr><w:numPr><w:ilvl w:val=\"1\"/></w:numPr></w:pPr></w:style>",
);

/// Issue #651 — [`LIST_LEVEL_BODY`] over the lists of
/// [`list_style_numbering_docx`]: `<w:numPr>`s that spell a level alone.
pub fn list_level_docx() -> Vec<u8> {
    let styles =
        LIST_STYLE_STYLES_XML.replacen("</w:styles>", &format!("{LIST_LEVEL_STYLE}</w:styles>"), 1);
    list_package(LIST_LEVEL_BODY, &styles, LIST_STYLE_NUMBERING_XML)
}

/// A package of `body` (`<w:body>` blocks, an A4 section behind them) with
/// these styles and numbering parts.
pub(super) fn list_package(body: &str, styles: &str, numbering: &str) -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:document xmlns:w=\"{W_NS}\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[
        (
            "rId1",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
            "styles.xml",
        ),
        (
            "rId2",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering",
            "numbering.xml",
        ),
    ]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/numbering.xml", numbering.as_bytes()),
    ])
}
