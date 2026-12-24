//! Issue #381 — step 68: a formatting change made with review mode on is
//! written as the run's `<w:rPrChange>` (the previous run properties) —
//! as pure insertions into the source bytes, with package-unique ids — and
//! the reopened file holds the same revisions: accepting keeps the new
//! formatting, rejecting restores the source byte for byte. Issue #372 —
//! step 68e: the paragraph MARK's `<w:rPrChange>` likewise.
//!
//! Issue #382 — step 69: a paragraph's tracked property change
//! (`<w:pPrChange>`) is listed, kept through edits, and accepted /
//! rejected without leaving the element behind.

use super::{assert_document_xml_well_formed, build_styled_docx, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos, RevisionKind, SpanStyle};
use std::collections::HashSet;

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const REVIEWER: &str = "Reviewer";
const REVIEW_DATE: &str = "2026-11-27T00:00:00Z";

/// Two plain source runs; a plain and an italic run (with an unmodeled
/// `<w:lang>`); an unrelated source insertion `w:id="4"`.
const BODY: &str = concat!(
    r#"<w:p w:rsidR="00A1B2C3"><w:r><w:t xml:space="preserve">Hello </w:t></w:r><w:r w:rsidRPr="00D4E5F6"><w:t>world</w:t></w:r></w:p>"#,
    r#"<w:p><w:r><w:t xml:space="preserve">plain </w:t></w:r><w:r><w:rPr><w:i/><w:lang w:val="en-GB"/></w:rPr><w:t>slanted</w:t></w:r></w:p>"#,
    r#"<w:p><w:ins w:id="4" w:author="A" w:date="2026-01-01T00:00:00Z"><w:r><w:t>inserted</w:t></w:r></w:ins></w:p>"#,
);

fn document() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{BODY}<w:sectPr/></w:body></w:document>"#
    )
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset,
    }
}

/// The toolbar's bold: both script slots (issue #359).
fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    }
    .with_cs_twins()
}

fn tracked_bold(doc: &DocumentTree, block: u32, a: u32, b: u32) -> DocumentTree {
    let targets = doc.range_targets(&at(block, a), &at(block, b));
    doc.tracked_apply_style_targets(&targets, bold(), REVIEWER, REVIEW_DATE)
}

/// Bytes of the ORIGINAL part the save rewrote, as one region (issue #251).
fn source_bytes_rewritten(a: &[u8], b: &[u8]) -> usize {
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let max_suffix = a.len().min(b.len()) - prefix;
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    a.len() - prefix - suffix
}

/// Every source byte survives, in order: the save only inserted (several
/// insertion points — one per edited run).
fn pure_insertion(source: &[u8], saved: &[u8]) -> bool {
    let mut it = saved.iter();
    source.iter().all(|b| it.any(|c| c == b))
}

/// Every annotation `w:id` (`ins` / `del` / `rPrChange`), document order.
fn annotation_ids(xml: &str) -> Vec<u32> {
    let mut out: Vec<(usize, u32)> = Vec::new();
    for tag in ["<w:ins ", "<w:del ", "<w:rPrChange ", "<w:pPrChange "] {
        for (pos, _) in xml.match_indices(tag) {
            let rest = &xml[pos..];
            let open = &rest[..rest.find('>').unwrap_or(rest.len())];
            let id = open
                .split("w:id=\"")
                .nth(1)
                .and_then(|v| v.split('"').next())
                .and_then(|v| v.parse().ok())
                .unwrap_or(u32::MAX);
            out.push((pos, id));
        }
    }
    out.sort_unstable();
    out.into_iter().map(|(_, id)| id).collect()
}

/// Save `doc` on both paths; each well-formed with unique numeric ids.
/// Returns the `write_docx` package and its document.xml.
fn save_both(
    step: &str,
    archive: &format_docx::DocxArchive,
    doc: &DocumentTree,
) -> Result<(Vec<u8>, String)> {
    let written =
        format_docx::write_docx(archive, doc).with_context(|| format!("{step}: write"))?;
    let ui = format_docx::save_docx(doc).with_context(|| format!("{step}: ui save"))?;
    let mut first = None;
    for (path, out) in [("write_docx", &written), ("save_docx", &ui)] {
        assert_document_xml_well_formed(out).with_context(|| format!("{step} {path}"))?;
        let xml = String::from_utf8(extract_doc_xml(out)?).context("utf8")?;
        let ids = annotation_ids(&xml);
        let set: HashSet<u32> = ids.iter().copied().collect();
        if ids.contains(&u32::MAX) || set.len() != ids.len() {
            bail!("{step} {path}: annotation ids not unique / numeric: {ids:?}\n{xml}");
        }
        first.get_or_insert(xml);
    }
    Ok((written, first.unwrap_or_default()))
}

/// The reviewer's formatting changes: `(paragraph, start, end, prev)`.
fn reviewer_changes(doc: &DocumentTree) -> Vec<(u32, u32, u32, Option<SpanStyle>)> {
    let mut out = Vec::new();
    for i in 0..doc.paragraph_count() {
        if let Some(p) = doc.nth_paragraph(i) {
            for r in &p.revisions {
                if r.kind == RevisionKind::FormatChange && r.author == REVIEWER {
                    out.push((i, r.start, r.end, r.prev_attrs.clone()));
                }
            }
        }
    }
    out
}

/// Resolve every formatting change of the reviewer, one at a time.
fn resolve_reviewer(doc: &DocumentTree, accept: bool) -> Result<DocumentTree> {
    let mut doc = doc.clone();
    loop {
        let next = doc
            .revision_entries()
            .into_iter()
            .find(|e| {
                e.revision.kind == RevisionKind::FormatChange && e.revision.author == REVIEWER
            })
            .map(|e| e.at);
        let Some(at) = next else {
            return Ok(doc);
        };
        doc = doc
            .resolve_revision(&at, accept)
            .context("resolve the reviewer's change")?;
    }
}

/// Issue #381 — step 68.
///
/// a. The untouched fixture saves byte-identical.
/// b. A tracked bold on a whole source run is ONE insertion (the run's new
///    `<w:rPr>` with its `<w:rPrChange>`): `source_bytes_rewritten == 0`.
/// c. A tracked bold over a plain + an italic run records each run's own
///    properties, as insertions only, with fresh ids above the source's.
/// d. The reopened file models the same changes; accepting them keeps the
///    bold and writes no record, rejecting them restores the source
///    document.xml byte for byte.
pub(crate) fn run_tracked_format_roundtrip() -> Result<()> {
    let xml = document();
    let archive = read_docx(&build_styled_docx(STYLES_XML, &xml)).context("read fixture")?;
    let doc = &archive.document;
    let untouched = format_docx::write_docx(&archive, doc).context("untouched save")?;
    if extract_doc_xml(&untouched)? != xml.as_bytes() {
        bail!("step 68a: the untouched fixture drifted");
    }
    println!("[roundtrip] step 68a OK — untouched save byte-identical");

    let one = tracked_bold(doc, 0, 6, 11);
    let (_, got) = save_both("step 68b", &archive, &one)?;
    let rewritten = source_bytes_rewritten(xml.as_bytes(), got.as_bytes());
    let expected = format!(
        r#"<w:rPr><w:b/><w:bCs/><w:rPrChange w:id="5" w:author="{REVIEWER}" w:date="{REVIEW_DATE}"><w:rPr/></w:rPrChange></w:rPr>"#
    );
    if rewritten != 0 || got.len() != xml.len() + expected.len() || !got.contains(&expected) {
        bail!("step 68b: {rewritten} source bytes rewritten; saved\n{got}");
    }
    println!(
        "[roundtrip] step 68b OK — a tracked bold inserts the run's <w:rPrChange> (0 source bytes rewritten)"
    );

    let both = tracked_bold(&one, 1, 0, 13);
    let (saved, got) = save_both("step 68c", &archive, &both)?;
    let ids = annotation_ids(&got);
    if !pure_insertion(xml.as_bytes(), got.as_bytes())
        || got.matches("<w:rPrChange ").count() != 3
        || !got.contains(r#"<w:rPr><w:i/><w:lang w:val="en-GB"/></w:rPr></w:rPrChange>"#)
        || ids.iter().filter(|&&id| id != 4).any(|&id| id <= 4)
    {
        bail!("step 68c: ids {ids:?}\n{got}");
    }
    println!(
        "[roundtrip] step 68c OK — each run records its own properties, as insertions, with fresh ids"
    );

    let reread = read_docx(&saved).context("step 68d: reopen")?;
    let changes = reviewer_changes(&reread.document);
    let plain = Some(SpanStyle::default());
    let italic = changes.get(2).and_then(|c| c.3.as_ref()).map(|s| s.italic);
    if changes.len() != 3
        || (changes[0].0, changes[0].1, changes[0].2, &changes[0].3) != (0, 6, 11, &plain)
        || (changes[1].0, changes[1].1, changes[1].2) != (1, 0, 6)
        || italic != Some(Some(true))
    {
        bail!("step 68d: reopened changes {changes:?}");
    }
    let accepted = resolve_reviewer(&reread.document, true)?;
    let (_, got) = save_both("step 68d accept", &reread, &accepted)?;
    if got.contains("<w:rPrChange") || !got.contains(r#"<w:ins w:id="4""#) {
        bail!("step 68d: accepted save\n{got}");
    }
    let p = accepted.nth_paragraph(1).context("paragraph 1")?;
    if p.style_at(0).bold != Some(true) || p.style_at(6).bold != Some(true) {
        bail!("step 68d: accept lost the bold: {:?}", p.spans);
    }
    let rejected = resolve_reviewer(&reread.document, false)?;
    let (_, got) = save_both("step 68d reject", &reread, &rejected)?;
    if got != xml {
        bail!("step 68d: reject did not restore the source\n{got}");
    }
    println!(
        "[roundtrip] step 68d OK — reopened changes accept (bold kept, no record) and reject (source restored byte for byte)"
    );
    run_mark_format_step(&archive, &xml)
}

/// Issue #372 — step 68e: a tracked bold over a range that crosses the
/// first paragraph's END formats only its MARK (#489), and the mark
/// records the change: one `<w:pPr><w:rPr>…<w:rPrChange>` insertion (0
/// source bytes rewritten); the reopened file lists it as a mark
/// revision and re-saves byte-identical; accept keeps the bold mark with
/// no record, reject (before a save: the source byte for byte; after a
/// reopen: no bold, no record).
fn run_mark_format_step(archive: &format_docx::DocxArchive, xml: &str) -> Result<()> {
    let doc = &archive.document;
    let targets = doc.range_targets(&at(0, 11), &at(1, 0));
    let marked = doc.tracked_apply_style_targets(&targets, bold(), REVIEWER, REVIEW_DATE);
    let (saved, got) = save_both("step 68e", archive, &marked)?;
    let expected = format!(
        r#"<w:pPr><w:rPr><w:b/><w:bCs/><w:rPrChange w:id="5" w:author="{REVIEWER}" w:date="{REVIEW_DATE}"><w:rPr/></w:rPrChange></w:rPr></w:pPr>"#
    );
    let rewritten = source_bytes_rewritten(xml.as_bytes(), got.as_bytes());
    if rewritten != 0 || got.len() != xml.len() + expected.len() || !got.contains(&expected) {
        bail!("step 68e: {rewritten} source bytes rewritten; saved\n{got}");
    }
    let rejected = resolve_reviewer(&marked, false)?;
    let (_, back) = save_both("step 68e reject", archive, &rejected)?;
    if back != xml {
        bail!("step 68e: reject did not restore the source\n{back}");
    }
    let reread = read_docx(&saved).context("step 68e: reopen")?;
    let marks: Vec<(RevisionKind, &str, Option<u32>)> = reread
        .document
        .nth_paragraph(0)
        .context("paragraph 0")?
        .mark_revisions
        .iter()
        .map(|r| (r.kind, r.author.as_str(), r.id))
        .collect();
    if marks != [(RevisionKind::FormatChange, REVIEWER, Some(5))] {
        bail!("step 68e: reopened mark changes {marks:?}");
    }
    let (_, again) = save_both("step 68e resave", &reread, &reread.document)?;
    if again != got {
        bail!("step 68e: the reopened file drifted on a zero-edit save\n{again}");
    }
    let accepted = resolve_reviewer(&reread.document, true)?;
    let (_, out) = save_both("step 68e accept", &reread, &accepted)?;
    if out.contains("<w:rPrChange")
        || !out.contains("<w:pPr><w:rPr><w:b/><w:bCs/></w:rPr></w:pPr>")
        || !out.contains(r#"<w:ins w:id="4""#)
    {
        bail!("step 68e: accepted save\n{out}");
    }
    let rejected = resolve_reviewer(&reread.document, false)?;
    let (_, out) = save_both("step 68e reject after reopen", &reread, &rejected)?;
    let first = out.split("</w:p>").next().unwrap_or("");
    if out.contains("<w:rPrChange")
        || first.contains("<w:b/>")
        || !out.contains(r#"<w:ins w:id="4""#)
    {
        bail!("step 68e: rejected save\n{out}");
    }
    println!(
        "[roundtrip] step 68e OK — a tracked format over a paragraph end records the MARK's <w:rPrChange> (0 source bytes rewritten), reopens, accepts and rejects"
    );
    Ok(())
}

const QUOTE_STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/></w:pPr></w:style></w:styles>"#;

/// Centred now; before Ann's tracked change a right-aligned `Quote`
/// paragraph with a frame. Then a table with a `<w:tblPrChange>` (issue
/// #660): an entry of its own, decided with the rest.
const PPR_BODY: &str = concat!(
    r#"<w:p w:rsidR="00C0FFEE"><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="7" w:author="Ann" w:date="2026-03-01T00:00:00Z"><w:pPr><w:pStyle w:val="Quote"/><w:framePr w:w="2880"/><w:jc w:val="right"/></w:pPr></w:pPrChange></w:pPr><w:r><w:t>changed</w:t></w:r></w:p>"#,
    r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblPrChange w:id="9" w:author="Ann"><w:tblPr/></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#,
    r#"<w:p><w:r><w:t>after</w:t></w:r></w:p>"#,
);

fn ppr_document() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{PPR_BODY}<w:sectPr/></w:body></w:document>"#
    )
}

/// Issue #382 — step 69: a paragraph's tracked property change.
///
/// a. `<w:pPrChange>` reads as one review entry (author, `w:id`, the
///    recorded style / alignment), the table's as another; the untouched
///    save is byte-identical.
/// b. Typing in the paragraph keeps the element: a pure insertion.
/// c. Accept-all: the current properties stay, no `<w:pPrChange>` and no
///    `<w:tblPrChange>` is saved (both paths).
/// d. Reject-all: the recorded style, alignment and frame come back, no
///    `<w:pPrChange>` is saved; the re-read holds no paragraph change.
/// e. Issue #662 — a paragraph command made with review mode on (centre
///    `after`) writes that paragraph's `<w:pPrChange>` (the recorded,
///    empty `<w:pPr/>`) as a pure insertion with a fresh package-unique
///    id (both save paths); the reopened file lists it beside Ann's, and
///    resolving it alone accepts (centred) or rejects (start) it.
pub(crate) fn run_paragraph_change_roundtrip() -> Result<()> {
    let xml = ppr_document();
    let archive = read_docx(&build_styled_docx(QUOTE_STYLES_XML, &xml)).context("read fixture")?;
    let doc = &archive.document;
    let entries = doc.revision_entries();
    let change = doc
        .nth_paragraph(0)
        .and_then(engine::Paragraph::props_change);
    let ok = entries.len() == 2
        && entries[0].at.slot == engine::RevisionSlot::Props
        && entries[1].at.slot == engine::RevisionSlot::Table
        && change.is_some_and(|c| {
            c.revision.author == "Ann"
                && c.revision.id == Some(7)
                && c.style_id.as_deref() == Some("Quote")
                && c.props.alignment == Some(engine::Alignment::End)
        });
    if !ok {
        bail!("step 69a: entries {} / change {change:?}", entries.len());
    }
    let untouched = format_docx::write_docx(&archive, doc).context("untouched save")?;
    if extract_doc_xml(&untouched)? != xml.as_bytes() {
        bail!("step 69a: the untouched fixture drifted");
    }
    println!(
        "[roundtrip] step 69a OK — <w:pPrChange> modeled for review, untouched save byte-identical"
    );

    let typed = doc.insert_text(at(0, 7), "!");
    let (_, got) = save_both("step 69b", &archive, &typed)?;
    let rewritten = source_bytes_rewritten(xml.as_bytes(), got.as_bytes());
    if rewritten != 0 || !got.contains(r#"<w:pPrChange w:id="7""#) {
        bail!("step 69b: {rewritten} source bytes rewritten\n{got}");
    }
    println!(
        "[roundtrip] step 69b OK — typing keeps the change element (0 source bytes rewritten)"
    );

    let accepted = doc.resolve_all_revisions(true);
    let (saved, got) = save_both("step 69c", &archive, &accepted)?;
    let reread = read_docx(&saved).context("step 69c: reopen")?;
    let p = reread.document.nth_paragraph(0).context("paragraph")?;
    if got.contains("PrChange")
        || !got.contains(r#"<w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr>"#)
        || p.props.alignment != Some(engine::Alignment::Center)
        || reread.document.has_revisions()
    {
        bail!("step 69c: accepted save\n{got}");
    }
    println!(
        "[roundtrip] step 69c OK — accept-all keeps the properties, writes no <w:pPrChange> and no <w:tblPrChange>"
    );

    let rejected = doc.resolve_all_revisions(false);
    let (saved, got) = save_both("step 69d", &archive, &rejected)?;
    let reread = read_docx(&saved).context("step 69d: reopen")?;
    let p = reread.document.nth_paragraph(0).context("paragraph")?;
    if got.contains("PrChange")
        || !got.contains(r#"<w:tblPr/>"#)
        || !got.contains(r#"<w:framePr w:w="2880"/>"#)
        || p.style_id.as_deref() != Some("Quote")
        || p.props.alignment != Some(engine::Alignment::End)
        || p.props.indent.start_twips != 720
        || reread.document.has_revisions()
    {
        bail!("step 69d: rejected save\n{got}");
    }
    println!(
        "[roundtrip] step 69d OK — reject-all restores the recorded style, alignment and frame, writes no <w:pPrChange>"
    );

    let review = Some(engine::ReviewStamp {
        author: REVIEWER,
        date: REVIEW_DATE,
    });
    let centred = doc
        .paragraph_command(at(2, 0), at(2, 0), review, |d, s, e| {
            Some(d.set_alignment(s, e, engine::Alignment::Center))
        })
        .context("step 69e: the command changed nothing")?;
    let (saved, got) = save_both("step 69e", &archive, &centred)?;
    let recorded =
        format!(r#"" w:author="{REVIEWER}" w:date="{REVIEW_DATE}"><w:pPr/></w:pPrChange>"#);
    if !pure_insertion(xml.as_bytes(), got.as_bytes())
        || !got.contains(&recorded)
        || !got.contains(r#"<w:jc w:val="center"/>"#)
    {
        bail!(
            "step 69e: tracked centring
{got}"
        );
    }
    let reread = read_docx(&saved).context("step 69e: reopen")?.document;
    let mine = reread
        .revision_entries()
        .into_iter()
        .filter(|e| e.at.slot == engine::RevisionSlot::Props)
        .find(|e| e.revision.author == REVIEWER)
        .context("step 69e: the reviewer's change is listed after the reopen")?;
    let decided = |accept: bool| -> Result<Option<engine::Alignment>> {
        let d = reread
            .resolve_revision(&mine.at, accept)
            .context("step 69e: resolve")?;
        let p = d
            .paragraph_at_path(&BlockPath::top(2))
            .context("step 69e: the paragraph after the table")?;
        if p.props_change().is_some()
            || d.nth_paragraph(0)
                .and_then(engine::Paragraph::props_change)
                .is_none()
        {
            bail!("step 69e: resolving the reviewer's change touched Ann's / kept its own");
        }
        Ok(p.props.alignment)
    };
    if decided(true)? != Some(engine::Alignment::Center) || decided(false)?.is_some() {
        bail!("step 69e: accept / reject of the reopened change");
    }
    println!(
        "[roundtrip] step 69e OK — a tracked paragraph command inserts its <w:pPrChange> (fresh id); reopened, it accepts / rejects alone"
    );
    Ok(())
}
