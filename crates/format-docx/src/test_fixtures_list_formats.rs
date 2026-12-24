//! Issue #889 — lists in number formats beyond the decimals, one paragraph
//! each, in a document in English and Arabic: words in the language of the
//! paragraph, the digits of other scripts, and a format of its own as Word
//! writes it (`001, 002, 003, ...` in an `mc:Choice`, the nearest standard
//! format in the `mc:Fallback`). The source of `tools/roundtrip`'s step 262.

use super::list_package;

/// `(numId, the paragraph is Arabic, marker)` of every paragraph of
/// [`list_formats_docx`].
pub const LIST_FORMAT_ITEMS: [(u32, bool, &str); 14] = [
    (1, false, "001."),
    (1, false, "002."),
    (2, false, "First"),
    (2, true, "الثاني"),
    (2, true, "الثالث"),
    (3, true, "واحد)"),
    (3, false, "Two)"),
    (4, true, "१."),
    (5, false, "一、"),
    (5, false, "二、"),
    (6, false, "(壹)"),
    (7, false, "1st"),
    (7, true, "2."),
    (8, false, "α"),
];

/// The levels of the definitions 1 to 8, as `(w:numFmt markup, w:lvlText)`.
const LEVELS: [(&str, &str); 8] = [
    (
        concat!(
            "<mc:AlternateContent><mc:Choice Requires=\"w14\">",
            "<w:numFmt w:val=\"custom\" w:format=\"001, 002, 003, ...\"/></mc:Choice>",
            "<mc:Fallback><w:numFmt w:val=\"decimal\"/></mc:Fallback></mc:AlternateContent>"
        ),
        "%1.",
    ),
    ("<w:numFmt w:val=\"ordinalText\"/>", "%1"),
    ("<w:numFmt w:val=\"cardinalText\"/>", "%1)"),
    ("<w:numFmt w:val=\"hindiNumbers\"/>", "%1."),
    ("<w:numFmt w:val=\"chineseCountingThousand\"/>", "%1、"),
    ("<w:numFmt w:val=\"ideographLegalTraditional\"/>", "(%1)"),
    ("<w:numFmt w:val=\"ordinal\"/>", "%1"),
    (
        concat!(
            "<mc:AlternateContent><mc:Choice Requires=\"w14\">",
            "<w:numFmt w:val=\"custom\" w:format=\"&#x3B1;, &#x3B2;, &#x3B3;, ...\"/></mc:Choice>",
            "<mc:Fallback><w:numFmt w:val=\"decimal\"/></mc:Fallback></mc:AlternateContent>"
        ),
        "%1",
    ),
];

/// `word/numbering.xml` of [`list_formats_docx`].
pub fn list_formats_numbering_xml() -> String {
    let mut xml = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
        "<w:numbering xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" ",
        "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" ",
        "xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" mc:Ignorable=\"w14\">",
    ));
    for (id, (format, text)) in (1..).zip(LEVELS) {
        xml += &format!(
            "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"singleLevel\"/>\
             <w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/>{format}<w:lvlText w:val=\"{text}\"/>\
             <w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"720\"/></w:pPr>\
             </w:lvl></w:abstractNum>"
        );
    }
    for id in 1..=LEVELS.len() {
        xml += &format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{id}\"/></w:num>");
    }
    xml + "</w:numbering>"
}

const STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>",
    "<w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"en-US\" w:eastAsia=\"zh-CN\" w:bidi=\"ar-SA\"/>",
    "</w:rPr></w:rPrDefault></w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>",
    "</w:styles>",
);

/// [`LIST_FORMAT_ITEMS`], a paragraph each ("item 0", "البند 3", …).
pub fn list_formats_docx() -> Vec<u8> {
    let body: String = (0..)
        .zip(LIST_FORMAT_ITEMS)
        .map(|(i, (num, arabic, _))| {
            let list = format!("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{num}\"/></w:numPr>");
            match arabic {
                true => format!(
                    "<w:p><w:pPr>{list}<w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>البند {i}</w:t></w:r></w:p>"
                ),
                false => format!("<w:p><w:pPr>{list}</w:pPr><w:r><w:t>item {i}</w:t></w:r></w:p>"),
            }
        })
        .collect();
    list_package(&body, STYLES_XML, &list_formats_numbering_xml())
}
