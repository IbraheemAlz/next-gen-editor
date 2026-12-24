//! Steps 260-264 — how a list's numbers look and where they stand, what
//! spells them, and the dates of the document's fields.

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos, SpanStyle};
use format_docx::test_fixtures::{
    LIST_LOOK_TEXTS, LIST_NUMBER_ITEMS, list_numbers_docx, list_numbers_numbering_xml,
};
use format_docx::{DocxArchive, save_docx, write_docx};

const NUMBERING: &str = "word/numbering.xml";

/// A save without an edit holds every part of `package` as it was.
fn untouched_save_is_the_source(package: &[u8]) -> Result<()> {
    let archive = read_docx(package)?;
    let saved = write_docx(&archive, &archive.document)?;
    if extract_doc_xml(&saved)? != extract_doc_xml(package)? {
        bail!("the document part changed");
    }
    let back = read_docx(&saved)?;
    let parts = |a: &DocxArchive| {
        let mut parts = a.other_entries.clone();
        parts.sort();
        parts
    };
    if parts(&back) != parts(&archive) {
        bail!("a part changed");
    }
    Ok(())
}

/// Save `doc` on both paths and re-read it: the lists are the ones the editor
/// holds. Its numbering part.
fn saved_numbering(archive: &DocxArchive, doc: &DocumentTree) -> Result<String> {
    let bytes = write_docx(archive, doc).context("write")?;
    if save_docx(doc).context("save")? != bytes {
        bail!("the two save paths differ");
    }
    assert_document_xml_well_formed(&bytes)?;
    format_docx::check_part_xml_well_formed(&bytes, NUMBERING)?;
    let back = read_docx(&bytes).context("re-read")?;
    let (was, now) = (&doc.numbering, &back.document.numbering);
    if (&was.abstract_nums, &was.num_instances) != (&now.abstract_nums, &now.num_instances) {
        bail!("the lists changed on the way: {was:?}\n{now:?}");
    }
    let part = entry_bytes(&back, NUMBERING).context("a numbering part")?;
    Ok(String::from_utf8(part.to_vec())?)
}

/// `xml` without the numbers of its `w:left` attributes, and how many differ
/// between the two.
fn moved_indents(a: &str, b: &str) -> Option<usize> {
    let split = |xml: &str| -> Vec<String> { xml.split(" w:left=\"").map(String::from).collect() };
    let (a, b) = (split(a), split(b));
    let rest = |s: &str| {
        s.trim_start_matches(|c: char| c.is_ascii_digit())
            .to_string()
    };
    let same = a.len() == b.len()
        && a[0] == b[0]
        && a[1..].iter().zip(&b[1..]).all(|(x, y)| rest(x) == rest(y));
    same.then(|| a.iter().zip(&b).filter(|(x, y)| x != y).count())
}

/// Step 260 — issues #885 / #886: `<w:suff>`, `<w:lvlJc>`, a level's tab
/// stops and its `<w:rPr>` are read into the model and written back by an
/// edit of their level.
///
/// a. A save without an edit is the source, byte for byte.
/// b. Formatting the whole text leaves the lists alone: the numbers follow
///    the paragraph marks.
/// c. Moving a list rewrites the indent of its own level, nothing beside it.
pub(super) fn run_list_look_roundtrip() -> Result<()> {
    let package = list_numbers_docx();
    let source = list_numbers_numbering_xml();
    let archive = read_docx(&package).context("step 260")?;
    let doc = &archive.document;
    untouched_save_is_the_source(&package).context("step 260a")?;

    let last = doc.blocks.len() as u32 - 1;
    let end = LogicalPos::new(BlockPath::top(last), 1);
    let small = SpanStyle {
        font_size: Some(8.0),
        font_size_cs: Some(8.0),
        ..Default::default()
    };
    let formatted = doc.apply_style(LogicalPos::new(BlockPath::top(0), 0), end, small);
    if saved_numbering(&archive, &formatted).context("step 260b")? != source {
        bail!("step 260b: formatting the text changed the lists");
    }

    /* One item of every list, the looks' three among them. */
    let looks = LIST_NUMBER_ITEMS.len() as u32;
    let mut items: Vec<u32> = Vec::new();
    for (i, item) in (0..).zip(LIST_NUMBER_ITEMS.iter()) {
        if !items
            .iter()
            .any(|&k| LIST_NUMBER_ITEMS[k as usize].num_id == item.num_id)
        {
            items.push(i);
        }
    }
    items.extend([looks, looks + 2, looks + LIST_LOOK_TEXTS.len() as u32 - 1]);
    for item in items {
        let moved = doc
            .shift_list_indent_at(&BlockPath::top(item), 1)
            .with_context(|| format!("step 260c: item {item} does not move"))?;
        let part =
            saved_numbering(&archive, &moved).with_context(|| format!("step 260c: item {item}"))?;
        /* A level without an indent gets one. */
        if part.replace("<w:pPr><w:ind w:start=\"360\"/></w:pPr>", "") == source {
            continue;
        }
        /* A re-written `<w:ind>` is spelled the writer's way. */
        let spelled = |xml: &str| xml.replace("\"/>", "\" />");
        match moved_indents(&spelled(&source), &spelled(&part)) {
            Some(changed) if changed > 0 => {}
            _ => bail!("step 260c: item {item}: more than the indents changed\n{part}"),
        }
    }
    println!("[roundtrip] step 260 OK — the look and the place of a list's numbers survive edits");
    Ok(())
}
