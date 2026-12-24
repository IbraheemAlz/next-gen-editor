//! Steps 105-109 — issues #803 / #765 / #746 / #825: what a list shows, and
//! what a list edit writes to `word/numbering.xml`.

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::numbering::ListSynthesisKind::{self, Bullet, Number};
use engine::{BlockPath, DocumentTree, LogicalPos, PageNumFormat};
use format_docx::test_fixtures::{
    RICH_NUMBERING_XML, SHARED_ABSTRACT_ITEMS, docx_with_body, list_document, rich_numbering_docx,
    shared_abstract_docx, symbol_bullets_docx, web_numbering_docx, web_numbering_xml,
};
use format_docx::{DocxArchive, save_docx, write_docx};

const NUMBERING: &str = "word/numbering.xml";

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn toggled(doc: &DocumentTree, block: u32, kind: ListSynthesisKind) -> DocumentTree {
    doc.toggle_list_on_range(at(block), at(block), kind)
}

/// The markers of the body's paragraphs, `-` for none.
fn markers(doc: &DocumentTree) -> String {
    let paragraphs = doc.blocks.iter().filter_map(|b| b.as_paragraph());
    paragraphs
        .map(|p| p.resolved_marker.as_deref().unwrap_or("-"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Save `doc` on both paths and re-read it: the package is well-formed and
/// shows what the editor showed. Its bytes and its numbering part.
fn saved(archive: &DocxArchive, doc: &DocumentTree) -> Result<(Vec<u8>, Option<String>)> {
    let bytes = write_docx(archive, doc).context("write")?;
    if save_docx(doc).context("save")? != bytes {
        bail!("the two save paths differ");
    }
    assert_document_xml_well_formed(&bytes)?;
    let back = read_docx(&bytes).context("re-read")?;
    if markers(&back.document) != markers(doc) {
        bail!(
            "shown {:?}, saved as {:?}",
            markers(doc),
            markers(&back.document)
        );
    }
    let part = entry_bytes(&back, NUMBERING)
        .map(|b| String::from_utf8(b.to_vec()))
        .transpose()?;
    Ok((bytes, part))
}

/// `saved` is `source` with something added in front of `first` and in front
/// of `second`, and not a byte else. The two additions.
fn added<'a>(
    source: &str,
    saved: &'a str,
    first: &str,
    second: &str,
) -> Result<(&'a str, &'a str)> {
    let a = source.find(first).context("first place")?;
    let b = source.find(second).context("second place")?;
    let (head, middle, tail) = (&source[..a], &source[a..b], &source[b..]);
    let rest = saved.strip_prefix(head).context("the head changed")?;
    let rest = rest.strip_suffix(tail).context("the tail changed")?;
    rest.split_once(middle).context("the middle changed")
}

/// Step 105 — issue #803: two numbered lists made in the editor. Word counts
/// per `<w:abstractNum>`, so each has one of its own.
///
/// a. In a new document and in an opened one: `1. 2. - 1. 2. -`.
/// b. The first list goes on where it was after the second one.
pub(super) fn run_two_new_lists_roundtrip() -> Result<()> {
    let opened = read_docx(&docx_with_body(
        &"<w:p><w:r><w:t>item</w:t></w:r></w:p>".repeat(6),
    ))?;
    let mut typed = DocumentTree::from_text("item");
    for block in 0..5 {
        typed = typed.split_paragraph(LogicalPos::new(BlockPath::top(block), 4));
        typed = typed.insert_text(at(block + 1), "item");
    }
    let blank = read_docx(&format_docx::writer::build_minimal_docx(&typed)?)?;
    for (what, archive) in [("a new", &blank), ("an opened", &opened)] {
        let two = archive
            .document
            .toggle_list_on_range(at(0), at(1), Number)
            .toggle_list_on_range(at(3), at(4), Number);
        if markers(&two) != "1. 2. - 1. 2. -" {
            bail!("step 105a: {what} document shows {}", markers(&two));
        }
        let (bytes, part) = saved(archive, &two).with_context(|| format!("step 105a: {what}"))?;
        let part = part.context("step 105a: no numbering part")?;
        let definitions = part.matches("<w:abstractNum ").count();
        let nums = part.matches("<w:num ").count();
        if (definitions, nums) != (2, 2) {
            bail!("step 105a: {definitions} definitions, {nums} nums\n{part}");
        }
        /* Joining the last paragraph to the FIRST list: its count is its
        own, whatever stands between. */
        let first = two.nth_paragraph(0).and_then(|p| p.list_item);
        let back = read_docx(&bytes)?;
        let first = first.context("step 105b: a list")?;
        let (resumed, _) =
            back.document
                .toggle_list_on_range_joining(at(5), at(5), Number, Some(first.num_id));
        let resumed = resumed.context("step 105b: nothing toggled")?;
        if markers(&resumed) != "1. 2. - 1. 2. 3." {
            bail!("step 105b: {what}: {}", markers(&resumed));
        }
        saved(&back, &resumed).with_context(|| format!("step 105b: {what}"))?;
    }
    println!("[roundtrip] step 105 OK — two new numbered lists are two definitions, each from 1");
    Ok(())
}

/// Step 106 — issue #803: a source document whose nums share a definition,
/// with and without start overrides, against the markers Word drew.
///
/// a. The markers on open; a zero-edit save is byte-identical.
/// b. An edit in the middle of the lists keeps Word's count, and the save
///    re-reads to it; the numbering part keeps its bytes.
pub(super) fn run_shared_abstract_roundtrip() -> Result<()> {
    let fixture = shared_abstract_docx();
    let archive = read_docx(&fixture).context("step 106: read")?;
    let doc = &archive.document;
    let mut want: Vec<&str> = SHARED_ABSTRACT_ITEMS.iter().map(|(_, _, m)| *m).collect();
    want.push("-");
    if markers(doc) != want.join(" ") {
        bail!("step 106a: {}\nWord:      {}", markers(doc), want.join(" "));
    }
    let (bytes, part) = saved(&archive, doc).context("step 106a")?;
    if extract_doc_xml(&bytes)? != extract_doc_xml(&fixture)? {
        bail!("step 106a: a zero-edit save changed document.xml");
    }
    /* One more item of num 1 at the top: the nums that share its definition
    go on from it, the overridden starts stay. */
    let edited = doc.split_paragraph(at(0));
    let mut moved = vec![
        "1.", "2.", "3.", "4.", "5.", "1.", "2.", "3.", "4.", "7.", "8.",
    ];
    moved.extend(&want[10..]);
    if markers(&edited) != moved.join(" ") {
        bail!("step 106b: {}", markers(&edited));
    }
    let (_, after) = saved(&archive, &edited).context("step 106b")?;
    if after != part {
        bail!("step 106b: typing in a list touched numbering.xml");
    }
    println!("[roundtrip] step 106 OK — nums over one definition count as Word draws them");
    Ok(())
}

/// Step 107 — issue #765: list edits in a numbering part Word wrote, with
/// everything a level can hold, in the spelling of desktop Word and of Word
/// for the web.
///
/// a. A new list is a pure insertion of one definition and one num.
/// b. "Restart at 1" is a pure insertion of one num.
/// c. Moving a list changes the `w:left` of its levels and nothing else.
/// d. A new list beside bullets in a symbol face leaves theirs alone.
pub(super) fn run_numbering_patch_roundtrip() -> Result<()> {
    for (spelling, package, source, after_nums) in [
        (
            "desktop",
            rich_numbering_docx(),
            RICH_NUMBERING_XML.to_owned(),
            "<w:numIdMacAtCleanup",
        ),
        (
            "web",
            web_numbering_docx(),
            web_numbering_xml(),
            "</w:numbering>",
        ),
    ] {
        let archive = read_docx(&package).with_context(|| format!("step 107: {spelling}"))?;
        let doc = &archive.document;
        let edit = |doc: &DocumentTree, step: &str| -> Result<String> {
            let (bytes, part) =
                saved(&archive, doc).with_context(|| format!("step 107{step}: {spelling}"))?;
            format_docx::check_part_xml_well_formed(&bytes, NUMBERING)
                .with_context(|| format!("step 107{step}: {spelling}"))?;
            part.context("a numbering part")
        };

        let part = edit(&toggled(doc, 7, Number), "a")?;
        let (definition, num) = added(&source, &part, "<w:num ", after_nums)
            .with_context(|| format!("step 107a: {spelling}\n{part}"))?;
        let one = |text: &str, tag: &str| {
            text.starts_with(&format!("<{tag} "))
                && text.ends_with(&format!("</{tag}>"))
                && text.matches(&format!("<{tag} ")).count() == 1
        };
        if !one(definition, "w:abstractNum") || !one(num, "w:num") {
            bail!("step 107a: {spelling}: added {definition}\n{num}");
        }

        let restarted = doc
            .restart_numbering_at(&BlockPath::top(1))
            .or_else(|| doc.restart_numbering_at(&BlockPath::top(2)));
        if let Some(restarted) = restarted {
            bail!(
                "step 107b: the first item of a level restarts: {}",
                markers(&restarted)
            );
        }
        let twice = doc.split_paragraph(at(2));
        let restarted = twice
            .restart_numbering_at(&BlockPath::top(3))
            .context("step 107b: nothing to restart")?;
        let part = edit(&restarted, "b")?;
        let (none, num) = added(&source, &part, "<w:num ", after_nums)
            .with_context(|| format!("step 107b: {spelling}\n{part}"))?;
        if !none.is_empty() || !one(num, "w:num") || !num.contains("<w:startOverride") {
            bail!("step 107b: {spelling}: added {none}{num}");
        }

        let moved = doc
            .shift_list_indent_at(&BlockPath::top(4), 1)
            .context("step 107c: nothing moves")?;
        let part = edit(&moved, "c")?;
        let but_the_indents = |xml: &str| -> String {
            xml.split(" w:left=\"")
                .enumerate()
                .map(|(i, s)| match i {
                    0 => s,
                    _ => s.trim_start_matches(|c: char| c.is_ascii_digit()),
                })
                .collect()
        };
        /* A re-written `<w:ind>` is spelled the writer's way. */
        let part = part.replace("\"/>", "\" />");
        let source = source.replace("\"/>", "\" />");
        if part == source || but_the_indents(&part) != but_the_indents(&source) {
            bail!("step 107c: {spelling}: more than the indents changed\n{part}");
        }
    }
    /* Issue #730's document: bullets that are codes of a symbol face. */
    let archive = read_docx(&symbol_bullets_docx()).context("step 107d: read")?;
    let source = entry_bytes(&archive, NUMBERING).context("step 107d: its part")?;
    let source = String::from_utf8(source.to_vec())?;
    let numbered = toggled(&archive.document, 6, Number);
    let part = saved(&archive, &numbered).context("step 107d")?.1;
    let part = part.context("step 107d: a numbering part")?;
    added(&source, &part, "<w:num ", "</w:numbering>")
        .with_context(|| format!("step 107d:\n{part}"))?;
    println!(
        "[roundtrip] step 107 OK — a list edit adds to Word's numbering part, or moves its indents"
    );
    Ok(())
}

/// Step 108 — issue #746: a list switched on and off leaves nothing: the
/// package is the one an untouched save writes, but for the definition of
/// "List Paragraph" (#932), which Word leaves in the file too.
pub(super) fn run_unused_nums_roundtrip() -> Result<()> {
    let plain = docx_with_body("<w:p><w:r><w:t>one</w:t></w:r></w:p>");
    for (what, package, block) in [
        ("a package with lists", rich_numbering_docx(), 7),
        ("a package without", plain, 0),
    ] {
        let archive = read_docx(&package)?;
        let untouched = write_docx(&archive, &archive.document)?;
        let mut doc = archive.document.clone();
        for kind in [Number, Bullet, Number] {
            doc = toggled(&doc, block, kind);
        }
        if saved(&archive, &doc)?.0 == untouched {
            bail!("step 108: {what}: the list was not saved");
        }
        let mut off = doc.clear_list_item_on_range(at(block), at(block));
        off.styles.clone_from(&archive.document.styles);
        off.char_styles.clone_from(&archive.document.char_styles);
        off.styles_dirty = archive.document.styles_dirty;
        if saved(&archive, &off)?.0 != untouched {
            bail!("step 108: {what}: a list switched off again left something behind");
        }
    }
    println!("[roundtrip] step 108 OK — a list switched on and off leaves the package as it was");
    Ok(())
}

/// Step 109 — issue #825: one spelling of a counter for list markers, page
/// numbers and note marks.
///
/// a. A 30-item lettered list keeps its markers when it is edited, saved
///    and re-read (`bb` used to become `ab`).
/// b. A page setup change keeps a page number format the editor has no
///    button for.
pub(super) fn run_counter_formats_roundtrip() -> Result<()> {
    let numbering = "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"lowerLetter\"/>\
        <w:lvlText w:val=\"%1\"/></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>";
    let item = "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>\
        <w:r><w:t>item</w:t></w:r></w:p>";
    let archive = read_docx(&list_document(&item.repeat(29), numbering))?;
    let mut letters: Vec<String> = (b'a'..=b'z').map(|c| char::from(c).to_string()).collect();
    letters.extend(["aa", "bb", "cc"].map(str::to_owned));
    if markers(&archive.document) != letters.join(" ") {
        bail!("step 109a: opened as {}", markers(&archive.document));
    }
    let longer = archive.document.split_paragraph(at(0));
    letters.push("dd".into());
    if markers(&longer) != letters.join(" ") {
        bail!("step 109a: edited to {}", markers(&longer));
    }
    saved(&archive, &longer).context("step 109a")?;

    for format in [
        PageNumFormat::from_token("arabicAbjad"),
        PageNumFormat::from_token("numberInDash"),
        PageNumFormat::from_token("hindiVowels"),
    ] {
        let token = format.token();
        let body = format!(
            "<w:p><w:pPr><w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgNumType w:fmt=\"{token}\"/></w:sectPr></w:pPr>\
             <w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>"
        );
        let archive = read_docx(&docx_with_body(&body))?;
        let turned = archive.document.set_section_orientation_at(at(0), true);
        let (bytes, _) = saved(&archive, &turned).context("step 109b")?;
        let xml = String::from_utf8(extract_doc_xml(&bytes)?)?;
        if !xml.contains(&format!("<w:pgNumType w:fmt=\"{token}\"/>")) || !xml.contains("landscape")
        {
            bail!("step 109b: {token} was lost\n{xml}");
        }
    }
    println!(
        "[roundtrip] step 109 OK — a counter is spelled one way, and its format survives a save"
    );
    Ok(())
}
