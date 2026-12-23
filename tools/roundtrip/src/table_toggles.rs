//! Step 71 — issues #735 / #736: a table's on/off row flags and its
//! regenerated property attributes.
//!
//! `<w:cantSplit>` / `<w:tblHeader>` are `CT_OnOff` (`w:val="0"` /
//! `"false"` / `"off"` is OFF; `"1"` / `"true"` / `"on"` / a bare element
//! is ON), and a table-style id (or an artwork border name) is document
//! text that may hold `&` / `"` — the regenerated element must spell the
//! former as the source did and escape the latter.

use super::{assert_document_xml_well_formed, build_styled_docx, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{Block, BlockPath, DocumentTree, LogicalPos, PathStep, RevisionKind};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const REVIEWER: &str = "Reviewer";
const REVIEW_DATE: &str = "2026-12-23T00:00:00Z";

/// The style id as the source spells it, and as the model holds it.
const STYLE_SOURCE: &str = "Tab&amp;le&quot;Grid";
const STYLE_ID: &str = "Tab&le\"Grid";

/// `trPr` of the three rows: explicit OFF (two spellings), explicit ON
/// (two spellings), none at all.
const TR_PR: [&str; 3] = [
    r#"<w:trPr><w:cantSplit w:val="0"/><w:tblHeader w:val="false"/></w:trPr>"#,
    r#"<w:trPr><w:cantSplit w:val="1"/><w:tblHeader w:val="on"/></w:trPr>"#,
    "",
];

fn row(tr_pr: &str, a: &str, b: &str) -> String {
    let cell = |t: &str| {
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>"#
        )
    };
    format!("<w:tr>{tr_pr}{}{}</w:tr>", cell(a), cell(b))
}

fn fixture() -> (Vec<u8>, String) {
    let body = format!(
        r#"<w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblStyle w:val="{STYLE_SOURCE}"/><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>{}{}{}</w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>"#,
        row(TR_PR[0], "a1", "b1"),
        row(TR_PR[1], "a2", "b2"),
        row(TR_PR[2], "a3", "b3"),
    );
    let doc = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    (build_styled_docx(STYLES_XML, &doc), doc)
}

/// Per row of the first table: `(cant_split, header, revision kinds)`.
type Flags = Vec<(bool, bool, Vec<RevisionKind>)>;

fn flags(doc: &DocumentTree) -> Flags {
    doc.blocks
        .iter()
        .find_map(Block::as_table)
        .map(|t| {
            t.rows
                .iter()
                .map(|r| {
                    (
                        r.props.cant_split,
                        r.props.header,
                        r.props.revisions.iter().map(|x| x.kind).collect(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn style_id(doc: &DocumentTree) -> Option<String> {
    doc.blocks
        .iter()
        .find_map(Block::as_table)
        .and_then(|t| t.props.table_style_id.clone())
}

/// Save on both paths; each output well-formed and re-read.
fn save(
    step: &str,
    archive: &format_docx::DocxArchive,
    doc: &DocumentTree,
) -> Result<Vec<(String, DocumentTree)>> {
    let mut out = Vec::new();
    for (path, bytes) in [
        (
            "write_docx",
            format_docx::write_docx(archive, doc).with_context(|| format!("{step} write"))?,
        ),
        (
            "save_docx",
            format_docx::save_docx(doc).with_context(|| format!("{step} ui save"))?,
        ),
    ] {
        assert_document_xml_well_formed(&bytes).with_context(|| format!("{step} {path}"))?;
        let xml = String::from_utf8(extract_doc_xml(&bytes)?).context("utf8")?;
        let reread = read_docx(&bytes).with_context(|| format!("{step} {path} re-read"))?;
        out.push((xml, reread.document));
    }
    Ok(out)
}

/// a. Every spelling reads (`false`/`0` off, `1`/`on` and bare on); a
///    zero-edit save is byte-identical.
/// b. Typing in a cell keeps every `<w:trPr>` and the `<w:tblPr>` byte for
///    byte (the verified passthrough) and the model unchanged.
/// c. A tracked row deletion regenerates the first row's `<w:trPr>`: the
///    explicit OFF spellings survive (never `<w:cantSplit/>`), the
///    `<w:del>` joins them, the other rows stay byte for byte; accept /
///    reject-all (another regeneration) keeps the OFF spelling.
/// d. A table-property edit regenerates `<w:tblPr>`: the `&` / `"` style
///    id is written escaped, the save is well-formed and re-reads the same
///    id (and the rows' `<w:trPr>` stay byte for byte).
pub(crate) fn run_table_toggles_roundtrip() -> Result<()> {
    let (bytes, source_xml) = fixture();
    let archive = read_docx(&bytes).context("step 71: read")?;
    let doc = &archive.document;
    let table = BlockPath::top(1);
    let off = (false, false, vec![]);
    let on = (true, true, vec![]);

    /* a. */
    let want = vec![off.clone(), on.clone(), off.clone()];
    if flags(doc) != want || style_id(doc).as_deref() != Some(STYLE_ID) {
        bail!(
            "step 71a: read {:?} / {:?}, want {want:?} / {STYLE_ID:?}",
            flags(doc),
            style_id(doc)
        );
    }
    for (xml, reread) in save("step 71a", &archive, doc)? {
        if xml != source_xml || flags(&reread) != want {
            bail!("step 71a: a zero-edit save changed the part\n{xml}");
        }
    }
    println!(
        "[roundtrip] step 71a OK — cantSplit / tblHeader read every ST_OnOff spelling; a zero-edit save is byte-identical"
    );

    /* b. */
    let cell = |row: u32, offset: u32| {
        LogicalPos::new(
            BlockPath {
                steps: vec![
                    PathStep::Block(1),
                    PathStep::Cell { row, col: 0 },
                    PathStep::Block(0),
                ],
            },
            offset,
        )
    };
    let typed = doc.insert_text(cell(0, 2), "!");
    for (xml, reread) in save("step 71b", &archive, &typed)? {
        if !xml.contains(">a1!<")
            || !TR_PR[..2].iter().all(|t| xml.contains(t))
            || !xml.contains(&format!(r#"<w:tblStyle w:val="{STYLE_SOURCE}"/>"#))
            || flags(&reread) != want
        {
            bail!("step 71b: saved {:?}\n{xml}", flags(&reread));
        }
    }
    println!("[roundtrip] step 71b OK — typing in a cell keeps every trPr / tblPr byte for byte");

    /* c. */
    let deleted = doc.tracked_delete_row(table.clone(), 0, REVIEWER, REVIEW_DATE);
    let want_del = vec![
        (false, false, vec![RevisionKind::Delete]),
        on.clone(),
        off.clone(),
    ];
    if flags(&deleted) != want_del {
        bail!("step 71c: recorded {:?}", flags(&deleted));
    }
    for (xml, reread) in save("step 71c", &archive, &deleted)? {
        let tr_pr = xml
            .split("<w:trPr>")
            .nth(1)
            .and_then(|s| s.split("</w:trPr>").next())
            .unwrap_or_default();
        if !tr_pr.starts_with(r#"<w:cantSplit w:val="0"/><w:tblHeader w:val="false"/><w:del "#)
            || xml.contains("<w:cantSplit/>")
            || !xml.contains(TR_PR[1])
            || flags(&reread) != want_del
        {
            bail!("step 71c: saved {:?}\n{tr_pr}\n{xml}", flags(&reread));
        }
        for accept in [true, false] {
            let resolved = reread.resolve_all_revisions(accept);
            let want_rows = if accept {
                vec![on.clone(), off.clone()]
            } else {
                vec![off.clone(), on.clone(), off.clone()]
            };
            if flags(&resolved) != want_rows {
                bail!(
                    "step 71c: accept={accept} resolved to {:?}",
                    flags(&resolved)
                );
            }
            for (xml, _) in save("step 71c resolved", &archive, &resolved)? {
                /* The rejected row's trPr regenerated once more (its
                `<w:del>` left): the explicit OFF stays OFF. */
                let kept_off =
                    xml.contains(r#"<w:cantSplit w:val="0"/><w:tblHeader w:val="false"/>"#);
                if xml.contains("<w:cantSplit/>") || kept_off == accept {
                    bail!("step 71c: accept={accept} saved\n{xml}");
                }
            }
        }
    }
    println!(
        "[roundtrip] step 71c OK — a regenerated trPr keeps the explicit OFF spelling (never cantSplit/), alongside the minted w:del"
    );

    /* d. */
    let flipped = doc.set_table_bidi_visual(table.clone(), true);
    for (xml, reread) in save("step 71d", &archive, &flipped)? {
        if !xml.contains(&format!(
            r#"<w:tblStyle w:val="{STYLE_SOURCE}"/><w:bidiVisual/>"#
        )) || !TR_PR[..2].iter().all(|t| xml.contains(t))
            || style_id(&reread).as_deref() != Some(STYLE_ID)
            || flags(&reread) != want
        {
            bail!("step 71d: saved {:?}\n{xml}", style_id(&reread));
        }
    }
    println!(
        "[roundtrip] step 71d OK — a regenerated tblPr escapes the & / \" style id and re-reads it"
    );
    Ok(())
}

/// Step 74 — issues #786 / #441. A table whose style presents it right to
/// left (`<w:tblPr><w:bidiVisual/>`) but which says `w:val="0"` itself, and a
/// row whose `<w:trHeight>` leaves the default rule out.
///
/// a. The table reads left to right, one without the override right to left;
///    a zero-edit save is byte-identical.
/// b. A tracked deletion of the row regenerates its `<w:trPr>`: the save is
///    the source plus the `<w:del>` (no `w:hRule="atLeast"`).
/// c. A regenerated `<w:tblPr>` keeps the explicit OFF, and turning the flag
///    off on the inheriting table writes one: both re-read left to right.
pub(crate) fn run_table_overrides_roundtrip() -> Result<()> {
    const STYLES: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        r#"<w:style w:type="table" w:styleId="Rtl"><w:name w:val="Rtl"/><w:tblPr><w:bidiVisual/></w:tblPr></w:style>"#,
        "</w:styles>"
    );
    const OFF: &str = r#"<w:bidiVisual w:val="0"/>"#;
    const HEIGHT: &str = r#"<w:trPr><w:trHeight w:val="400"/></w:trPr>"#;
    let table = |own: &str| {
        format!(
            r#"<w:tbl><w:tblPr><w:tblStyle w:val="Rtl"/>{own}<w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>{}</w:tbl><w:p/>"#,
            row(HEIGHT, "a", "b")
        )
    };
    let source = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{}{}<w:sectPr/></w:body></w:document>"#,
        table(OFF),
        table("")
    );
    let archive = read_docx(&build_styled_docx(STYLES, &source)).context("step 74: read")?;
    let doc = &archive.document;
    let rtl = |doc: &DocumentTree| -> Vec<bool> {
        doc.blocks
            .iter()
            .filter_map(Block::as_table)
            .map(|t| doc.table_is_bidi_visual(t))
            .collect()
    };
    if rtl(doc) != [false, true] {
        bail!("step 74a: read {:?}", rtl(doc));
    }
    for (xml, _) in save("step 74a", &archive, doc)? {
        if xml != source {
            bail!("step 74a: a zero-edit save changed the part\n{xml}");
        }
    }

    let deleted = doc.tracked_delete_row(BlockPath::top(0), 0, REVIEWER, REVIEW_DATE);
    for (xml, _) in save("step 74b", &archive, &deleted)? {
        if !xml.contains(r#"<w:trPr><w:trHeight w:val="400"/><w:del "#) || xml.contains("hRule") {
            bail!("step 74b: the row height was respelled\n{xml}");
        }
    }

    let mut edited = doc.clone();
    let first = edited.blocks[0].as_table_mut().context("table")?;
    first.props.alignment = Some(engine::Alignment::Center);
    first.dirty = true;
    let edited = edited.set_table_bidi_visual(BlockPath::top(2), false);
    for (xml, reread) in save("step 74c", &archive, &edited)? {
        if xml.matches(OFF).count() != 2 || rtl(&reread) != [false, false] {
            bail!("step 74c: saved {:?}\n{xml}", rtl(&reread));
        }
    }
    println!(
        "[roundtrip] step 74 OK — an explicit bidiVisual OFF overrides the table style and survives; a tracked row deletion keeps a bare trHeight"
    );
    Ok(())
}
