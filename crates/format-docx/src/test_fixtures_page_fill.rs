//! Issue #935 — Word's Fill Effects for the page, in Word's own shape.

use super::{W_NS, rels, zip_entries};

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// An upright A4 page and one on its side, white, with `<v:fill {fill}/>` over
/// them; `rId4` is `word/media/image1.png`, whose bytes are `picture`.
pub fn page_fill_docx(fill: &str, picture: &[u8]) -> Vec<u8> {
    let section = |size: &str| {
        format!(
            "<w:sectPr><w:pgSz {size}/><w:pgMar w:top=\"1440\" w:right=\"1440\" \
w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>"
        )
    };
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:document xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:r=\"{REL}\" \
xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:w=\"{W_NS}\">\
<w:background w:color=\"FFFFFF\"><v:background id=\"_x0000_s2049\" o:bwmode=\"white\" \
fillcolor=\"#4472c4 [3204]\"><v:fill {fill}/></v:background></w:background>\
<w:body><w:p><w:pPr>{}</w:pPr><w:r><w:t>Upright</w:t></w:r></w:p>\
<w:p><w:r><w:t>On its side</w:t></w:r></w:p>{}</w:body></w:document>",
        section("w:w=\"11906\" w:h=\"16838\""),
        section("w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\""),
    );
    let settings = format!(
        "<w:settings xmlns:w=\"{W_NS}\"><w:displayBackgroundShape/><w:compat><w:compatSetting \
w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/>\
</w:compat></w:settings>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        &format!("{REL}/officeDocument"),
        "word/document.xml",
    )]);
    let doc_rels = rels(&[
        ("rId1", &format!("{REL}/settings"), "settings.xml"),
        ("rId4", &format!("{REL}/image"), "media/image1.png"),
    ]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/settings.xml", settings.as_bytes()),
        ("word/media/image1.png", picture),
    ])
}
