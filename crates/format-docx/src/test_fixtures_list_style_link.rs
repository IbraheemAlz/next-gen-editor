//! Issue #887 — lists made with Word's "Define New List Style", in the shape
//! Word writes: the numbering style `ArticleSection`, its num (`numId` 1) over
//! the definition that holds the levels (`<w:styleLink>`), and the lists in
//! that style (`numId` 2 and 3) over one that only refers to it
//! (`<w:numStyleLink>`). The source of `tools/roundtrip`'s step 261.

use super::list_package;

/// `(numId, level, marker)` of every paragraph of [`list_style_link_docx`].
/// Whether the lists in the style count with the style's own is not measured.
pub const LIST_STYLE_LINK_ITEMS: [(u32, u8, Option<&str>); 10] = [
    (2, 0, Some("Article I.")),
    (2, 1, Some("Section 1.01")),
    (2, 1, Some("Section 1.02")),
    (2, 0, Some("Article II.")),
    (1, 0, Some("Article I.")),
    /* `<w:startOverride>` 5 on its first level. */
    (3, 0, Some("Article V.")),
    (3, 1, Some("Section 5.01")),
    /* A style the document lacks, and a style whose list refers to it. */
    (4, 0, None),
    (5, 0, None),
    /* An ordinary list. */
    (6, 0, Some("1.")),
];

/// `word/numbering.xml` of [`list_style_link_docx`].
pub const LIST_STYLE_LINK_NUMBERING_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:abstractNum w:abstractNumId=\"0\"><w:nsid w:val=\"1D2B60C1\"/><w:multiLevelType w:val=\"multilevel\"/>",
    "<w:tmpl w:val=\"04090023\"/><w:styleLink w:val=\"ArticleSection\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"upperRoman\"/><w:pStyle w:val=\"Heading1\"/>",
    "<w:lvlText w:val=\"Article %1.\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"0\" w:firstLine=\"0\"/></w:pPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimalZero\"/><w:isLgl/>",
    "<w:lvlText w:val=\"Section %1.%2\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"0\" w:firstLine=\"0\"/></w:pPr>",
    "<w:rPr><w:b/><w:color w:val=\"C00000\"/></w:rPr></w:lvl>",
    "</w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"1\"><w:nsid w:val=\"2A7D13E4\"/><w:multiLevelType w:val=\"multilevel\"/>",
    "<w:tmpl w:val=\"04090023\"/><w:numStyleLink w:val=\"ArticleSection\"/></w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"2\"><w:nsid w:val=\"3C1F5A06\"/><w:multiLevelType w:val=\"multilevel\"/>",
    "<w:tmpl w:val=\"04090023\"/><w:numStyleLink w:val=\"Gone\"/></w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"3\"><w:nsid w:val=\"4E8B7C18\"/><w:multiLevelType w:val=\"multilevel\"/>",
    "<w:tmpl w:val=\"04090023\"/><w:numStyleLink w:val=\"Round\"/></w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"4\"><w:nsid w:val=\"5F0A9D2A\"/><w:multiLevelType w:val=\"hybridMultilevel\"/>",
    "<w:tmpl w:val=\"0409000F\"/><w:lvl w:ilvl=\"0\" w:tplc=\"0409000F\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/>",
    "<w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>",
    "<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>",
    "<w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num>",
    "<w:num w:numId=\"3\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"5\"/></w:lvlOverride></w:num>",
    "<w:num w:numId=\"4\"><w:abstractNumId w:val=\"2\"/></w:num>",
    "<w:num w:numId=\"5\"><w:abstractNumId w:val=\"3\"/></w:num>",
    "<w:num w:numId=\"6\"><w:abstractNumId w:val=\"4\"/></w:num>",
    "</w:numbering>",
);

const STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>",
    "<w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr></w:rPrDefault></w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>",
    "<w:style w:type=\"numbering\" w:default=\"1\" w:styleId=\"NoList\"><w:name w:val=\"No List\"/>",
    "<w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>",
    "<w:style w:type=\"numbering\" w:styleId=\"ArticleSection\"><w:name w:val=\"Outline List 3\"/>",
    "<w:basedOn w:val=\"NoList\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/>",
    "<w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr></w:pPr></w:style>",
    "<w:style w:type=\"numbering\" w:customStyle=\"1\" w:styleId=\"Round\"><w:name w:val=\"Round\"/>",
    "<w:basedOn w:val=\"NoList\"/><w:pPr><w:numPr><w:numId w:val=\"5\"/></w:numPr></w:pPr></w:style>",
    "</w:styles>",
);

/// [`LIST_STYLE_LINK_ITEMS`], a paragraph each ("item 0", "item 1", …).
pub fn list_style_link_docx() -> Vec<u8> {
    let body: String = (0..)
        .zip(LIST_STYLE_LINK_ITEMS)
        .map(|(i, (num_id, ilvl, _))| {
            format!(
                "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"{num_id}\"/></w:numPr></w:pPr>\
                 <w:r><w:t>item {i}</w:t></w:r></w:p>"
            )
        })
        .collect();
    list_package(&body, STYLES_XML, LIST_STYLE_LINK_NUMBERING_XML)
}
