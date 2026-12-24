//! Steps 210-213 — issue #860: page colour, watermarks and horizontal lines.
//!
//! What each command changes in the package is only its own markup:
//! `<w:background>` and `<w:displayBackgroundShape/>`, the watermark's run in
//! the header parts (with one for each kind of page a section has none for),
//! one run with the line's `<w:pict>`.

use super::{assert_document_xml_well_formed, read_docx, zip_entries};
use anyhow::{Context, Result, bail, ensure};
use engine::horizontal_line::HorizontalLine;
use engine::watermark::{WATERMARK_DIAGONAL, Watermark};
use engine::{Block, BlockPath, DocumentTree, InlineKind, LogicalPos};
use format_docx::test_fixtures::{HORIZONTAL_LINES, page_marks_docx};
use std::collections::BTreeMap;

type Parts = BTreeMap<String, String>;

fn parts(docx: &[u8]) -> Result<Parts> {
    let text = |b: Vec<u8>| String::from_utf8(b).context("a part is no text");
    zip_entries(docx)?
        .into_iter()
        .map(|(name, bytes)| Ok((name, text(bytes)?)))
        .collect()
}

/// `doc` saved on both paths.
fn save(step: &str, archive: &format_docx::DocxArchive, doc: &DocumentTree) -> Result<[Parts; 2]> {
    let one = |bytes: Vec<u8>| -> Result<Parts> {
        assert_document_xml_well_formed(&bytes).with_context(|| step.to_string())?;
        parts(&bytes)
    };
    Ok([
        one(format_docx::write_docx(archive, doc).with_context(|| format!("{step} write"))?)?,
        one(format_docx::save_docx(doc).with_context(|| format!("{step} ui save"))?)?,
    ])
}

/// The names of the parts that are not the same in both packages.
fn changed(a: &Parts, b: &Parts) -> Vec<String> {
    let names: std::collections::BTreeSet<_> = a.keys().chain(b.keys()).collect();
    names
        .into_iter()
        .filter(|n| a.get(*n) != b.get(*n))
        .cloned()
        .collect()
}

/// `xml` without what stands between the first `open` and the next `close`.
fn without(xml: &str, open: &str, close: &str) -> String {
    let Some(at) = xml.find(open) else {
        return xml.to_string();
    };
    let end = xml[at..]
        .find(close)
        .map_or(xml.len(), |i| at + i + close.len());
    format!("{}{}", &xml[..at], &xml[end..])
}

/// `xml` without the elements that name the headers of a section.
fn without_header_references(xml: &str) -> String {
    let mut pieces = xml.split("<w:headerReference ");
    let mut out = pieces.next().unwrap_or_default().to_string();
    for piece in pieces {
        out.push_str(piece.split_once("/>").map_or("", |(_, rest)| rest));
    }
    out
}

pub(crate) fn run_page_marks_roundtrip() -> Result<()> {
    let bytes = page_marks_docx();
    let source = parts(&bytes)?;
    let archive = read_docx(&bytes).context("step 210: read")?;
    let doc = &archive.document;

    /* 210 — nothing changes without an edit; typing beside each line keeps
    its `<w:pict>` byte for byte. */
    for saved in save("step 210", &archive, doc)? {
        ensure!(
            changed(&source, &saved).is_empty(),
            "step 210: a save without an edit changed {:?}",
            changed(&source, &saved)
        );
    }
    let mut typed = doc.clone();
    for i in 0..HORIZONTAL_LINES.len() as u32 {
        for offset in [3, 0] {
            let at = LogicalPos {
                path: BlockPath::top(1 + 2 * i),
                offset,
            };
            typed = typed.insert_text(at, "x");
        }
    }
    let picts = |xml: &str| -> Vec<String> {
        xml.split("<w:pict")
            .skip(1)
            .filter_map(|s| s.split("</w:pict>").next().map(str::to_string))
            .collect()
    };
    for saved in save("step 210 typed", &archive, &typed)? {
        ensure!(changed(&source, &saved) == ["word/document.xml"]);
        ensure!(
            picts(&saved["word/document.xml"]) == picts(&source["word/document.xml"]),
            "step 210: a line's markup changed"
        );
    }
    println!("[roundtrip] step 210 OK — no edit, no change; typing beside a line keeps it");

    /* 211 — the page colour: two elements. */
    let blue = doc
        .try_set_page_color(Some([0xDD, 0xEB, 0xF7]), None)
        .context("step 211: no change")?;
    let none = blue
        .try_set_page_color(None, None)
        .context("step 211: clear")?;
    for (doc, want) in [(&blue, Some("DDEBF7")), (&none, None)] {
        for saved in save("step 211", &archive, doc)? {
            let xml = &saved["word/document.xml"];
            let strip = |x: &str| without(x, "<w:background", "/>");
            ensure!(strip(xml) == strip(&source["word/document.xml"]));
            ensure!(want.map_or(!xml.contains("w:background"), |c| {
                xml.contains(&format!("<w:background w:color=\"{c}\"/>"))
            }));
            let (a, b) = (&saved["word/settings.xml"], &source["word/settings.xml"]);
            let strip = |x: &str| without(x, "<w:displayBackgroundShape", "/>");
            ensure!(strip(a) == strip(b), "step 211: settings.xml: {a}");
            let others = changed(&source, &saved);
            ensure!(
                others
                    .iter()
                    .all(|n| n.contains("document.xml") || n.contains("settings.xml")),
                "step 211: {others:?}"
            );
        }
    }
    println!("[roundtrip] step 211 OK — page colour: only <w:background> and its switch change");

    /* 212 — the watermark: one run in each header part. The first section has
    no header for a first page and gets one, as from Word, in the Header style:
    this package has no `styles.xml` to define it, so it gets one too. */
    let mark = Watermark {
        text: "ممنوع النسخ".into(),
        font: "Arial".into(),
        rotation: WATERMARK_DIAGONAL,
        ..Default::default()
    };
    let marked = doc.try_set_watermark(Some(&mark)).context("step 212")?;
    let bare = marked.try_set_watermark(None).context("step 212: remove")?;
    for (doc, text) in [(&marked, Some(mark.text.as_str())), (&bare, None)] {
        for saved in save("step 212", &archive, doc)? {
            let (headers, others): (Vec<_>, Vec<_>) = changed(&source, &saved)
                .into_iter()
                .partition(|n| n.starts_with("word/header"));
            let added: Vec<_> = saved.keys().filter(|n| !source.contains_key(*n)).collect();
            ensure!(
                headers.len() == 4
                    && added == ["word/header4.xml", "word/styles.xml"]
                    && source.keys().all(|n| saved.contains_key(n)),
                "step 212: {headers:?}, new: {added:?}"
            );
            ensure!(
                others
                    == [
                        "[Content_Types].xml",
                        "word/_rels/document.xml.rels",
                        "word/document.xml",
                        "word/styles.xml"
                    ],
                "step 212: {others:?}"
            );
            ensure!(
                saved["word/styles.xml"].contains("w:styleId=\"Header\""),
                "step 212: the new header's style is not defined"
            );
            ensure!(
                without_header_references(&saved["word/document.xml"])
                    == without_header_references(&source["word/document.xml"]),
                "step 212: more than the header references changed"
            );
            for name in headers {
                let xml = &saved[&name];
                let picts = picts(xml);
                match text {
                    Some(t) => ensure!(
                        picts.len() == 1
                            && picts[0].contains("PowerPlusWaterMarkObject")
                            && picts[0].contains(&format!("string=\"{t}\"")),
                        "step 212: {name}: {xml}"
                    ),
                    None => ensure!(picts.is_empty(), "step 212: {name}: {xml}"),
                }
                /* The header's own text stays, the new header has none. */
                let text = |x: &str| {
                    let t = x.split("<w:t xml:space=\"preserve\">").nth(1);
                    t.and_then(|t| t.split('<').next()).map(str::to_string)
                };
                let before = source.get(&name).map(|x| text(x).unwrap_or_default());
                ensure!(before.as_deref() != Some(""), "step 212: {name}");
                ensure!(
                    text(xml).unwrap_or_default() == before.unwrap_or_default(),
                    "step 212: {name}: {xml}"
                );
            }
        }
    }
    println!(
        "[roundtrip] step 212 OK — watermark: one shape per header part, the header text stays"
    );

    /* 213 — a new line in a document whose root declares no VML. */
    let at = LogicalPos {
        path: BlockPath::top(0),
        offset: 4,
    };
    let (lined, _) = DocumentTree::from_text("Text")
        .insert_horizontal_line_at(&at, HorizontalLine::default(), None)
        .context("step 213")?;
    let docx = format_docx::save_docx(&lined).context("step 213: save")?;
    assert_document_xml_well_formed(&docx).context("step 213")?;
    let back = read_docx(&docx).context("step 213: read")?.document;
    let line = back
        .blocks
        .front()
        .and_then(Block::as_paragraph)
        .and_then(|p| p.inline_objects.first());
    match line.map(|o| &o.kind) {
        Some(InlineKind::HorizontalLine(l)) if *l == HorizontalLine::default() => {}
        other => bail!("step 213: the line came back as {other:?}"),
    }
    println!(
        "[roundtrip] step 213 OK — horizontal line: written as Word's rectangle, read back the same"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn page_marks_steps_pass() {
        super::run_page_marks_roundtrip().expect("steps 210-213");
    }
}
