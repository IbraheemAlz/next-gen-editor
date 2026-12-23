//! Issues #758 / #628 — one document with every list and heading shape the
//! accessibility mirror has to describe: a localized heading that is bold
//! through its style only (with one run that turns bold off), a numbered
//! list with a nested level that an unnumbered paragraph interrupts, a
//! restarted list right after it, a right-to-left bullet list, a numbered
//! heading, list items in a table cell, in a header, in a footnote and in a
//! text box, and the text box and footnote anchored INSIDE a list. The
//! source of `tools/roundtrip`'s `lists_and_headings.docx`, the engine-wasm
//! `a11y_semantics_tests` and the e2e `a11y-lists-headings.spec.ts`.

use super::{A_NS, R_NS, W_NS, WP_NS, rels, zip_entries};

/// The top-level paragraphs of [`lists_and_headings_docx`], in order (the
/// table sits after [`LISTS_HEADINGS_TEXTS`]`[10]`; U+FFFC is an anchored
/// text box / a footnote reference).
pub const LISTS_HEADINGS_TEXTS: [&str; 14] = [
    "Safety rules (draft)",
    "Before you start:",
    "Switch off the power",
    "At the main switch",
    "At the machine",
    "Wait ten minutes",
    "The display goes dark.",
    "Open the cover",
    "Close the cover",
    "\u{645}\u{641}\u{62a}\u{627}\u{62d} \u{631}\u{628}\u{637}",
    "Maintenance",
    "See the box\u{FFFC}",
    "See the note\u{FFFC}",
    "Last item",
];

const STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault></w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Standard\"><w:name w:val=\"Normal\"/></w:style>",
    /* German Word: the id is localized, the built-in name is not. */
    "<w:style w:type=\"paragraph\" w:styleId=\"berschrift1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Standard\"/>",
    "<w:next w:val=\"Standard\"/><w:rPr><w:b/><w:bCs/><w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/></w:rPr></w:style>",
    /* A numbered heading by outline level: its style binds list 4. */
    "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Kapitel\"><w:name w:val=\"Kapitel\"/><w:basedOn w:val=\"Standard\"/>",
    "<w:pPr><w:numPr><w:numId w:val=\"4\"/></w:numPr><w:outlineLvl w:val=\"1\"/></w:pPr><w:rPr><w:b/><w:bCs/></w:rPr></w:style>",
    "</w:styles>"
);

const NUMBERING_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"lowerLetter\"/><w:lvlText w:val=\"%2)\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"1440\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{F0B7}\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>",
    "<w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\" w:hint=\"default\"/></w:rPr></w:lvl></w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"2\"><w:multiLevelType w:val=\"multilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"upperRoman\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"432\" w:hanging=\"432\"/></w:pPr></w:lvl></w:abstractNum>",
    "<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>",
    "<w:num w:numId=\"2\"><w:abstractNumId w:val=\"0\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>",
    "<w:num w:numId=\"3\"><w:abstractNumId w:val=\"1\"/></w:num>",
    "<w:num w:numId=\"4\"><w:abstractNumId w:val=\"2\"/></w:num>",
    "<w:num w:numId=\"5\"><w:abstractNumId w:val=\"0\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>",
    "</w:numbering>"
);

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn para(ppr: &str, content: &str) -> String {
    let ppr = if ppr.is_empty() {
        String::new()
    } else {
        format!("<w:pPr>{ppr}</w:pPr>")
    };
    format!("<w:p>{ppr}{content}</w:p>")
}

fn num_pr(num_id: u8, ilvl: u8) -> String {
    format!("<w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"{num_id}\"/></w:numPr>")
}

fn item(num_id: u8, ilvl: u8, text: &str) -> String {
    para(&num_pr(num_id, ilvl), &run(text))
}

/// The package (see the module docs). A4, 1 in margins.
pub fn lists_and_headings_docx() -> Vec<u8> {
    let t = LISTS_HEADINGS_TEXTS;
    let text_box = format!(
        "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" \
         relativeHeight=\"1\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">\
         <wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"column\"><wp:posOffset>3200400</wp:posOffset></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"1828800\" cy=\"685800\"/><wp:wrapNone/><wp:docPr id=\"1\" name=\"Tool list\"/>\
         <a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         <wps:wsp><wps:txbx><w:txbxContent>{}{}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>\
         </a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>",
        item(5, 0, "Hammer"),
        item(5, 0, "Pliers"),
    );
    let mut body = String::new();
    body.push_str(&para(
        "<w:pStyle w:val=\"berschrift1\"/>",
        "<w:r><w:t xml:space=\"preserve\">Safety rules</w:t></w:r>\
         <w:r><w:rPr><w:b w:val=\"0\"/></w:rPr><w:t xml:space=\"preserve\"> (draft)</w:t></w:r>",
    ));
    body.push_str(&para("", &run(t[1])));
    body.push_str(&item(1, 0, t[2]));
    body.push_str(&item(1, 1, t[3]));
    body.push_str(&item(1, 1, t[4]));
    body.push_str(&item(1, 0, t[5]));
    body.push_str(&para("", &run(t[6])));
    body.push_str(&item(1, 0, t[7]));
    body.push_str(&item(2, 0, t[8]));
    body.push_str(&para(&format!("{}<w:bidi/>", num_pr(3, 0)), &run(t[9])));
    body.push_str(&para("<w:pStyle w:val=\"Kapitel\"/>", &run(t[10])));
    body.push_str(&format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"4000\"/><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr>\
         <w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{}{}</w:tc>\
         <w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{}</w:tc></w:tr></w:tbl>",
        item(3, 0, "cell item one"),
        item(3, 0, "cell item two"),
        para("", &run("cell text")),
    ));
    body.push_str(&para(
        &num_pr(3, 0),
        &format!("{}{text_box}", run("See the box")),
    ));
    body.push_str(&para(
        &num_pr(3, 0),
        &format!(
            "{}<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"1\"/></w:r>",
            run("See the note")
        ),
    ));
    body.push_str(&item(3, 0, t[13]));
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"{WP_NS}\" xmlns:a=\"{A_NS}\" \
         xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><w:body>{body}\
         <w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId3\"/>\
         <w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let header = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:hdr xmlns:w=\"{W_NS}\">{}</w:hdr>",
        item(1, 0, "Header item")
    );
    let footnotes = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:footnotes xmlns:w=\"{W_NS}\">\
         <w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>\
         <w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>\
         <w:footnote w:id=\"1\">{}{}</w:footnote></w:footnotes>",
        para(
            "",
            "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r>\
             <w:r><w:t xml:space=\"preserve\"> Tools:</w:t></w:r>"
        ),
        item(3, 0, "Note item"),
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
<Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>\
</Types>";
    let rel = |kind: &str| {
        format!("http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}")
    };
    let (doc, styles, numbering, hdr, notes) = (
        rel("officeDocument"),
        rel("styles"),
        rel("numbering"),
        rel("header"),
        rel("footnotes"),
    );
    let dot_rels = rels(&[("rId1", &doc, "word/document.xml")]);
    let doc_rels = rels(&[
        ("rId1", &styles, "styles.xml"),
        ("rId2", &numbering, "numbering.xml"),
        ("rId3", &hdr, "header1.xml"),
        ("rId4", &notes, "footnotes.xml"),
    ]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", STYLES_XML.as_bytes()),
        ("word/numbering.xml", NUMBERING_XML.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
        ("word/footnotes.xml", footnotes.as_bytes()),
    ])
}
