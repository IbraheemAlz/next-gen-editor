//! Issues #928 / #722 — packages with footnotes and endnotes, "Normal" being
//! Arial 10 without spacing (a line of 11.5 pt).

use super::{W_NS, rels, zip_entries};

/// A run that refers to note `id` of `part` (`footnote` or `endnote`).
pub fn note_reference(part: &str, id: u32) -> String {
    format!(
        "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr>\
         <w:{part}Reference w:id=\"{id}\"/></w:r>"
    )
}

/// Note `id` of `part`: a paragraph (`ppr`: what its `<w:pPr>` holds) with
/// the note's number and `text`.
pub fn note_xml(part: &str, id: u32, ppr: &str, text: &str) -> String {
    format!(
        "<w:{part} w:id=\"{id}\"><w:p><w:pPr>{ppr}</w:pPr>\
         <w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:{part}Ref/></w:r>\
         <w:r><w:t xml:space=\"preserve\"> {text}</w:t></w:r></w:p></w:{part}>"
    )
}

/// The two separators Word starts a notes part with, `ppr` being what the
/// `<w:pPr>` of their paragraphs holds.
pub fn note_separators(part: &str, ppr: &str) -> String {
    let one = |kind: &str, id: i32| {
        format!(
            "<w:{part} w:type=\"{kind}\" w:id=\"{id}\"><w:p><w:pPr>{ppr}</w:pPr>\
             <w:r><w:{kind}/></w:r></w:p></w:{part}>"
        )
    };
    one("separator", -1) + &one("continuationSeparator", 0)
}

/// A package of `body` (with its last `<w:sectPr>`), the content of its
/// footnotes and endnotes parts, `normal_ppr` for the style "Normal" and
/// `settings` (`<w:settings>` children). The settings name the separators of
/// the parts, as in Word's files.
pub fn notes_docx(
    body: &str,
    footnotes: &str,
    endnotes: &str,
    normal_ppr: &str,
    settings: &str,
) -> Vec<u8> {
    let settings = naming("endnote", endnotes, settings);
    let settings = naming("footnote", footnotes, &settings);
    unnamed_notes_docx(body, footnotes, endnotes, normal_ppr, &settings)
}

/// `settings` with the [`note_separators`] that `notes` begins with in its
/// `<w:footnotePr>` or `<w:endnotePr>`.
fn naming(part: &str, notes: &str, settings: &str) -> String {
    if !notes.contains("w:type=\"") {
        return settings.to_owned();
    }
    let names = format!("<w:{part} w:id=\"-1\"/><w:{part} w:id=\"0\"/>");
    let end = format!("</w:{part}Pr>");
    if settings.contains(&end) {
        return settings.replace(&end, &(names + &end));
    }
    format!("<w:{part}Pr>{names}{end}{settings}")
}

/// [`notes_docx`] with the `settings` as they are: they name no separator of
/// their own accord.
pub fn unnamed_notes_docx(
    body: &str,
    footnotes: &str,
    endnotes: &str,
    normal_ppr: &str,
    settings: &str,
) -> Vec<u8> {
    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let word = |root: &str, inner: &str| {
        format!(
            "{HEAD}<w:{root} xmlns:w=\"{W_NS}\" \
             xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\">{inner}</w:{root}>"
        )
    };
    let document = word("document", &format!("<w:body>{body}</w:body>"));
    let styles = word(
        "styles",
        &format!(
            "<w:docDefaults><w:rPrDefault><w:rPr>\
             <w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>\
             <w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr></w:rPrDefault>\
             <w:pPrDefault/></w:docDefaults>\
             <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
             <w:name w:val=\"Normal\"/><w:pPr>{normal_ppr}</w:pPr></w:style>"
        ),
    );
    let parts = [
        ("styles", styles),
        ("settings", word("settings", settings)),
        ("footnotes", word("footnotes", footnotes)),
        ("endnotes", word("endnotes", endnotes)),
    ];
    let mut types = format!(
        "{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>"
    );
    for (name, _) in &parts {
        types += &format!(
            "<Override PartName=\"/word/{name}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{name}+xml\"/>"
        );
    }
    types += "</Types>";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let main = format!("{REL}/officeDocument");
    let dot_rels = rels(&[("rId1", &main, "word/document.xml")]);
    let rows: Vec<(String, String, String)> = parts
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            (
                format!("rId{}", i + 1),
                format!("{REL}/{name}"),
                format!("{name}.xml"),
            )
        })
        .collect();
    let rows: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|(id, kind, target)| (id.as_str(), kind.as_str(), target.as_str()))
        .collect();
    let doc_rels = rels(&rows);
    let names = parts.each_ref().map(|(name, _)| format!("word/{name}.xml"));
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ];
    for (name, (_, xml)) in names.iter().zip(&parts) {
        entries.push((name, xml.as_bytes()));
    }
    zip_entries(entries)
}
