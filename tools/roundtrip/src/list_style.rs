//! Step 70 — issues #630 / #451 / #432 on `list_style_numbering.docx`
//! (`format_docx::test_fixtures::list_style_numbering_docx`): a STYLE's
//! `<w:numPr>` binds its paragraphs' list (on read and on `ApplyStyle`),
//! only a paragraph's OWN `<w:numPr>` is written to `document.xml`, a
//! changed binding keeps the tracked numbering change, a style's binding
//! is written back to `styles.xml`, and borders the border command sets
//! survive a restyle.

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{
    BlockPath, BorderStroke, BorderStyle, CellBorders, DocumentTree, ListItem, LogicalPos,
    ParaProperties,
};
use format_docx::test_fixtures::{
    LIST_LEVEL_BODY, LIST_STYLE_NUMBERING_XML, LIST_STYLE_STYLES_XML, LIST_STYLE_TEXTS,
    list_level_docx, list_style_numbering_docx,
};
use format_docx::write_docx;

fn at(block: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset: 0,
    }
}

fn lists(doc: &DocumentTree) -> Vec<Option<ListItem>> {
    (0..LIST_STYLE_TEXTS.len() as u32)
        .filter_map(|i| doc.nth_paragraph(i))
        .map(|p| p.list_item)
        .collect()
}

fn doc_xml(bytes: &[u8]) -> Result<String> {
    String::from_utf8(extract_doc_xml(bytes)?).context("utf8 document.xml")
}

fn styles_xml(bytes: &[u8]) -> Result<String> {
    let back = read_docx(bytes).context("re-read")?;
    Ok(String::from_utf8(
        entry_bytes(&back, "word/styles.xml")
            .context("styles.xml")?
            .to_vec(),
    )?)
}

/// a. On read, `Heading1` / `ListBullet` paragraphs are in their style's
///    list, the direct `<w:numPr>` paragraph in its own; an untouched save
///    is byte-identical (`document.xml`, `styles.xml`, `numbering.xml`).
/// b. `ApplyStyle ListBullet` binds the bullet list at once; the save adds
///    exactly `<w:pPr><w:pStyle w:val="ListBullet"/></w:pPr>` (no direct
///    `<w:numPr>`) and the re-read is in the same list.
/// c. A list-level change rewrites exactly the `<w:ilvl>` value of the
///    paragraph's own `<w:numPr>`: its `<w:numberingChange>` and tracked
///    `<w:ins>` stay.
/// d. A changed style binding rewrites exactly that style's `<w:numId>`.
/// e. A bottom border set by the command and an `ApplyStyle` after it:
///    the `<w:pBdr>` is written and re-reads.
pub(super) fn run_list_style_roundtrip() -> Result<()> {
    let fixture = list_style_numbering_docx();
    let archive = read_docx(&fixture).context("read list-style fixture")?;
    let doc = &archive.document;
    let item = |num_id, ilvl| Some(ListItem { num_id, ilvl });
    let want = vec![None, item(1, 0), item(2, 0), item(2, 0), None, None];
    if lists(doc) != want {
        bail!("style list bindings not applied on read: {:?}", lists(doc));
    }
    let source = doc_xml(&fixture)?;
    let untouched = write_docx(&archive, doc).context("untouched save")?;
    if doc_xml(&untouched)? != source
        || styles_xml(&untouched)? != LIST_STYLE_STYLES_XML
        || entry_bytes(&read_docx(&untouched)?, "word/numbering.xml")
            != Some(LIST_STYLE_NUMBERING_XML.as_bytes())
    {
        bail!("untouched list-style document drifted");
    }
    println!("[roundtrip] step 70a OK — style numPr binds on read; untouched save byte-identical");

    let styled = doc.set_paragraph_style(at(0), at(0), Some("ListBullet".into()));
    if styled.nth_paragraph(0).and_then(|p| p.list_item) != item(2, 0) {
        bail!("ApplyStyle ListBullet did not bind the bullet list");
    }
    let bytes = write_docx(&archive, &styled).context("write ApplyStyle")?;
    assert_document_xml_well_formed(&bytes).context("ApplyStyle .docx")?;
    let expected = source.replacen(
        "<w:p><w:r><w:t xml:space=\"preserve\">Introduction",
        "<w:p><w:pPr><w:pStyle w:val=\"ListBullet\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Introduction",
        1,
    );
    if doc_xml(&bytes)? != expected {
        bail!(
            "ApplyStyle is not a pure <w:pStyle> insertion:\n{}",
            doc_xml(&bytes)?
        );
    }
    if lists(&read_docx(&bytes)?.document) != lists(&styled) {
        bail!("the re-read lost the style's list");
    }
    println!(
        "[roundtrip] step 70b OK — ApplyStyle ListBullet binds at once; only <w:pStyle> is written"
    );

    let deeper = doc.change_list_level_on_range(at(2), at(2), 1);
    let bytes = write_docx(&archive, &deeper).context("write ChangeListLevel")?;
    let expected = source.replacen(
        "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/><w:numberingChange",
        "<w:numPr><w:ilvl w:val=\"1\"/><w:numId w:val=\"2\"/><w:numberingChange",
        1,
    );
    if doc_xml(&bytes)? != expected {
        bail!(
            "a level change rewrote more than <w:ilvl> (tracked numbering change lost?):\n{}",
            doc_xml(&bytes)?
        );
    }
    if read_docx(&bytes)?
        .document
        .nth_paragraph(2)
        .and_then(|p| p.list_item)
        != item(2, 1)
    {
        bail!("the re-read lost the new level");
    }
    println!(
        "[roundtrip] step 70c OK — a level change rewrites only <w:ilvl>; <w:ins> / <w:numberingChange> kept"
    );

    let rebound = doc.modify_style(
        "ListBullet",
        Some(ParaProperties {
            list_item: item(1, 0).map(Into::into),
            ..Default::default()
        }),
        None,
        None,
        None,
    );
    let bytes = write_docx(&archive, &rebound).context("write ModifyStyle")?;
    let expected = LIST_STYLE_STYLES_XML.replacen(
        "<w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr><w:contextualSpacing/>",
        "<w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr><w:contextualSpacing/>",
        1,
    );
    if styles_xml(&bytes)? != expected {
        bail!(
            "ModifyStyle rewrote more than ListBullet's <w:numId>:\n{}",
            styles_xml(&bytes)?
        );
    }
    if lists(&read_docx(&bytes)?.document) != lists(&rebound) {
        bail!("the re-read lost the style's new list");
    }
    println!(
        "[roundtrip] step 70d OK — a style's changed list binding rewrites only its <w:numId>"
    );

    let mut rule = CellBorders {
        bottom: Some(BorderStroke {
            style: BorderStyle::Single,
            size_eighth_pt: 8,
            color: Some([0, 0, 0, 255]),
            ..Default::default()
        }),
        ..Default::default()
    };
    let bordered = doc
        .set_paragraph_borders(at(4), at(4), Some(rule.clone()))
        .set_paragraph_style(at(4), at(4), Some("Heading1".into()));
    let bytes = write_docx(&archive, &bordered).context("write borders")?;
    assert_document_xml_well_formed(&bytes).context("borders .docx")?;
    /* Issue #648 — a new edge takes the distance Word's dialog writes. */
    if let Some(bottom) = rule.bottom.as_mut() {
        bottom.space_pt = Some(1);
    }
    if !doc_xml(&bytes)?.contains(
        "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"1\" w:color=\"000000\"/></w:pBdr>",
    ) {
        bail!(
            "the command's border was not written:\n{}",
            doc_xml(&bytes)?
        );
    }
    let back = read_docx(&bytes)?.document;
    if back.nth_paragraph(4).and_then(|p| p.props.borders.clone()) != Some(rule) {
        bail!("the border did not re-read");
    }
    println!("[roundtrip] step 70e OK — a command border survives ApplyStyle and re-reads");
    Ok(())
}

/// Step 75 — issue #651 on `format_docx::test_fixtures::list_level_docx`: a
/// `<w:numPr>` that holds only `<w:ilvl>` (a paragraph's, a style's) moves
/// within the list its style chain names.
///
/// a. The markers are the level's; a zero-edit save is byte-identical.
/// b. Typing in every item keeps each `<w:numPr>` a level alone, a level changed
///    to the one of the style leaves none (issue #1199), and the re-read is in
///    the same lists.
pub(super) fn run_list_level_roundtrip() -> Result<()> {
    let fixture = list_level_docx();
    let archive = read_docx(&fixture).context("step 75: read")?;
    let doc = &archive.document;
    let markers = |doc: &DocumentTree| -> Vec<(Option<ListItem>, Option<String>)> {
        (0..5)
            .filter_map(|i| doc.nth_paragraph(i))
            .map(|p| (p.list_item, p.resolved_marker.clone()))
            .collect()
    };
    let at_level = |ilvl, marker: &str| (Some(ListItem { num_id: 2, ilvl }), Some(marker.into()));
    let want = vec![
        at_level(0, "\u{2022}"),
        at_level(1, "o"),
        at_level(1, "o"),
        at_level(0, "\u{2022}"),
        (None, None),
    ];
    if markers(doc) != want {
        bail!("step 75a: read {:?}", markers(doc));
    }
    if doc_xml(&write_docx(&archive, doc)?)? != doc_xml(&fixture)? {
        bail!("step 75a: a zero-edit save changed the part");
    }
    let mut typed = doc.clone();
    for i in 0..5 {
        typed = typed.insert_text(at(i), "+");
    }
    let promoted = typed.change_list_level_on_range(at(1), at(1), -1);
    let mut promoted_want = want.clone();
    promoted_want[1] = at_level(0, "\u{2022}");
    for (doc, want, body) in [
        (&typed, &want, LIST_LEVEL_BODY.to_string()),
        (
            &promoted,
            &promoted_want,
            LIST_LEVEL_BODY.replacen(r#"<w:numPr><w:ilvl w:val="1"/></w:numPr>"#, "", 1),
        ),
    ] {
        let bytes = write_docx(&archive, doc)?;
        assert_document_xml_well_formed(&bytes)?;
        let want_body = body.replace(r#"xml:space="preserve">"#, r#"xml:space="preserve">+"#);
        let xml = doc_xml(&bytes)?;
        if !xml.contains(&want_body) {
            bail!("step 75b: a numPr was respelled\n{xml}");
        }
        if markers(&read_docx(&bytes)?.document) != *want {
            bail!(
                "step 75b: re-read {:?}",
                markers(&read_docx(&bytes)?.document)
            );
        }
    }
    println!(
        "[roundtrip] step 75 OK — a numPr with only a level moves within its style's list, stays a level alone, and goes with a level of its own"
    );
    Ok(())
}
