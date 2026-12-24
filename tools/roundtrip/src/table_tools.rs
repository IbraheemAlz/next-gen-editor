//! Step 185 — issue #864: the table tools change what they name in the
//! file and nothing else.

use super::{build_styled_docx, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, ensure};
use engine::{BlockPath, DocumentTree, RowHeight, RowPropsEdit, TableLook, TablePropsEdit};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/></w:tblPr></w:style><w:style w:type="table" w:styleId="Mine"><w:name w:val="Mine"/><w:basedOn w:val="TableNormal"/><w:rsid w:val="00AB12CD"/></w:style></w:styles>"#;

const STYLE: &str = r#"<w:tblStyle w:val="Mine"/>"#;
const LOOK: &str = r#"<w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/>"#;

fn document_xml() -> String {
    let row = |tr_pr: &str, text: &str| {
        format!(
            r#"<w:tr w:rsidR="00AB12CD">{tr_pr}<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="FFEE00"/></w:tcPr><w:p w:rsidR="00AB12CD"><w:r><w:t>{text}</w:t></w:r></w:p></w:tc></w:tr>"#
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tblPr>{STYLE}<w:tblW w:w="3000" w:type="dxa"/>{LOOK}<w:tblCaption w:val="Prices"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid>{}{}{}</w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#,
        row("", "a"),
        row(r#"<w:trPr><w:jc w:val="center"/></w:trPr>"#, "b"),
        row("", "c"),
    )
}

/// a. A zero-edit save is byte-identical.
/// b. A built-in style changes the value of `<w:tblStyle>` and nothing else
///    in `document.xml` (the cells keep their own shading), and adds its
///    definition to `styles.xml` as a pure insertion.
/// c. A style option changes the `<w:tblLook>` element only.
/// d. A row height is written into that row's `<w:trPr>`; the other rows
///    stay byte for byte.
pub(crate) fn run_table_tools_roundtrip() -> Result<()> {
    let source = document_xml();
    let archive = read_docx(&build_styled_docx(STYLES_XML, &source)).context("read")?;
    let doc = &archive.document;
    let path = BlockPath::top(1);
    let save = |doc: &DocumentTree| -> Result<(String, String)> {
        let bytes = format_docx::write_docx(&archive, doc).context("write")?;
        let back = read_docx(&bytes).context("re-read")?;
        let shown = |d: &DocumentTree| {
            let t = d.table_at_path(&path)?;
            let heights: Vec<_> = t.rows.iter().map(|r| r.props.height).collect();
            Some((d.table_format(t), t.props.effective_look(), heights))
        };
        ensure!(
            shown(&back.document) == shown(doc),
            "the re-read table differs"
        );
        let styles = entry_bytes(&back, "word/styles.xml").context("styles.xml")?;
        Ok((
            String::from_utf8(extract_doc_xml(&bytes)?)?,
            String::from_utf8(styles.to_vec())?,
        ))
    };
    ensure!(
        save(doc)? == (source.clone(), STYLES_XML.to_string()),
        "step 185a: a zero-edit save changed the package"
    );
    println!("[roundtrip] step 185a OK — zero-edit save byte-identical");

    let styled = doc
        .try_apply_table_style(&path, Some("GridTable4-Accent1"))
        .context("step 185b: the style applies")?;
    let (xml, styles) = save(&styled)?;
    let want = source.replace(STYLE, r#"<w:tblStyle w:val="GridTable4-Accent1"/>"#);
    ensure!(xml == want, "step 185b: {xml}");
    let at = STYLES_XML.len() - "</w:styles>".len();
    ensure!(
        styles.starts_with(&STYLES_XML[..at]) && styles.ends_with("</w:styles>"),
        "step 185b: styles.xml was not only appended to: {styles}"
    );
    ensure!(
        styles.matches(r#"w:styleId="GridTable4-Accent1""#).count() == 1
            && styles.matches(r#"w:styleId="TableNormal""#).count() == 1,
        "step 185b: {styles}"
    );
    println!("[roundtrip] step 185b OK — a built-in style: one <w:tblStyle>, one new definition");

    let edit = |edit: &TablePropsEdit| {
        doc.try_edit_table_props(&path, edit)
            .context("the edit applies")
    };
    let (xml, styles) = save(&edit(&TablePropsEdit {
        look: Some(TableLook {
            first_row: false,
            last_row: true,
            ..TableLook::INSERTED
        }),
        ..Default::default()
    })?)?;
    let rest = |s: &str| -> Option<(String, String)> {
        let from = s.find("<w:tblLook ")?;
        let to = from + s[from..].find("/>")? + 2;
        Some((
            format!("{}{}", &s[..from], &s[to..]),
            s[from..to].to_string(),
        ))
    };
    let ((others, look), (untouched, _)) = (
        rest(&xml).context("tblLook")?,
        rest(&source).context("tblLook")?,
    );
    ensure!(others == untouched, "step 185c: {xml}");
    ensure!(
        look.contains(r#"w:firstRow="0""#) && look.contains(r#"w:lastRow="1""#),
        "step 185c: {look}"
    );
    ensure!(styles == STYLES_XML, "step 185c: styles.xml changed");
    println!("[roundtrip] step 185c OK — a style option rewrites <w:tblLook> only");

    let (xml, _) = save(&edit(&TablePropsEdit {
        rows: Some(RowPropsEdit {
            rows: (1, 1),
            height: Some(RowHeight::Exact { twips: 800 }),
            ..Default::default()
        }),
        ..Default::default()
    })?)?;
    let rows = |s: &str| -> Vec<String> { s.split("<w:tr ").map(str::to_string).collect() };
    let (now, was) = (rows(&xml), rows(&source));
    ensure!(
        now.len() == 4 && now[0] == was[0] && now[1] == was[1] && now[3] == was[3],
        "step 185d: another row changed: {xml}"
    );
    ensure!(
        now[2].contains(r#"w:val="800""#) && now[2].contains(r#"<w:jc w:val="center"/>"#),
        "step 185d: {}",
        now[2]
    );
    println!("[roundtrip] step 185d OK — a row height stays in its row");
    Ok(())
}
