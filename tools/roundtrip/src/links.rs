//! Links made, typed beside and removed in every kind of story (issues #846 /
//! #285 / #164): edit → both save paths → re-read.

use super::note_containers::build_note_containers_docx;
use super::{assert_document_xml_well_formed, read_docx};
use anyhow::{Context, Result, ensure};
use engine::{BlockPath, DocumentTree, LinkEdit, LinkScope, LogicalPos, NoteKind};
use engine::{ParagraphLink, StoryRef, StoryRoot};

const BODY_RELS: &str = "word/_rels/document.xml.rels";

fn part(bytes: &[u8], name: &str) -> Result<String> {
    use std::io::Read;
    let mut package = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut out = String::new();
    let mut entry = package.by_name(name).with_context(|| name.to_string())?;
    entry.read_to_string(&mut out)?;
    Ok(out)
}

/// `edit` applied to the story at `at`.
fn in_story(
    doc: &DocumentTree,
    at: &StoryRef,
    edit: impl Fn(&DocumentTree) -> Option<DocumentTree>,
) -> Result<DocumentTree> {
    let tree = doc.story_tree(at).context("the story is gone")?;
    let done = edit(&tree).context("the edit changed nothing")?;
    let (link_styles, styles_dirty) = (done.link_styles.clone(), done.styles_dirty);
    let mut doc = doc
        .with_story_blocks(at, done.blocks.into_iter().collect())
        .context("the story is gone")?;
    doc.link_styles = link_styles;
    doc.styles_dirty |= styles_dirty;
    Ok(doc)
}

/// The text of the story's first paragraph and its links.
fn first_paragraph(doc: &DocumentTree, at: &StoryRef) -> Result<(String, Vec<ParagraphLink>)> {
    let tree = doc.story_tree(at).context("the story is gone")?;
    let para = tree.nth_paragraph(0).context("no paragraph")?;
    Ok((para.text.clone(), para.links()))
}

/// Step 115, over the #278 document (a header, four footnotes, a text box).
///
/// a. A word linked in the body, the header, a footnote and the text box: the
///    relationship is written into the part the link is in, the rows and notes
///    that were there keep their bytes, and both save paths re-read every
///    address.
/// b. A zero-edit save of that file is byte-identical in every part; text
///    typed at a link's end is outside it and rewrites no relationship.
/// c. Every link removed: the text stays, no part holds a link.
pub(crate) fn run_story_links_roundtrip() -> Result<()> {
    let source = build_note_containers_docx();
    let archive = read_docx(&source).context("open")?;
    let boxed = archive
        .document
        .story_refs()
        .into_iter()
        .find(|r| !r.boxes.is_empty())
        .context("step 115: no text box")?;
    let stories = [
        (StoryRef::of(StoryRoot::Body), "Body", BODY_RELS),
        (
            StoryRef::of(StoryRoot::Header("rId4".into())),
            "Running",
            "word/_rels/header1.xml.rels",
        ),
        (
            StoryRef::of(StoryRoot::Note(NoteKind::Footnote, 2)),
            "Cell",
            "word/_rels/footnotes.xml.rels",
        ),
        (boxed, "box", BODY_RELS),
    ];
    let address = |word: &str| format!("https://example.com/{word}?a=1&b=2");

    let mut linked = archive.document.clone();
    for (at, word, _) in &stories {
        linked = in_story(&linked, at, |tree| {
            let start = tree.nth_paragraph(0)?.text.find(word)? as u32;
            let scope = LinkScope::Text {
                path: BlockPath::top(0),
                lo: start,
                hi: start + word.len() as u32,
            };
            let to = address(word);
            let edit = LinkEdit {
                address: Some(&to),
                ..LinkEdit::default()
            };
            tree.try_set_link(&scope, edit, None).map(|done| done.0)
        })?;
    }
    let has_links = |doc: &DocumentTree, step: &str| -> Result<()> {
        for (at, word, _) in &stories {
            let (text, links) = first_paragraph(doc, at)?;
            let got: Vec<(&str, &str)> = links
                .iter()
                .map(|l| {
                    let shown = &text[l.start as usize..l.end as usize];
                    (shown, l.address.as_str())
                })
                .collect();
            let want = address(word);
            ensure!(got == [(*word, want.as_str())], "{step}: {word}: {got:?}");
        }
        Ok(())
    };
    has_links(&linked, "step 115a edited")?;

    let source_rels = part(&source, BODY_RELS)?;
    let source_rows = source_rels
        .strip_suffix("</Relationships>")
        .context("source rels")?;
    let source_notes = part(&source, "word/footnotes.xml")?;
    for (path, bytes) in [
        (
            "write_docx",
            format_docx::write_docx(&archive, &linked).context("write")?,
        ),
        (
            "save_docx",
            format_docx::save_docx(&linked).context("ui save")?,
        ),
    ] {
        assert_document_xml_well_formed(&bytes).with_context(|| path.to_string())?;
        for (_, word, rels) in &stories {
            let want = address(word).replace('&', "&amp;");
            for name in stories.iter().map(|s| s.2) {
                let rows = part(&bytes, name)?;
                let holds = rows.contains(&want);
                ensure!(
                    holds == (name == *rels),
                    "step 115a {path}: {word} in {name}: {rows}"
                );
            }
        }
        ensure!(
            part(&bytes, BODY_RELS)?.starts_with(source_rows),
            "step 115a {path}: a relationship that was there changed"
        );
        let notes = part(&bytes, "word/footnotes.xml")?;
        for id in [1, 3, 4] {
            let start = source_notes
                .find(&format!(r#"<w:footnote w:id="{id}">"#))
                .context("source note")?;
            let end = start + source_notes[start..].find("</w:footnote>").context("end")?;
            ensure!(
                notes.contains(&source_notes[start..end]),
                "step 115a {path}: footnote {id} was not edited but changed"
            );
        }
        let reread = read_docx(&bytes).context("re-read")?;
        has_links(&reread.document, &format!("step 115a {path} re-read"))?;

        let again = format_docx::write_docx(&reread, &reread.document).context("save again")?;
        let parts = [
            "word/document.xml",
            "word/header1.xml",
            "word/footnotes.xml",
            "word/styles.xml",
        ];
        let rels = stories.iter().map(|s| s.2);
        for name in parts.into_iter().chain(rels.clone()) {
            ensure!(
                part(&again, name)? == part(&bytes, name)?,
                "step 115b {path}: a zero-edit save changed {name}"
            );
        }
        let mut typed = reread.document.clone();
        for (at, word, _) in &stories {
            let end = first_paragraph(&typed, at)?.1[0].end;
            typed = in_story(&typed, at, |tree| {
                let at = LogicalPos::new(BlockPath::top(0), end);
                Some(tree.insert_text(at, "-more"))
            })?;
            let (text, _) = first_paragraph(&typed, at)?;
            ensure!(text.contains(&format!("{word}-more")), "step 115b: {text}");
        }
        let typed = format_docx::write_docx(&reread, &typed).context("save typed")?;
        for name in rels {
            ensure!(
                part(&typed, name)? == part(&bytes, name)?,
                "step 115b {path}: typing beside a link changed {name}"
            );
        }
        has_links(&read_docx(&typed)?.document, "step 115b typed")?;

        let mut plain = reread.document.clone();
        for (at, _, _) in &stories {
            plain = in_story(&plain, at, |tree| {
                let len = tree.nth_paragraph(0)?.text.len() as u32;
                let whole = LinkScope::Text {
                    path: BlockPath::top(0),
                    lo: 0,
                    hi: len,
                };
                tree.try_remove_links(&whole, None).map(|done| done.0)
            })?;
        }
        let plain = format_docx::write_docx(&reread, &plain).context("save plain")?;
        for name in &parts[..3] {
            ensure!(
                !part(&plain, name)?.contains("yperlink"),
                "step 115c {path}: {name} still holds a link"
            );
        }
        let plain = read_docx(&plain).context("re-read plain")?.document;
        for (at, word, _) in &stories {
            let (text, links) = first_paragraph(&plain, at)?;
            let before = first_paragraph(&archive.document, at)?.0;
            ensure!(
                text == before && links.is_empty(),
                "step 115c {path}: {word}: {text:?} {links:?}"
            );
        }
    }
    println!(
        "[roundtrip] step 115 OK — a link in the body, a header, a footnote and a text box: its address in its own part, untouched bytes kept, removed without a trace"
    );
    Ok(())
}
