//! Issues #826 / #816 / #818 / #819 / #815 — a document on Word's default
//! template (8 pt after) whose paragraphs differ in how their space and
//! their indents come about: a heading with its own space before, "List
//! Paragraph" items (`<w:contextualSpacing/>`), web paragraphs (automatic
//! gaps), a style that indents with paragraphs that take the indent back or
//! add a first line, a two-paragraph header. Hand-written OOXML in Word's
//! own shape (A4, 1-inch margins); the source of `tools/roundtrip`'s
//! `paragraph_spacing.docx`, the format-docx pins and the
//! `paragraph-spacing.spec.ts` e2e.

use super::{W_NS, rels, zip_entries};

/// The body paragraphs, in order (the last one sits in a one-cell table):
///
/// - 0: `Normal`, 8 pt after (the template's);
/// - 1: `Heading1`, 18 pt before, 4 pt after;
/// - 2, 3, 4: `ListParagraph` bullets of the paragraph's own `<w:numPr>`,
///   the third at the second level (text at 1 in);
/// - 5: `ListParagraph` with `<w:contextualSpacing w:val="0"/>`;
/// - 6, 7: `NormalWeb`, automatic gaps;
/// - 8: `NormalWeb` with the automatic gap below switched off (6 pt);
/// - 9: `Indented`, 0.5 in + a 0.25 in first line;
/// - 10: `Indented` with `<w:ind w:left="0"/>`;
/// - 11: `Indented` with `<w:ind w:firstLine="0"/>`;
/// - 12: `NormalWeb` in a cell: no gap at the cell's edges.
pub const PARAGRAPH_SPACING_TEXTS: [&str; 13] = [
    "Body text",
    "Heading",
    "Item one",
    "Item two",
    "Nested item",
    "Item apart",
    "Web one",
    "Web two",
    "Web three",
    "Indented",
    "Flush",
    "No first line",
    "Web cell",
];

/// `word/styles.xml`.
pub const PARAGRAPH_SPACING_STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"24\"/></w:rPr></w:rPrDefault>",
    "<w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>",
    "<w:pPr><w:spacing w:before=\"360\" w:after=\"80\"/><w:outlineLvl w:val=\"0\"/></w:pPr></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/>",
    "<w:pPr><w:ind w:left=\"720\"/><w:contextualSpacing/></w:pPr></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"NormalWeb\"><w:name w:val=\"Normal (Web)\"/><w:basedOn w:val=\"Normal\"/>",
    "<w:pPr><w:spacing w:before=\"100\" w:beforeAutospacing=\"1\" w:after=\"100\" w:afterAutospacing=\"1\"/></w:pPr></w:style>",
    "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Indented\"><w:name w:val=\"Indented\"/><w:basedOn w:val=\"Normal\"/>",
    "<w:pPr><w:ind w:left=\"720\" w:firstLine=\"360\"/></w:pPr></w:style>",
    "</w:styles>",
);

/// The body, one element per paragraph (and the table).
pub const PARAGRAPH_SPACING_BODY: &str = concat!(
    "<w:p><w:r><w:t>Body text</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Heading</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t>Item one</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t>Item two</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:numPr><w:ilvl w:val=\"1\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t>Nested item</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:contextualSpacing w:val=\"0\"/></w:pPr><w:r><w:t>Item apart</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"NormalWeb\"/></w:pPr><w:r><w:t>Web one</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"NormalWeb\"/></w:pPr><w:r><w:t>Web two</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"NormalWeb\"/><w:spacing w:after=\"120\" w:afterAutospacing=\"0\"/></w:pPr><w:r><w:t>Web three</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"Indented\"/></w:pPr><w:r><w:t>Indented</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"Indented\"/><w:ind w:left=\"0\"/></w:pPr><w:r><w:t>Flush</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:pStyle w:val=\"Indented\"/><w:ind w:firstLine=\"0\"/></w:pPr><w:r><w:t>No first line</w:t></w:r></w:p>",
    "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid>",
    "<w:tr><w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>",
    "<w:p><w:pPr><w:pStyle w:val=\"NormalWeb\"/></w:pPr><w:r><w:t>Web cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>",
);

/// `word/numbering.xml`: `numId` 1, a bullet per level, text at 0.5 in per
/// level with a 0.25 in hanging marker.
const NUMBERING_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{2022}\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{2022}\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"1440\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>",
);

/// The package: [`PARAGRAPH_SPACING_BODY`] under an A4 section with a
/// header of two spaced paragraphs.
pub fn paragraph_spacing_docx() -> Vec<u8> {
    const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\"><w:body>{PARAGRAPH_SPACING_BODY}\
         <w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId3\"/>\
         <w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let header = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:hdr xmlns:w=\"{W_NS}\"><w:p><w:pPr><w:spacing w:after=\"240\"/></w:pPr>\
         <w:r><w:t>Header one</w:t></w:r></w:p>\
         <w:p><w:pPr><w:spacing w:before=\"120\" w:after=\"0\"/></w:pPr>\
         <w:r><w:t>Header two</w:t></w:r></w:p></w:hdr>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let rel = |id, ty: &str, target| (id, format!("{R_NS}/{ty}"), target);
    let rows = [
        rel("rId1", "styles", "styles.xml"),
        rel("rId2", "numbering", "numbering.xml"),
        rel("rId3", "header", "header1.xml"),
    ];
    let rows: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|(id, ty, target)| (*id, ty.as_str(), *target))
        .collect();
    let doc_rels = rels(&rows);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", PARAGRAPH_SPACING_STYLES_XML.as_bytes()),
        ("word/numbering.xml", NUMBERING_XML.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
    ])
}
