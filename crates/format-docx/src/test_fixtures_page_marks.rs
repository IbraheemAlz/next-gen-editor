//! Issue #860 — a page colour, a watermark in every kind of header and
//! Word's horizontal lines: hand-written OOXML in Word's own shape, the
//! source of `tools/roundtrip`'s `page_marks.docx` and of the `page-marks`
//! golden.

use super::{W_NS, rels, zip_entries};

const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// `<w:background w:color>` of the fixture.
pub const PAGE_COLOR: [u8; 3] = [0xFF, 0xF2, 0xCC];

/// The texts of the default, even and first header's watermark.
pub const WATERMARK_TEXTS: [&str; 3] = ["DRAFT", "مسودة", "CONFIDENTIAL"];

/// The `<v:rect>` attributes of the five lines, in body order: what Word
/// inserts, half the width in the middle and at the right end, 200 pt wide
/// at the left, and a width Word does not follow (no `o:hrpct`).
pub const HORIZONTAL_LINES: [&str; 5] = [
    "style=\"width:0;height:1.5pt\" o:hralign=\"center\" o:hrstd=\"t\" o:hr=\"t\" \
fillcolor=\"#a0a0a0\" stroked=\"f\"",
    "style=\"width:0;height:3pt\" o:hrpct=\"500\" o:hralign=\"center\" o:hr=\"t\" \
fillcolor=\"#c00000\" stroked=\"f\"",
    "style=\"width:0;height:6pt\" o:hrpct=\"500\" o:hralign=\"right\" o:hrstd=\"t\" \
o:hrnoshade=\"t\" o:hr=\"t\" fillcolor=\"#0070c0\" stroked=\"f\"",
    "style=\"width:200pt;height:12pt\" o:hrpct=\"0\" o:hr=\"t\" fillcolor=\"#00b050\" \
stroked=\"f\"",
    "style=\"width:200pt;height:1.5pt\" o:hralign=\"center\" o:hr=\"t\" fillcolor=\"black\" \
stroked=\"f\"",
];

/// The run of the horizontal line `attrs` describes.
pub fn horizontal_line_run(attrs: &str, id: u32) -> String {
    format!("<w:r><w:pict><v:rect id=\"_x0000_i{id}\" {attrs}/></w:pict></w:r>")
}

/// The run Word anchors a text watermark with: `style` is the shape's own
/// part of the VML style (size, rotation), `fill` its colour attributes.
pub fn watermark_run(id: u32, text: &str, style: &str, fill: &str, font: &str) -> String {
    format!(
        "<w:r><w:rPr><w:noProof/></w:rPr><w:pict>\
<v:shapetype id=\"_x0000_t136\" coordsize=\"21600,21600\" o:spt=\"136\" adj=\"10800\" \
path=\"m@7,l@8,m@5,21600l@6,21600e\"><v:formulas><v:f eqn=\"sum #0 0 10800\"/></v:formulas>\
<v:path textpathok=\"t\" o:connecttype=\"custom\"/><v:textpath on=\"t\" fitshape=\"t\"/>\
<o:lock v:ext=\"edit\" text=\"t\" shapetype=\"t\"/></v:shapetype>\
<v:shape id=\"PowerPlusWaterMarkObject{id}\" o:spid=\"_x0000_s{id}\" type=\"#_x0000_t136\" \
style=\"position:absolute;margin-left:0;margin-top:0;{style};z-index:-251658240;\
mso-position-horizontal:center;mso-position-horizontal-relative:margin;\
mso-position-vertical:center;mso-position-vertical-relative:margin\" o:allowincell=\"f\" \
{fill} stroked=\"f\"><v:fill opacity=\".5\"/><v:textpath style=\"{font}\" string=\"{text}\"/>\
<w10:wrap anchorx=\"margin\" anchory=\"margin\"/></v:shape></w:pict></w:r>"
    )
}

fn root(name: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:{name} xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:r=\"{R_NS}\" \
xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:w10=\"urn:schemas-microsoft-com:office:word\" \
xmlns:w=\"{W_NS}\">"
    )
}

fn text_run(t: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
}

fn header(watermark: &str, text: &str) -> String {
    format!(
        "{}<w:p>{watermark}{}</w:p></w:hdr>",
        root("hdr"),
        text_run(text)
    )
}

const SECT: &str = "<w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" \
w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" \
w:gutter=\"0\"/>";

/// `word/document.xml` of [`page_marks_docx`]: a page of lines, a second
/// page (the even header), and a section of its own whose first page has
/// the first header.
pub fn page_marks_document_xml() -> String {
    let mut body = format!(
        "<w:p>{}</w:p>",
        text_run("Every line below is one horizontal line; the paper is cream.")
    );
    for (i, attrs) in HORIZONTAL_LINES.iter().enumerate() {
        body.push_str(&format!(
            "<w:p>{}</w:p><w:p>{}</w:p>",
            horizontal_line_run(attrs, 1025 + i as u32),
            text_run(&format!("Text after line {}.", i + 1)),
        ));
    }
    body.push_str(&format!(
        "<w:p><w:r><w:br w:type=\"page\"/></w:r>{}</w:p>\
<w:p><w:pPr><w:sectPr><w:headerReference w:type=\"even\" r:id=\"rId3\"/>\
<w:headerReference w:type=\"default\" r:id=\"rId2\"/>{SECT}</w:sectPr></w:pPr></w:p>\
<w:p>{}</w:p><w:sectPr><w:headerReference w:type=\"first\" r:id=\"rId4\"/>{SECT}\
<w:titlePg/></w:sectPr>",
        text_run("The second page."),
        text_run("The first page of the second section."),
    ));
    let [r, g, b] = PAGE_COLOR;
    format!(
        "{}<w:background w:color=\"{r:02X}{g:02X}{b:02X}\"/><w:body>{body}</w:body></w:document>",
        root("document")
    )
}

/// The body's paragraph texts as the model holds them.
pub fn page_marks_texts() -> Vec<String> {
    let mut out = vec!["Every line below is one horizontal line; the paper is cream.".to_string()];
    for i in 1..=HORIZONTAL_LINES.len() {
        out.push("\u{FFFC}".to_string());
        out.push(format!("Text after line {i}."));
    }
    out.push("\u{C}The second page.".to_string());
    out.push(String::new());
    out.push("The first page of the second section.".to_string());
    out
}

/// The package: three pages, three headers, five lines.
pub fn page_marks_docx() -> Vec<u8> {
    let types: String = ["header1", "header2", "header3"]
        .iter()
        .map(|p| {
            format!(
                "<Override PartName=\"/word/{p}.xml\" ContentType=\"application/vnd.\
openxmlformats-officedocument.wordprocessingml.header+xml\"/>"
            )
        })
        .collect();
    let content_types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
{types}</Types>"
    );
    let dot_rels = rels(&[(
        "rId1",
        &format!("{REL}/officeDocument"),
        "word/document.xml",
    )]);
    let doc_rels = rels(&[
        ("rId1", &format!("{REL}/settings"), "settings.xml"),
        ("rId2", &format!("{REL}/header"), "header1.xml"),
        ("rId3", &format!("{REL}/header"), "header2.xml"),
        ("rId4", &format!("{REL}/header"), "header3.xml"),
    ]);
    let settings = format!(
        "{}<w:displayBackgroundShape/><w:evenAndOddHeaders/></w:settings>",
        root("settings")
    );
    let calibri = "font-family:&quot;Calibri&quot;;font-size:1pt";
    let [draft, arabic, confidential] = WATERMARK_TEXTS;
    let headers = [
        header(
            &watermark_run(
                2049,
                draft,
                "width:400pt;height:160pt;rotation:315",
                "fillcolor=\"silver\"",
                calibri,
            ),
            "The default header",
        ),
        header(
            &watermark_run(
                2050,
                arabic,
                "width:360pt;height:150pt;rotation:315",
                "fillcolor=\"silver\"",
                calibri,
            ),
            "The even header",
        ),
        header(
            &watermark_run(
                2051,
                confidential,
                "width:380pt;height:70pt",
                "fillcolor=\"#c00000\"",
                "font-family:&quot;Calibri&quot;;font-size:1pt;font-weight:bold",
            ),
            "The first header",
        ),
    ];
    let document = page_marks_document_xml();
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/settings.xml", settings.as_bytes()),
        ("word/header1.xml", headers[0].as_bytes()),
        ("word/header2.xml", headers[1].as_bytes()),
        ("word/header3.xml", headers[2].as_bytes()),
    ])
}

/// The run Word anchors a picture watermark with: 200 x 100 pt in the middle
/// of the margins, washed out.
pub fn picture_watermark_run(rel_id: &str) -> String {
    format!(
        "<w:r><w:rPr><w:noProof/></w:rPr><w:pict>\
<v:shape id=\"WordPictureWatermark1\" o:spid=\"_x0000_s2060\" type=\"#_x0000_t75\" \
style=\"position:absolute;margin-left:0;margin-top:0;width:200pt;height:100pt;\
z-index:-251658240;mso-position-horizontal:center;mso-position-horizontal-relative:margin;\
mso-position-vertical:center;mso-position-vertical-relative:margin\" o:allowincell=\"f\">\
<v:imagedata r:id=\"{rel_id}\" o:title=\"seal\" gain=\"19661f\" blacklevel=\"22938f\"/>\
<w10:wrap anchorx=\"margin\" anchory=\"margin\"/></v:shape></w:pict></w:r>"
    )
}

/// A header with a picture watermark (issue #934); `word/media/seal.png` is
/// `png`.
pub fn picture_watermark_docx(png: &[u8]) -> Vec<u8> {
    let head = header(&picture_watermark_run("rId1"), "Header text");
    let doc = format!(
        "{}<w:body><w:p>{}</w:p><w:sectPr><w:headerReference w:type=\"default\" \
r:id=\"rId2\"/>{SECT}</w:sectPr></w:body></w:document>",
        root("document"),
        text_run("Body text"),
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        &format!("{REL}/officeDocument"),
        "word/document.xml",
    )]);
    let doc_rels = rels(&[("rId2", &format!("{REL}/header"), "header1.xml")]);
    let head_rels = rels(&[("rId1", &format!("{REL}/image"), "media/seal.png")]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", doc.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/header1.xml", head.as_bytes()),
        ("word/_rels/header1.xml.rels", head_rels.as_bytes()),
        ("word/media/seal.png", png),
    ])
}
