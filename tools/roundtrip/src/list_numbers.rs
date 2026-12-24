//! Steps 260-264 — how a list's numbers look and where they stand, what
//! spells them, and the dates of the document's fields.

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::numbering::ListSynthesisKind;
use engine::{BlockPath, DocumentTree, LogicalPos, SpanStyle};
use format_docx::test_fixtures::{
    LIST_FORMAT_ITEMS, LIST_LOOK_TEXTS, LIST_NUMBER_ITEMS, LIST_STYLE_LINK_ITEMS,
    LIST_STYLE_LINK_NUMBERING_XML, list_formats_docx, list_formats_numbering_xml,
    list_numbers_docx, list_numbers_numbering_xml, list_style_link_docx,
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

/// The numbers `doc` shows, one per paragraph of its body.
fn markers(doc: &DocumentTree) -> Vec<Option<String>> {
    let paragraphs = doc.blocks.iter().filter_map(|b| b.as_paragraph());
    paragraphs.map(|p| p.resolved_marker.clone()).collect()
}

/// [`saved_numbering`], and the re-read document shows the same numbers.
fn saved_with_its_numbers(archive: &DocxArchive, doc: &DocumentTree) -> Result<String> {
    let part = saved_numbering(archive, doc)?;
    let back = read_docx(&write_docx(archive, doc)?)?;
    let (was, now) = (markers(doc), markers(&back.document));
    if was != now {
        bail!("the numbers changed on the way: {was:?} {now:?}");
    }
    Ok(part)
}

/// Step 261 — issue #887: a list made with a Word list style
/// (`<w:numStyleLink>`) shows the style's numbers.
///
/// a. They are there when the file is opened; a save without an edit is the
///    source, byte for byte.
/// b. Enter in the list, and a list toggled beside it, leave both definitions
///    of the style alone.
/// c. Restarting the list and moving it write into nums, never into a
///    definition.
pub(super) fn run_list_style_link_roundtrip() -> Result<()> {
    let package = list_style_link_docx();
    let source = LIST_STYLE_LINK_NUMBERING_XML;
    let archive = read_docx(&package).context("step 261")?;
    let doc = &archive.document;
    let shown = LIST_STYLE_LINK_ITEMS.map(|(_, _, marker)| marker.map(String::from));
    if markers(doc) != shown {
        bail!("step 261a: {:?}", markers(doc));
    }
    untouched_save_is_the_source(&package).context("step 261a")?;

    let at = |i: u32| LogicalPos::new(BlockPath::top(i), 0);
    let split = doc.split_paragraph(at(1)).with_list_markers_refreshed();
    if saved_with_its_numbers(&archive, &split).context("step 261b: Enter")? != source {
        bail!("step 261b: Enter changed the lists");
    }
    let bullet = ListSynthesisKind::Bullet;
    let toggled = doc.toggle_list_on_range(at(7), at(7), bullet);
    let restarted = doc
        .restart_numbering_at(&BlockPath::top(3))
        .context("step 261c: no restart")?;
    let moved = doc
        .shift_list_indent_at(&BlockPath::top(0), 1)
        .context("step 261c: no move")?;
    for (what, edited) in [
        ("a toggle", toggled),
        ("a restart", restarted),
        ("a move", moved),
    ] {
        let part = saved_with_its_numbers(&archive, &edited).with_context(|| what)?;
        let definitions = |xml: &str| -> Vec<String> {
            let nums = xml.find("<w:num ").unwrap_or(xml.len());
            let all = xml[..nums].split("<w:abstractNum ").map(String::from);
            all.take(6).collect()
        };
        if part == source || definitions(&part) != definitions(source) {
            bail!("step 261: {what} changed a definition\n{part}");
        }
    }
    println!("[roundtrip] step 261 OK — a list made with a Word list style keeps its numbers");
    Ok(())
}

/// Step 262 (issue #889): number formats beyond the decimals.
///
/// a. Every item shows its number in its format and language, and a save
///    without an edit writes the source part.
/// b. Enter in the list with a pattern of its own (`001, 002, …`) changes no
///    definition; moving that list keeps the pattern and its fallback.
pub(super) fn run_list_formats_roundtrip() -> Result<()> {
    let package = list_formats_docx();
    let source = list_formats_numbering_xml();
    let archive = read_docx(&package).context("step 262")?;
    let doc = &archive.document;
    let shown = LIST_FORMAT_ITEMS.map(|(_, _, marker)| Some(marker.to_owned()));
    if markers(doc) != shown {
        bail!("step 262a: {:?}", markers(doc));
    }
    untouched_save_is_the_source(&package).context("step 262a")?;
    let at = LogicalPos::new(BlockPath::top(0), 0);
    let split = doc.split_paragraph(at).with_list_markers_refreshed();
    if saved_with_its_numbers(&archive, &split).context("step 262b: Enter")? != source {
        bail!("step 262b: Enter changed the lists");
    }
    let moved = doc
        .shift_list_indent_at(&BlockPath::top(0), 1)
        .context("step 262b: no move")?;
    let part = saved_with_its_numbers(&archive, &moved).context("step 262b: a move")?;
    if !part.contains("w:format=\"001, 002, 003, ...\"/></mc:Choice><mc:Fallback>") {
        bail!("step 262b: the move lost the pattern\n{part}");
    }
    println!("[roundtrip] step 262 OK — lists count in every number format, also in words");
    Ok(())
}
