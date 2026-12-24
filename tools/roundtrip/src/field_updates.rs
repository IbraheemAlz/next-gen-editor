//! Steps 80 / 81 — a saved file after its fields were updated.
//!
//! 80. Issues #782 / #827 / #828: DATE / TIME results are written in the
//!     language of the result's run (`w:lang`) and in the calendar the field
//!     names, and nothing but the results changes.
//! 81. Issue #126: PAGE / NUMPAGES in the cells of a header table and of a
//!     table nested in a body table update, and `InsertField`'s insertion
//!     into a cell is written as a field.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, FieldEnv, FieldStory, LogicalPos, PathStep, TypedField};
use format_docx::write_docx;
use std::io::{Read, Write};

const DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";
pub(super) const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// `docDefaults` as Word writes them for a Saudi install: Latin text
/// en-US, complex-script text ar-SA.
const STYLES: &str = "<w:docDefaults><w:rPrDefault><w:rPr><w:lang w:val=\"en-US\" w:eastAsia=\"en-US\" w:bidi=\"ar-SA\"/></w:rPr></w:rPrDefault></w:docDefaults>";

pub(super) fn package(document: &str, header: Option<&str>) -> Vec<u8> {
    let ct = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let mut types = format!(
        "{DECL}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"{ct}.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"{ct}.styles+xml\"/>"
    );
    let mut rels = format!(
        "{DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"{NS_R}/styles\" Target=\"styles.xml\"/>"
    );
    if header.is_some() {
        types.push_str(&format!(
            "<Override PartName=\"/word/header1.xml\" ContentType=\"{ct}.header+xml\"/>"
        ));
        rels.push_str(&format!(
            "<Relationship Id=\"rId2\" Type=\"{NS_R}/header\" Target=\"header1.xml\"/>"
        ));
    }
    types.push_str("</Types>");
    rels.push_str("</Relationships>");
    let root_rels = format!(
        "{DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"{NS_R}/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
    );
    let styles = format!("{DECL}<w:styles xmlns:w=\"{NS_W}\">{STYLES}</w:styles>");
    let mut parts = vec![
        ("[Content_Types].xml", types.as_str()),
        ("_rels/.rels", root_rels.as_str()),
        ("word/_rels/document.xml.rels", rels.as_str()),
        ("word/document.xml", document),
        ("word/styles.xml", styles.as_str()),
    ];
    parts.extend(header.map(|h| ("word/header1.xml", h)));
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, xml) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("zip entry");
        zip.write_all(xml.as_bytes()).expect("zip write");
    }
    zip.finish().expect("zip").into_inner()
}

pub(super) fn document(body: &str) -> String {
    format!(
        "{DECL}<w:document xmlns:w=\"{NS_W}\" xmlns:r=\"{NS_R}\"><w:body>{body}</w:body></w:document>"
    )
}

/// A complex field as Word writes it: every run carries `rpr`.
fn field(rpr: &str, code: &str, result: &str) -> String {
    format!(
        "<w:r>{rpr}<w:fldChar w:fldCharType=\"begin\"/></w:r>\
         <w:r>{rpr}<w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>\
         <w:r>{rpr}<w:fldChar w:fldCharType=\"separate\"/></w:r>\
         <w:r>{rpr}<w:t xml:space=\"preserve\">{result}</w:t></w:r>\
         <w:r>{rpr}<w:fldChar w:fldCharType=\"end\"/></w:r>"
    )
}

pub(super) fn part(docx: &[u8], name: &str) -> Result<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx))?;
    let mut out = String::new();
    zip.by_name(name)?.read_to_string(&mut out)?;
    Ok(out)
}

/// Step 80 — `(run properties, code, cached, updated)`, one paragraph each.
/// Wed 23 Dec 2026, 21:05.
pub(crate) fn run_field_language_roundtrip() -> Result<()> {
    const RTL: &str = "<w:rPr><w:rtl/></w:rPr>";
    const SYRIA: &str = "<w:rPr><w:rtl/><w:lang w:bidi=\"ar-SY\"/></w:rPr>";
    const FRENCH: &str = "<w:rPr><w:lang w:val=\"fr-FR\"/></w:rPr>";
    let rows: &[(&str, &str, &str, &str)] = &[
        (
            RTL,
            "DATE \\@ \"dddd d MMMM yyyy\"",
            "الخميس 1 يناير 2020",
            "الأربعاء 23 ديسمبر 2026",
        ),
        (
            SYRIA,
            "DATE \\@ \"d MMMM yyyy\"",
            "1 شباط 2020",
            "23 كانون الأول 2026",
        ),
        (RTL, "TIME \\@ \"h:mm am/pm\"", "1:00 ص", "9:05 م"),
        (
            "",
            "DATE \\@ \"dddd d MMMM yyyy\"",
            "Thursday 1 January 2020",
            "Wednesday 23 December 2026",
        ),
        /* Issues #827 / #828 — the Hijri calendars, another language. */
        (
            RTL,
            "DATE \\@ \"d MMMM yyyy\" \\h",
            "5 جمادى الأولى 1441",
            "14 رجب 1448",
        ),
        (
            RTL,
            "DATE \\u \\@ \"dd/MM/yyyy\"",
            "05/05/1441",
            "14/07/1448",
        ),
        (
            FRENCH,
            "DATE \\@ \"dddd d MMMM yyyy\"",
            "mercredi 1 janvier 2020",
            "mercredi 23 décembre 2026",
        ),
        /* What cannot be written keeps what was stored. */
        (
            "",
            "DATE \\@ \"d MMMM g e\"",
            "1 January R 2",
            "1 January R 2",
        ),
    ];
    let body: String = rows
        .iter()
        .map(|(rpr, code, cached, _)| format!("<w:p>{}</w:p>", field(rpr, code, cached)))
        .collect();
    let xml = document(&body);
    let archive = read_docx(&package(&xml, None)).context("step 80: read")?;
    if extract_doc_xml(&write_docx(&archive, &archive.document)?)? != xml.as_bytes() {
        bail!("step 80: a zero-edit save changed document.xml");
    }
    let env = FieldEnv {
        date: Some((2026, 12, 23)),
        clock: Some((21, 5)),
        ..Default::default()
    };
    let saved = write_docx(&archive, &archive.document.restamp_fields_with_env(&env))?;
    assert_document_xml_well_formed(&saved)?;
    let got = String::from_utf8(extract_doc_xml(&saved)?)?;
    let want = rows.iter().fold(xml, |x, (_, _, cached, updated)| {
        x.replacen(&format!(">{cached}<"), &format!(">{updated}<"), 1)
    });
    if got != want {
        bail!("step 80: more than the results changed\nwant {want}\ngot  {got}");
    }
    let back = read_docx(&saved).context("step 80: re-read")?.document;
    for (i, (_, code, _, updated)) in (0..).zip(rows) {
        let p = back.nth_paragraph(i).context("paragraph")?;
        if p.text != *updated || p.fields.len() != 1 || p.fields[0].instruction != *code {
            bail!("step 80: row {i} re-read as {:?} {:?}", p.text, p.fields);
        }
    }
    println!(
        "[roundtrip] step 80 OK — DATE / TIME results are saved in the language of their run; nothing else changes"
    );
    Ok(())
}

fn table(cells: &[String]) -> String {
    let grid = "<w:gridCol w:w=\"3000\"/>".repeat(cells.len());
    let cells: String = cells
        .iter()
        .map(|c| format!("<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{c}</w:tc>"))
        .collect();
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>{grid}</w:tblGrid><w:tr>{cells}</w:tr></w:tbl>"
    )
}

/// Step 81 — this binary has no layout, so the page values the engine takes
/// from its pagination (`engine-wasm` `page_field_values_of`) are given
/// here per site; what is checked is that the pass reaches every cell and
/// that the writer changes the result text alone.
pub(crate) fn run_cell_fields_roundtrip() -> Result<()> {
    let text = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let para = |label: &str, code: &str, cached: &str| {
        format!("<w:p>{}{}</w:p>", text(label), field("", code, cached))
    };
    let nested = format!("{}<w:p/>", table(&[para("nested ", "PAGE", "91")]));
    let body = format!(
        "{}<w:p>{}</w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId2\"/></w:sectPr>",
        table(&[format!("<w:p>{}</w:p>", text("cell ")), nested]),
        text("after"),
    );
    let xml = document(&body);
    /* The spelling the writer gives a regenerated part's root, so that the
    comparison below is byte for byte. */
    let decl = DECL.replace('\r', "");
    let header = format!(
        "{decl}<w:hdr xmlns:w=\"{NS_W}\" xmlns:r=\"{NS_R}\">{}<w:p/></w:hdr>",
        table(&[para("Page ", "PAGE", "92"), para("of ", "NUMPAGES", "93"),])
    );
    let fixture = package(&xml, Some(&header));
    let archive = read_docx(&fixture).context("step 81: read")?;
    let same = write_docx(&archive, &archive.document)?;
    if part(&same, "word/document.xml")? != xml || part(&same, "word/header1.xml")? != header {
        bail!("step 81: a zero-edit save changed a part");
    }

    /* The header's PAGE is 1 (the first page showing it), the nested one 4,
    the document has 12 pages. */
    let updated =
        archive
            .document
            .restamp_fields(&mut |site| match (site.field.typed(), &site.story) {
                (TypedField::NumPages { .. }, _) => Some("12".into()),
                (TypedField::Page { .. }, FieldStory::Header(_)) => Some("1".into()),
                (TypedField::Page { .. }, _) => Some("4".into()),
                _ => None,
            });
    let saved = write_docx(&archive, &updated)?;
    assert_document_xml_well_formed(&saved)?;
    let want_header = header
        .replacen(">92<", ">1<", 1)
        .replacen(">93<", ">12<", 1);
    let got_header = part(&saved, "word/header1.xml")?;
    if got_header != want_header {
        bail!("step 81: header1.xml\nwant {want_header}\ngot  {got_header}");
    }
    let got = part(&saved, "word/document.xml")?;
    if got != xml.replacen(">91<", ">4<", 1) {
        bail!("step 81: document.xml changed beyond the nested result\n{got}");
    }

    /* `InsertField` at the end of the first cell's text. */
    let path = BlockPath::top(0)
        .push(PathStep::Cell { row: 0, col: 0 })
        .push(PathStep::Block(0));
    let inserted = archive
        .document
        .insert_field_at(LogicalPos::new(path.clone(), 5), "PAGE", "4");
    let saved = write_docx(&archive, &inserted)?;
    assert_document_xml_well_formed(&saved)?;
    let got = part(&saved, "word/document.xml")?;
    let (head, tail) = xml
        .split_once("cell </w:t></w:r>")
        .context("step 81: the first cell")?;
    if !got.starts_with(head) || !got.ends_with(tail) {
        bail!("step 81: the insertion rewrote its surroundings\n{got}");
    }
    let back = read_docx(&saved).context("step 81: re-read")?.document;
    let p = back.paragraph_at_path(&path).context("step 81: cell")?;
    if p.text != "cell 4" || p.fields.len() != 1 || p.fields[0].instruction != "PAGE" {
        bail!("step 81: the cell re-read as {:?} {:?}", p.text, p.fields);
    }
    println!(
        "[roundtrip] step 81 OK — page fields in header and nested table cells update in place; a field inserted in a cell is saved as one"
    );
    Ok(())
}
