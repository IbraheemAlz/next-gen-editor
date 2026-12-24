//! Tracked changes outside the body (issue #368: a header, a footnote, a
//! text box), over a cell rectangle (issue #618) and of a picture (issue
//! #804) — read → recorded edit → save → re-read → accept / reject.

use super::note_containers::build_note_containers_docx;
use super::{assert_document_xml_well_formed, build_styled_docx, read_docx};
use anyhow::{Context, Result, bail, ensure};
use engine::{
    Block, BlockPath, DocumentTree, ImageBlob, LogicalPos, NoteKind, RevisionKind, StoryRef,
    StoryRoot,
};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const REVIEWER: &str = "Reviewer";
const REVIEW_DATE: &str = "2026-12-24T00:00:00Z";

fn texts(blocks: &[Block]) -> Vec<String> {
    blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .map(|p| p.text.replace('\u{FFFC}', ""))
        .collect()
}

fn story_texts(doc: &DocumentTree, at: &StoryRef) -> Result<Vec<String>> {
    let blocks = doc.story_blocks(at).context("the story is gone")?;
    Ok(texts(&blocks))
}

/// `(story, kind, covered text)` of every pending change.
fn pending(doc: &DocumentTree) -> Vec<(StoryRef, RevisionKind, String)> {
    doc.revision_entries()
        .iter()
        .map(|e| {
            let (s, t) = (e.revision.start as usize, e.revision.end as usize);
            let text = e.paragraph.and_then(|p| p.text.get(s..t)).unwrap_or("");
            (
                e.at.story.clone(),
                e.revision.kind,
                text.replace('\u{FFFC}', ""),
            )
        })
        .collect()
}

/// Both save paths over `doc`, each well-formed.
fn saves(
    archive: &format_docx::DocxArchive,
    doc: &DocumentTree,
) -> Result<[(&'static str, Vec<u8>); 2]> {
    let out = [
        (
            "write_docx",
            format_docx::write_docx(archive, doc).context("write")?,
        ),
        ("save_docx", format_docx::save_docx(doc).context("ui save")?),
    ];
    for (path, bytes) in &out {
        assert_document_xml_well_formed(bytes).with_context(|| path.to_string())?;
    }
    Ok(out)
}

fn part(bytes: &[u8], name: &str) -> Result<String> {
    use std::io::Read;
    let mut package = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut out = String::new();
    package.by_name(name)?.read_to_string(&mut out)?;
    Ok(out)
}

/// The `w:id` of every `<w:ins>` / `<w:del>` in `xml`.
fn change_ids(xml: &str) -> Vec<String> {
    ["<w:ins w:id=\"", "<w:del w:id=\""]
        .iter()
        .flat_map(|head| {
            xml.match_indices(head).map(move |(at, _)| {
                let rest = &xml[at + head.len()..];
                rest[..rest.find('"').unwrap_or(0)].to_string()
            })
        })
        .collect()
}

/// `story` of `doc` with its last paragraph's first `cut` bytes past
/// `from` deleted, ` (draft)` typed at its end, then a paragraph break and
/// `more` — all with review mode on.
fn review(doc: &DocumentTree, at: &StoryRef, from: u32, cut: u32) -> Result<DocumentTree> {
    let tree = doc.story_tree(at).context("the story is gone")?;
    let path = BlockPath::top(0);
    let pos = |o: u32| LogicalPos::new(path.clone(), o);
    let done = tree
        .try_tracked_delete_range(pos(from), pos(from + cut), REVIEWER, REVIEW_DATE)?
        .doc;
    let end = done.paragraph_text(0).map_or(0, |t| t.len() as u32);
    let typed = " (draft)";
    let done = done
        .tracked_insert_text(pos(end), typed, REVIEWER.into(), REVIEW_DATE.into())
        .tracked_split_paragraph(pos(end + typed.len() as u32), REVIEWER, REVIEW_DATE)
        .tracked_insert_text(
            LogicalPos::new(BlockPath::top(1), 0),
            "more",
            REVIEWER.into(),
            REVIEW_DATE.into(),
        );
    doc.with_story_blocks(at, done.blocks.into_iter().collect())
        .context("the story is gone")
}

/// Issue #368 — step 85, over the #278 note-containers document (a header,
/// four footnotes, a text box).
///
/// a. Text deleted, typed and a paragraph broken with review mode on in the
///    header, a footnote and the text box save as `<w:del>` / `<w:ins>` in
///    their own parts with ids no two changes share; the other notes keep
///    their bytes. Both save paths re-read the same changes in the same
///    stories.
/// b. Accept-all on the re-read gives every story the edited text and
///    reject-all its original one, and each saves without a change left.
/// c. A change in the header alone leaves the body and the notes part byte
///    for byte.
pub(crate) fn run_tracked_stories_roundtrip() -> Result<()> {
    let source = build_note_containers_docx();
    let archive = read_docx(&source).context("open")?;
    let doc = archive.document.clone();
    ensure!(!doc.has_revisions(), "step 85: the source has no change");
    let header = StoryRef::of(StoryRoot::Header("rId4".into()));
    let note = StoryRef::of(StoryRoot::Note(NoteKind::Footnote, 2));
    let boxed = doc
        .story_refs()
        .into_iter()
        .find(|r| !r.boxes.is_empty())
        .context("step 85: no text box")?;
    /* Past the note's own mark and space. */
    let note_text = '\u{FFFC}'.len_utf8() as u32 + 1;
    let stories = [
        (&header, 0, 8, "Running head", "head (draft)"),
        (&note, note_text, 5, " Cell note.", " note. (draft)"),
        (&boxed, 0, 3, "In the box", "the box (draft)"),
    ];
    let mut edited = doc.clone();
    for (at, from, cut, _, _) in stories {
        edited = review(&edited, at, from, cut)?;
    }
    let want = pending(&edited);
    ensure!(want.len() == 12, "step 85a: {want:?}");
    for (path, bytes) in saves(&archive, &edited)? {
        let head = part(&bytes, "word/header1.xml")?;
        let notes = part(&bytes, "word/footnotes.xml")?;
        let body = part(&bytes, "word/document.xml")?;
        let mut ids = Vec::new();
        for (what, xml) in [("header", &head), ("footnotes", &notes), ("body", &body)] {
            ensure!(
                xml.contains("<w:delText") && xml.contains(" (draft)</w:t>"),
                "step 85a {path}: the {what} part carries no change: {xml}"
            );
            ids.extend(change_ids(xml));
        }
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        ensure!(
            unique.len() == ids.len() && !ids.is_empty(),
            "step 85a {path}: two changes share an id: {ids:?}"
        );
        let source_notes = part(&source, "word/footnotes.xml")?;
        for id in [1, 3, 4] {
            let start = source_notes
                .find(&format!(r#"<w:footnote w:id="{id}">"#))
                .context("source note")?;
            let end = start + source_notes[start..].find("</w:footnote>").context("end")?;
            ensure!(
                notes.contains(&source_notes[start..end]),
                "step 85a {path}: footnote {id} was not edited but changed"
            );
        }
        let reread = read_docx(&bytes).context("re-read")?;
        let got = pending(&reread.document);
        ensure!(
            got == want,
            "step 85a {path}: re-read {got:?}, saved {want:?}"
        );

        for accept in [true, false] {
            let resolved = reread.document.resolve_all_revisions(accept);
            ensure!(!resolved.has_revisions(), "step 85b: a change is left");
            for (at, _, _, original, now) in stories {
                let texts = story_texts(&resolved, at)?;
                let want: Vec<&str> = if accept {
                    vec![now, "more"]
                } else {
                    vec![original]
                };
                ensure!(
                    texts == want,
                    "step 85b {path} accept={accept}: {texts:?}, not {want:?}"
                );
            }
            for (_, bytes) in saves(&reread, &resolved)? {
                for name in [
                    "word/header1.xml",
                    "word/footnotes.xml",
                    "word/document.xml",
                ] {
                    let xml = part(&bytes, name)?;
                    if !change_ids(&xml).is_empty() {
                        bail!("step 85b {path}: {name} still carries a change");
                    }
                }
            }
        }
    }

    let one = review(&doc, &header, 0, 8)?;
    for (path, bytes) in saves(&archive, &one)? {
        for name in ["word/document.xml", "word/footnotes.xml"] {
            ensure!(
                part(&bytes, name)? == part(&source, name)?,
                "step 85c {path}: {name} changed with the header"
            );
        }
    }
    println!(
        "[roundtrip] step 85 OK — {} tracked changes in a header, a footnote and a text box saved and resolved in their own parts",
        want.len()
    );
    Ok(())
}

fn cell(text: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p w:rsidR="00AB12CD"><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#
    )
}

fn document(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    )
}

/// Issue #618 — step 86: Delete with review mode on over the 2 x 2
/// rectangle of a 3 x 3 table saves `<w:del>` around those four cells' runs
/// and nothing else: the five cells beside it re-emit byte for byte, no row
/// is marked. Accepted on the re-read, the rows are there with four empty
/// cells; rejected, the table reads as before.
pub(crate) fn run_tracked_rectangle_roundtrip() -> Result<()> {
    let grid = [["a1", "b1", "c1"], ["a2", "b2", "c2"], ["a3", "b3", "c3"]];
    let rows: String = grid
        .iter()
        .map(|r| format!("<w:tr>{}</w:tr>", r.map(cell).concat()))
        .collect();
    let col = r#"<w:gridCol w:w="3000"/>"#;
    let body = format!(
        r#"<w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid>{col}{col}{col}</w:tblGrid>{rows}</w:tbl><w:p/>"#
    );
    let archive = read_docx(&build_styled_docx(STYLES_XML, &document(&body)))?;
    let doc = &archive.document;
    let table = BlockPath::top(1);
    let marked = doc
        .tracked_delete_cell_rect(&table, (0, 1), (1, 2), REVIEWER, REVIEW_DATE)
        .context("step 86: no rectangle")?
        .doc;
    let read = |d: &DocumentTree| -> Vec<Vec<String>> {
        let t = d.blocks.get(1).and_then(Block::as_table);
        let rows = t.map(|t| t.rows.iter());
        rows.into_iter()
            .flatten()
            .map(|r| r.cells.iter().map(|c| texts(&c.blocks).concat()).collect())
            .collect()
    };
    let full: Vec<Vec<String>> = grid.map(|r| r.map(String::from).to_vec()).to_vec();
    let cleared = vec![
        vec!["a1", "", ""],
        vec!["a2", "", ""],
        vec!["a3", "b3", "c3"],
    ];
    for (path, bytes) in saves(&archive, &marked)? {
        let xml = part(&bytes, "word/document.xml")?;
        ensure!(
            xml.matches("<w:del ").count() == 4 && !xml.contains("<w:trPr>"),
            "step 86 {path}: four cells' text, no row: {xml}"
        );
        for beside in ["a1", "a2", "a3", "b3", "c3"] {
            ensure!(
                xml.contains(&cell(beside)),
                "step 86 {path}: the cell {beside} beside the rectangle changed"
            );
        }
        let reread = read_docx(&bytes)?.document;
        ensure!(read(&reread) == full, "step 86 {path}: the text stays");
        let accepted = read(&reread.resolve_all_revisions(true));
        ensure!(accepted == cleared, "step 86 {path}: accepted {accepted:?}");
        let rejected = read(&reread.resolve_all_revisions(false));
        ensure!(rejected == full, "step 86 {path}: rejected {rejected:?}");
    }
    println!(
        "[roundtrip] step 86 OK — a tracked Delete over a cell rectangle marks its four cells' text only"
    );
    Ok(())
}

/// Issue #804 — step 87: a picture inserted with review mode on in the
/// middle of a source run saves its drawing's run inside `<w:ins>`; rejected
/// on the re-read, picture and wrapper are gone and the text is whole;
/// accepted, the picture stays. Deleted with review mode on, the source
/// picture's run is wrapped in `<w:del>` and kept.
pub(crate) fn run_tracked_picture_roundtrip() -> Result<()> {
    let body = r#"<w:p w:rsidR="00AB12CD"><w:r><w:t>one two</w:t></w:r></w:p>"#;
    let archive = read_docx(&build_styled_docx(STYLES_XML, &document(body)))?;
    let at = LogicalPos::new(BlockPath::top(0), 4);
    let picture = || ImageBlob {
        content_type: "image/png".into(),
        data: vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a].into(),
    };
    let state = |d: &DocumentTree| {
        d.nth_paragraph(0)
            .map(|p| (p.text.clone(), p.inline_objects.len(), p.revisions.len()))
            .unwrap_or_default()
    };
    const WITH: &str = "one \u{FFFC}two";
    let wrapped = |xml: &str, tag: &str| -> bool {
        let (Some(open), Some(drawing)) = (xml.find(&format!("<w:{tag} ")), xml.find("<w:drawing"))
        else {
            return false;
        };
        let close = xml[open..].find(&format!("</w:{tag}>")).map(|c| open + c);
        open < drawing && close.is_some_and(|c| drawing < c)
    };
    let inserted = archive.document.tracked_insert_inline_image_at(
        at.clone(),
        picture(),
        360_000,
        360_000,
        REVIEWER,
        REVIEW_DATE,
    );
    for (path, bytes) in saves(&archive, &inserted)? {
        let xml = part(&bytes, "word/document.xml")?;
        ensure!(wrapped(&xml, "ins"), "step 87a {path}: {xml}");
        let reread = read_docx(&bytes)?.document;
        ensure!(state(&reread) == (WITH.into(), 1, 1), "step 87a {path}");
        let rejected = state(&reread.resolve_all_revisions(false));
        ensure!(
            rejected == ("one two".into(), 0, 0),
            "step 87a {path}: {rejected:?}"
        );
        let accepted = state(&reread.resolve_all_revisions(true));
        ensure!(
            accepted == (WITH.into(), 1, 0),
            "step 87a {path}: {accepted:?}"
        );
    }

    let plain = archive
        .document
        .insert_inline_image_at(at.clone(), picture(), 360_000, 360_000);
    let source = read_docx(&format_docx::write_docx(&archive, &plain)?)?;
    let end = LogicalPos::new(BlockPath::top(0), 4 + '\u{FFFC}'.len_utf8() as u32);
    let deleted = source
        .document
        .try_tracked_delete_range(at, end, REVIEWER, REVIEW_DATE)?
        .doc;
    for (path, bytes) in saves(&source, &deleted)? {
        let xml = part(&bytes, "word/document.xml")?;
        ensure!(wrapped(&xml, "del"), "step 87b {path}: {xml}");
        let reread = read_docx(&bytes)?.document;
        ensure!(state(&reread) == (WITH.into(), 1, 1), "step 87b {path}");
        let accepted = state(&reread.resolve_all_revisions(true));
        ensure!(
            accepted == ("one two".into(), 0, 0),
            "step 87b {path}: {accepted:?}"
        );
    }
    println!(
        "[roundtrip] step 87 OK — a tracked picture is saved inside <w:ins> / <w:del> and resolves"
    );
    Ok(())
}
