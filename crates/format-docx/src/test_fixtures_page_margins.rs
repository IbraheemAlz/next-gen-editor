//! Issue #872 — pages whose top and bottom margins are exact (`<w:pgMar>`
//! below zero, Word's Page Setup "Exactly"), with a header and a footer that
//! need more room than the margins leave. Hand-written OOXML (our own XML, no
//! part copied from a Word package).

use super::{FOOTER_REL, HEADER_REL, W_NS, rels, zip_entries};

/// One-line body paragraphs of [`page_margins_docx`]: more than two Letter
/// pages of them.
pub const PAGE_MARGINS_LINES: usize = 130;

/// A Letter page, 11 pt text without paragraph spacing. `top` / `bottom` are
/// the margins in twips as the file spells them; the header and the footer
/// stand half an inch from their edge of the page with `header` / `footer`
/// lines in them (0: no such part).
pub fn page_margins_docx(top: i32, bottom: i32, header: usize, footer: usize) -> Vec<u8> {
    let line = |what: &str, i: usize| format!("<w:p><w:r><w:t>{what} {i}</w:t></w:r></w:p>");
    let lines = |what: &str, n: usize| (0..n).map(|i| line(what, i)).collect::<String>();
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let ns = format!(
        "xmlns:w=\"{W_NS}\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\""
    );
    let mut refs = String::new();
    let mut types = String::new();
    let mut doc_rels = vec![(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml",
    )];
    let mut parts: Vec<(&str, String)> = Vec::new();
    for (n, kind, id, rel, part, name, tag) in [
        (
            header,
            "header",
            "rId7",
            HEADER_REL,
            "header1.xml",
            "word/header1.xml",
            "hdr",
        ),
        (
            footer,
            "footer",
            "rId8",
            FOOTER_REL,
            "footer1.xml",
            "word/footer1.xml",
            "ftr",
        ),
    ] {
        if n == 0 {
            continue;
        }
        refs.push_str(&format!(
            "<w:{kind}Reference w:type=\"default\" r:id=\"{id}\"/>"
        ));
        types.push_str(&format!(
            "<Override PartName=\"/{name}\" ContentType=\"application/vnd.openxmlformats-\
             officedocument.wordprocessingml.{kind}+xml\"/>"
        ));
        doc_rels.push((id, rel, part));
        parts.push((
            name,
            format!("{xml}<w:{tag} {ns}>{}</w:{tag}>", lines(kind, n)),
        ));
    }
    let document = format!(
        "{xml}<w:document {ns}><w:body>{}<w:sectPr>{refs}\
         <w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
         <w:pgMar w:top=\"{top}\" w:right=\"1440\" w:bottom=\"{bottom}\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>",
        lines("line", PAGE_MARGINS_LINES)
    );
    let styles = format!(
        "{xml}<w:styles xmlns:w=\"{W_NS}\"><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"
    );
    let content_types = format!(
        "{xml}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
         {types}</Types>"
    );
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&doc_rels);
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ];
    entries.extend(parts.iter().map(|(n, x)| (*n, x.as_bytes())));
    zip_entries(entries)
}
