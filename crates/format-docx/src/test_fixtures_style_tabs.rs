//! Issue #1073 — a page whose tab stops are in its styles: Word's "Header"
//! (centre and right), a "TOC 1" with dots, a style that takes a stop of the
//! one it is based on away. Hand-written OOXML in Word's own shape (our own
//! XML, no part copied from a Word package).

use super::{HEADER_REL, W_NS, rels, zip_entries};

/// The stops of the "Header" style: centre and right, on a Letter page.
pub const HEADER_STOP_TWIPS: [i32; 2] = [4680, 9360];

/// The text of its header part.
pub const HEADER_TABS_TEXT: &str = "left\tmiddle\tright";

/// The body paragraphs of [`style_tab_stops_docx`]: style, own `<w:pPr>`
/// children behind the style's name, text.
pub const STYLE_TABS: [(&str, &str, &str); 7] = [
    ("Header", "", HEADER_TABS_TEXT),
    (
        "Header",
        "<w:tabs><w:tab w:val=\"left\" w:pos=\"1000\"/>\
         <w:tab w:val=\"clear\" w:pos=\"4680\"/></w:tabs>",
        "a\tb\tc",
    ),
    ("HeaderNarrow", "", "a\tb\tc"),
    ("Header", "<w:bidi/>", "أ\tب\tت"),
    ("TOC1", "", "Chapter\t1"),
    /* Stops of its own, one repeating the style's. */
    (
        "Header",
        "<w:tabs><w:tab w:val=\"right\" w:pos=\"9360\"/></w:tabs>",
        "a\tb\tc",
    ),
    ("Normal", "", "plain"),
];

/// The styles of [`style_tab_stops_docx`], for a page of one's own.
pub const STYLE_TABS_STYLES: &str = "<w:docDefaults><w:rPrDefault><w:rPr>\
<w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/><w:sz w:val=\"22\"/>\
<w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault></w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/>\
<w:qFormat/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Header\"><w:name w:val=\"header\"/>\
<w:basedOn w:val=\"Normal\"/><w:uiPriority w:val=\"99\"/><w:unhideWhenUsed/><w:pPr><w:tabs>\
<w:tab w:val=\"center\" w:pos=\"4680\"/><w:tab w:val=\"right\" w:pos=\"9360\"/></w:tabs></w:pPr>\
</w:style>\
<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"HeaderNarrow\">\
<w:name w:val=\"Header Narrow\"/><w:basedOn w:val=\"Header\"/><w:pPr><w:tabs>\
<w:tab w:val=\"right\" w:pos=\"8000\"/><w:tab w:val=\"clear\" w:pos=\"9360\"/></w:tabs></w:pPr>\
</w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"TOC1\"><w:name w:val=\"toc 1\"/>\
<w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:pPr><w:tabs>\
<w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"9350\"/></w:tabs></w:pPr></w:style>";

/// [`STYLE_TABS`] under a header, on a Letter page with a text width of 9360
/// twips; then a table whose cell is in the "Header Narrow" style.
pub fn style_tab_stops_docx() -> Vec<u8> {
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let ns = format!(
        "xmlns:w=\"{W_NS}\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\""
    );
    let paragraph = |(style, own, text): (&str, &str, &str)| {
        let runs = text
            .split('\t')
            .map(|piece| format!("<w:t>{piece}</w:t>"))
            .collect::<Vec<_>>()
            .join("<w:tab/>");
        format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/>{own}</w:pPr><w:r>{runs}</w:r></w:p>")
    };
    let body: String = STYLE_TABS.into_iter().map(paragraph).collect();
    let cell = paragraph(("HeaderNarrow", "", "a\tb"));
    let document = format!(
        "{xml}<w:document {ns}><w:body>{body}\
         <w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"9000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
         <w:tcW w:w=\"9000\" w:type=\"dxa\"/></w:tcPr>{cell}</w:tc></w:tr></w:tbl><w:p/>\
         <w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId7\"/>\
         <w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let header = paragraph(("Header", "", HEADER_TABS_TEXT));
    let header = format!("{xml}<w:hdr {ns}>{header}</w:hdr>");
    let styles = format!("{xml}<w:styles xmlns:w=\"{W_NS}\">{STYLE_TABS_STYLES}</w:styles>");
    let part = |name: &str, kind: &str| {
        format!(
            "<Override PartName=\"/word/{name}.xml\" ContentType=\"application/vnd.openxmlformats-\
             officedocument.wordprocessingml.{kind}+xml\"/>"
        )
    };
    let content_types = format!(
        "{xml}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>{}{}{}</Types>",
        part("document", "document.main"),
        part("styles", "styles"),
        part("header1", "header"),
    );
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let dot_rels = rels(&[(
        "rId1",
        &format!("{office}/officeDocument"),
        "word/document.xml",
    )]);
    let doc_rels = rels(&[
        ("rId1", &format!("{office}/styles"), "styles.xml"),
        ("rId7", HEADER_REL, "header1.xml"),
    ]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ])
}
