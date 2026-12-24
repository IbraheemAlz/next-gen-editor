//! Per-document pipeline (issue #88 Scope §2): `read_docx` -> `write_docx` ->
//! `read_docx` again -> the editor's own layout of the document, its PDF
//! export of every page (the native "render" — Canvas2D is browser-only)
//! and the layout of what was written, asserting no panic, sibling
//! byte-identity, `document.xml` stability with no edits, plain-text
//! equality, and stable page count. Optionally (`--with-edit`, on by
//! default) applies one scripted edit and re-checks the round-trip
//! harness's edit-drift bound (`.claude/rules/docx.md`, issue #251):
//! primarily `source_bytes_rewritten == 0` (no original byte respelled),
//! plus a secondary size bound of `2 × inserted UTF-8 bytes` + an
//! allowance for any run(s) the edit had to create. The old size-only
//! `≤ 2×N` number is kept as an informational column (`bound_bytes` /
//! `within_bound`).
//!
//! Every stage runs through [`crate::panics::catch`] so a panic on one
//! document degrades to a single JSONL record instead of aborting the
//! batch — the entire point of the harness is to survive the crashes it is
//! looking for.

use crate::drift;
use crate::panics::{self, CaughtPanic};
use format_docx::DocxArchive;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Text inserted by the optional scripted-edit check. Plain ASCII so its
/// UTF-8 byte length is trivially its `.len()`.
const EDIT_MARKER: &str = " [corpus-native-probe]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Error,
    Panic,
    /// The per-document wall-clock budget (`main.rs`'s `--timeout-secs`)
    /// elapsed before the pipeline returned. `catch_unwind` only catches
    /// panics — an infinite loop or decompression-bomb-style blowup hangs
    /// forever otherwise, and some real-world `.docx` corpora (this one's
    /// sources included) deliberately contain regression fixtures for
    /// exactly that class of bug. `main.rs` fills this variant in, not
    /// `run_one` — it never sees its own timeout.
    Timeout,
    /// The document's worker *process* died outright (killed by a signal —
    /// SIGSEGV, or Rust's own stack-overflow guard-page abort — or an
    /// unparseable/empty stdout). `catch_unwind` cannot catch a stack
    /// overflow: it is not a panic, it is the process's own abort. `main.rs`
    /// runs every document in a subprocess (`--worker`) specifically to
    /// contain this class of crash; it fills this variant in when the
    /// subprocess doesn't come back with a normal JSON record.
    Crash,
}

/// Issue #418 — what the first (timed-out) attempt looked like, and
/// whether the lone retry got through.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimeoutRetry {
    /// The stage that timed out on the first attempt (`engine_layout`, or
    /// absent for the driver's whole-document wall-clock kill).
    pub first_stage: Option<String>,
    /// Wall / CPU ms at the first abandonment, when the worker reported them.
    pub first_wall_ms: Option<u128>,
    pub first_cpu_ms: Option<u128>,
    /// The retry finished inside the budget: the first timeout was a load
    /// artefact, not a property of the document.
    pub recovered: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct EditCheck {
    pub inserted_bytes: usize,
    /// Informational only since issue #251 — the raw `document.xml` size
    /// delta. Kept for the historical record; it cannot distinguish a
    /// faithful insertion (which may legitimately need a new `<w:r>`) from
    /// a lossy regeneration, so it is no longer a pass/fail bound on its
    /// own. See `fidelity_ok` / `within_secondary_bound`.
    pub document_xml_delta_bytes: u64,
    /// Informational only since issue #251 — the old `2 × inserted_bytes`
    /// number, kept as a column. Superseded by `secondary_bound_bytes`.
    pub bound_bytes: u64,
    /// Informational only since issue #251 — `document_xml_delta_bytes <=
    /// bound_bytes`. Superseded by `within_secondary_bound`.
    pub within_bound: bool,
    /// Issue #199 / #251 — bytes of the ORIGINAL `document.xml` the edited
    /// save rewrote: the span between the longest common prefix and suffix
    /// of the two parts. 0 means the save is a pure insertion (nothing of
    /// the source was lost or respelled); `document_xml_delta_bytes` alone
    /// cannot tell (a regeneration that DROPS bytes can hide inside the
    /// old bound). **This is the primary edit-drift bound (issue #251):
    /// a faithful save must have `source_bytes_rewritten == 0`.**
    #[serde(default)]
    pub source_bytes_rewritten: u64,
    /// Issue #199 — bytes of the edited part inside that span (the
    /// inserted text plus whatever markup carries it).
    #[serde(default)]
    pub edited_region_bytes: u64,
    /// Issue #250 — [`Self::source_bytes_rewritten`] for the SAME net edit
    /// made in track-changes mode (tracked insertion of the marker plus a
    /// few extra bytes, then a tracked delete of those extra bytes — the
    /// "backspace over my own insertion" path that removes text). A
    /// regenerated paragraph whose source markup went stale loses its
    /// source runs, so this count tracks the plain one only while every
    /// tracked edit path keeps `Paragraph::source_markup` in step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracked_source_bytes_rewritten: Option<u64>,
    /// Issue #250 — the edited paragraph's source markup is still in step
    /// with its text after the plain / tracked edit (`None`: the paragraph
    /// carries no source markup).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup_in_step: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracked_markup_in_step: Option<bool>,
    /// Issue #251 — `source_bytes_rewritten == 0`, spelled out as its own
    /// bool so a JSONL/report consumer doesn't have to re-derive the
    /// primary bound from the raw counter.
    #[serde(default)]
    pub fidelity_ok: bool,
    /// Issue #251 — the secondary (informational-turned-advisory) size
    /// bound: `2 × inserted_bytes` plus an allowance for any run(s) a
    /// faithful insertion had to create. See [`NEW_RUN_ALLOWANCE_BYTES`]
    /// for how the allowance is sized.
    #[serde(default)]
    pub new_run_allowance_bytes: u64,
    /// Issue #251 — `bound_bytes + new_run_allowance_bytes`.
    #[serde(default)]
    pub secondary_bound_bytes: u64,
    /// Issue #251 — `document_xml_delta_bytes <= secondary_bound_bytes`.
    #[serde(default)]
    pub within_secondary_bound: bool,
    /// Issue #251 — set only when `source_bytes_rewritten > 0`: a cheap
    /// substring-heuristic guess at which construct forced the rewrite
    /// (`hyperlink` / `comment anchor` / `form field` / `sdt` /
    /// `fldSimple` / `move` / `table` / `rPr` / `other`), cross-referenced
    /// against the filed root-cause issues #242-#249. Not a substitute for
    /// a real diff — see [`classify_rewrite`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewrite_cause: Option<String>,
}

/// Issue #282 — a comment added to an untouched paragraph and a comment
/// deleted from the source, each saved on its own: the anchors of a new
/// comment must be spliced into the replayed source bytes (a pure
/// insertion) and survive a re-read on the same text with their body in
/// `comments.xml`; a deleted comment's anchors must leave every replayed
/// byte (a pure deletion) and its body the comment parts.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CommentCheck {
    /// Top-level block index of the paragraph the comment was added to
    /// (the first untouched one with three characters); `None` when the
    /// document has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_block: Option<u32>,
    /// `document.xml` of the save is the original plus insertions only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_pure_insertion: Option<bool>,
    /// [`EditCheck::source_bytes_rewritten`] of that save (the single-
    /// region metric: two separate insertions count the bytes between).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_source_bytes_rewritten: Option<u64>,
    /// The re-read range covers the same text and the body round-tripped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_anchored: Option<bool>,
    /// The source comment deleted (the first ranged one), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_id: Option<u32>,
    /// `document.xml` of that save is the original minus deletions only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_pure_deletion: Option<bool>,
    /// Anchor pieces of the deleted id left in the saved `document.xml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_anchors_left: Option<u32>,
    /// The deleted comment re-reads as gone (no def, no range).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_gone: Option<bool>,
}

/// Issue #419 — the paragraph-property probe: the first untouched
/// top-level paragraph with a source `<w:pPr>` gets its start indent
/// moved by half an inch and is saved on its own. The per-child splice
/// must respell nothing but the `<w:ind>` element (or insert one).
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PprCheck {
    /// Top-level block index of the probed paragraph.
    pub block: u32,
    /// [`EditCheck::source_bytes_rewritten`] of that save.
    pub source_bytes_rewritten: u64,
    /// Bytes of the edited part inside the rewritten span.
    pub edited_region_bytes: u64,
    /// The whole difference lies inside one `<w:ind …/>` element.
    pub ind_only: bool,
    /// The re-read paragraph has the new indent.
    pub reread_ok: bool,
}

/// Issue #419 — see [`PprCheck`]. `None` when no paragraph qualifies.
fn ppr_check(archive: &DocxArchive, orig_xml: &[u8]) -> Option<PprCheck> {
    let doc = &archive.document;
    let (block, p) = doc.blocks.iter().enumerate().find_map(|(i, b)| match b {
        engine::Block::Paragraph(p)
            if !p.dirty
                && p.source_xml.is_some()
                && p.section_end.is_none()
                && p.source_markup
                    .as_deref()
                    .and_then(|m| m.ppr.as_ref())
                    .is_some_and(|sp| sp.xml.windows(6).any(|w| w == b"<w:pPr")) =>
        {
            Some((i as u32, p))
        }
        _ => None,
    })?;
    let ind = &p.props.indent;
    let pt = |twips: i32| twips as f32 / 20.0;
    let first_line = if ind.hanging_twips > 0 {
        -pt(ind.hanging_twips)
    } else {
        pt(ind.first_line_twips)
    };
    let new_start = pt(ind.start_twips) + 36.0;
    let at = engine::LogicalPos::new(engine::BlockPath::top(block), 0);
    let edited = doc.set_paragraph_indent(at.clone(), at, new_start, pt(ind.end_twips), first_line);
    let bytes = format_docx::write_docx(archive, &edited).ok()?;
    let xml = extract_doc_xml(&bytes).ok()?;
    let (prefix, rewritten, inserted) = rewritten_region(orig_xml, &xml);
    /* The whole difference is ONE `<w:ind …/>` element replaced (or
    inserted) at the point the two parts start to differ. */
    let ind_only = (|| {
        let from = prefix.saturating_sub(64);
        let pos = from + xml.get(from..)?.windows(7).position(|w| w == b"<w:ind ")?;
        let element_len = |x: &[u8]| x.iter().position(|&b| b == b'>').map(|e| e + 1);
        let new_len = element_len(&xml[pos..])?;
        let old_len = if orig_xml.get(pos..)?.starts_with(b"<w:ind ") {
            element_len(&orig_xml[pos..])?
        } else {
            0
        };
        Some(
            pos <= prefix
                && orig_xml[..pos] == xml[..pos]
                && orig_xml.get(pos + old_len..)? == xml.get(pos + new_len..)?,
        )
    })()
    .unwrap_or(false);
    let reread_ok = format_docx::read_docx(&bytes).is_ok_and(|back| {
        matches!(
            back.document.blocks.get(block as usize),
            Some(engine::Block::Paragraph(q))
                if q.props.indent.start_twips == (new_start * 20.0).round() as i32
        )
    });
    Some(PprCheck {
        block,
        source_bytes_rewritten: rewritten,
        edited_region_bytes: inserted,
        ind_only,
        reread_ok,
    })
}

/// Issue #371 — the `ModifyStyle` probe: one paragraph style (`Heading1`
/// when the document has it, else the first by id) gets its bold toggled
/// and the document is saved. Only that style's `<w:style>` element of
/// `styles.xml` — and its linked character style's (issue #801, the same
/// style in Word) — may change.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct StyleCheck {
    pub style_id: String,
    /// `styles.xml` bytes the save added or removed overall.
    pub styles_xml_delta_bytes: u64,
    /// The edited elements' own size change.
    pub element_delta_bytes: u64,
    /// Every byte outside the edited elements is unchanged.
    pub only_element: bool,
    /// The re-read style carries the new bold.
    pub reread_ok: bool,
}

/// Byte range of the top-level `<w:style … w:styleId="id">` element of a
/// `styles.xml` (a literal scan: the attribute as Word writes it).
fn style_element_range(xml: &[u8], id: &str) -> Option<(usize, usize)> {
    let needle = format!("w:styleId=\"{id}\"");
    let at = xml
        .windows(needle.len())
        .position(|w| w == needle.as_bytes())?;
    let start = xml[..at].windows(8).rposition(|w| w == b"<w:style")?;
    let close = b"</w:style>";
    let end = start + xml[start..].windows(close.len()).position(|w| w == close)? + close.len();
    Some((start, end))
}

/// Issue #371 — see [`StyleCheck`]. `None` when the document has no
/// styles part or no paragraph style.
fn style_check(archive: &DocxArchive) -> Option<StyleCheck> {
    let doc = &archive.document;
    let styles_name = archive.part_names.styles.as_str();
    let orig = archive
        .other_entries
        .iter()
        .find(|(n, _)| n == styles_name)
        .map(|(_, b)| b.clone())?;
    let mut ids: Vec<&String> = doc.styles.keys().collect();
    ids.sort();
    let id = if doc.styles.contains_key("Heading1") {
        "Heading1".to_string()
    } else {
        (*ids.first()?).clone()
    };
    style_element_range(&orig, &id)?;
    let bold = !doc.styles[&id].run.bold.unwrap_or(false);
    let patch = engine::SpanStyle {
        bold: Some(bold),
        ..Default::default()
    };
    let edited = doc.modify_style(&id, None, Some(patch), None, None);
    let bytes = format_docx::write_docx(archive, &edited).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).ok()?;
    let mut new = Vec::new();
    zip.by_name(styles_name).ok()?.read_to_end(&mut new).ok()?;
    /* The part without the edited elements. */
    let rest = |xml: &[u8]| {
        let mut out = xml.to_vec();
        for id in [Some(&id), doc.styles[&id].link.as_ref()]
            .into_iter()
            .flatten()
        {
            if let Some((start, end)) = style_element_range(&out, id) {
                out.drain(start..end);
            }
        }
        out
    };
    let (orig_rest, new_rest) = (rest(&orig), rest(&new));
    let only_element = orig_rest == new_rest;
    let edited_len = |xml: &[u8], rest: &[u8]| xml.len() - rest.len();
    let element_delta = edited_len(&new, &new_rest).abs_diff(edited_len(&orig, &orig_rest));
    let reread_ok = format_docx::read_docx(&bytes).is_ok_and(|back| {
        back.document
            .styles
            .get(&id)
            .is_some_and(|s| s.run.bold == Some(bold))
    });
    Some(StyleCheck {
        style_id: id,
        styles_xml_delta_bytes: new.len().abs_diff(orig.len()) as u64,
        element_delta_bytes: element_delta as u64,
        only_element,
        reread_ok,
    })
}

/// Issue #282 — `edited` is `orig` plus insertions only (a byte-level
/// minimal diff with no deletion; prefix and suffix are trimmed first, so
/// a local edit of a large part stays cheap).
fn is_pure_insertion(orig: &[u8], edited: &[u8]) -> bool {
    let Some(budget) = edited.len().checked_sub(orig.len()) else {
        return false;
    };
    format_docx::schema::anchor_patch::diff_by(
        orig.len(),
        edited.len(),
        |i, j| orig[i] == edited[j],
        budget,
    )
    .is_some_and(|ops| {
        !ops.iter()
            .any(|o| matches!(o, format_docx::schema::anchor_patch::Op::Delete(_)))
    })
}

/// Issue #282 — see [`CommentCheck`]. `None` when the document has
/// neither an untouched top-level paragraph with three characters to
/// comment on nor a source comment to delete.
fn comment_check(archive: &DocxArchive, orig_xml: &[u8]) -> Option<CommentCheck> {
    let doc = &archive.document;
    let mut check = CommentCheck::default();
    let target = doc.blocks.iter().enumerate().find_map(|(i, b)| match b {
        engine::Block::Paragraph(p)
            if !p.dirty && p.source_xml.is_some() && p.text.chars().count() >= 3 =>
        {
            Some((i as u32, p))
        }
        _ => None,
    });
    if let Some((block, p)) = target
        && let Some(lo) = p.text.char_indices().nth(1).map(|(i, _)| i as u32)
        && let Some(hi) = p.text.char_indices().last().map(|(i, _)| i as u32)
    {
        let path = engine::BlockPath::top(block);
        let (with_comment, id) = doc.insert_comment(
            engine::LogicalPos::new(path.clone(), lo),
            engine::LogicalPos::new(path, hi),
            "corpus-native probe".into(),
            "corpus-native".into(),
            "2026-01-01T00:00:00Z".into(),
        );
        let expected = with_comment
            .comment_ranges
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| {
                with_comment
                    .paragraph_at_path(&r.start.path)?
                    .text
                    .get(r.start.offset as usize..r.end.offset as usize)
                    .map(str::to_string)
            });
        check.insert_block = Some(block);
        if let Ok(bytes) = format_docx::write_docx(archive, &with_comment)
            && let Ok(xml) = extract_doc_xml(&bytes)
        {
            check.insert_pure_insertion = Some(is_pure_insertion(orig_xml, &xml));
            check.insert_source_bytes_rewritten = Some(rewritten_region(orig_xml, &xml).1);
            check.insert_anchored = Some(format_docx::read_docx(&bytes).is_ok_and(|back| {
                let d = &back.document;
                d.comment_defs.contains_key(&id)
                    && d.comment_ranges.iter().any(|r| {
                        r.id == id
                            && d.paragraph_at_path(&r.start.path).and_then(|p| {
                                p.text.get(r.start.offset as usize..r.end.offset as usize)
                            }) == expected.as_deref()
                    })
            }));
        }
    }
    if let Some(victim) = doc
        .comment_ranges
        .iter()
        .map(|r| r.id)
        .find(|id| doc.comment_defs.contains_key(id))
    {
        check.delete_id = Some(victim);
        let without = doc.delete_comment(victim);
        if let Ok(bytes) = format_docx::write_docx(archive, &without)
            && let Ok(xml) = extract_doc_xml(&bytes)
        {
            check.delete_pure_deletion = Some(is_pure_insertion(&xml, orig_xml));
            let text = String::from_utf8_lossy(&xml);
            let left = ["commentRangeStart", "commentRangeEnd", "commentReference"]
                .iter()
                .map(|el| text.matches(&format!("<w:{el} w:id=\"{victim}\"")).count() as u32)
                .sum();
            check.delete_anchors_left = Some(left);
            check.delete_gone = Some(format_docx::read_docx(&bytes).is_ok_and(|back| {
                !back.document.comment_defs.contains_key(&victim)
                    && back.document.comment_ranges.iter().all(|r| r.id != victim)
            }));
        }
    }
    (check.insert_block.is_some() || check.delete_id.is_some()).then_some(check)
}

/// Issue #250 — `Some(in step)` for the paragraph at `pos`, `None` when it
/// carries no source markup.
fn markup_in_step(doc: &engine::DocumentTree, pos: &engine::LogicalPos) -> Option<bool> {
    let p = doc.paragraph_at_path(&pos.path)?;
    let m = p.source_markup.as_deref()?;
    Some(m.offsets_valid(p.text.len()))
}

/// Issue #250 — the scripted edit made in track-changes mode: a tracked
/// insertion of the marker plus a few extra bytes, then a tracked delete
/// of the extra bytes (inside the reviewer's own pending insertion, so the
/// text is removed rather than marked). The net text equals the plain
/// edit's. `None` when the tracked pipeline panicked or failed to write.
fn tracked_edit(
    archive: &DocxArchive,
    end: engine::LogicalPos,
) -> Option<(engine::DocumentTree, Vec<u8>)> {
    const TRACKED_EXTRA: &str = "xyz";
    let author = String::from("corpus-native");
    let date = String::from("2026-01-01T00:00:00Z");
    panics::catch(|| {
        let doc = archive.document.tracked_insert_text(
            end.clone(),
            &format!("{EDIT_MARKER}{TRACKED_EXTRA}"),
            author.clone(),
            date.clone(),
        );
        let from = end.offset + EDIT_MARKER.len() as u32;
        let doc = doc.tracked_delete_range(
            engine::LogicalPos::new(end.path.clone(), from),
            engine::LogicalPos::new(end.path.clone(), from + TRACKED_EXTRA.len() as u32),
            author,
            date,
        );
        let bytes = format_docx::write_docx(archive, &doc).ok()?;
        Some((doc, bytes))
    })
    .ok()
    .flatten()
}

/// Issue #251 — per-new-`<w:r>` size allowance for the secondary bound.
///
/// The choice, documented per issue #251's ask: rather than one flat
/// allowance, count the actual number of new run-open tags the edit
/// needed (a cheap heuristic, [`count_run_open_tags`]) and multiply by a
/// fixed per-run cost. The minimal markup an empty run adds is exactly 43
/// bytes (`<w:r><w:t xml:space="preserve"></w:t></w:r>`, the shape issue
/// #251 measured); 48 rounds that up with a few bytes of slack for the
/// rare case a carried-over `<w:rPr>` needs to ride along too.
const NEW_RUN_ALLOWANCE_BYTES: u64 = 48;

/// Issue #251 — count `<w:r>` / `<w:r ...>` / `<w:r/>` run-element open
/// tags in a `document.xml` byte slice. A cheap heuristic (a literal-byte
/// scan, not a real XML walk): it only counts a `<w:r` match whose next
/// byte closes the element name (space, `>`, or `/`), so `<w:rPr>`,
/// `<w:rFonts>`, `<w:rsid...>` etc. never match. Good enough to size the
/// new-run allowance and to spot a construct that gained/lost runs; not a
/// substitute for `format_docx`'s real parser.
fn count_run_open_tags(xml: &[u8]) -> usize {
    xml.windows(4)
        .enumerate()
        .filter(|(i, w)| {
            *w == *b"<w:r" && matches!(xml.get(i + 4), Some(b' ') | Some(b'>') | Some(b'/'))
        })
        .count()
}

/// Issue #251 — priority-ordered substring markers used to guess which
/// construct forced an edited save to rewrite original bytes, cross-
/// referenced against the filed root-cause issues. Checked in order;
/// first match wins.
const REWRITE_CAUSE_MARKERS: &[(&str, &str)] = &[
    ("w:hyperlink", "hyperlink"),              // #242
    ("w:commentRangeStart", "comment anchor"), // #243
    ("w:commentRangeEnd", "comment anchor"),   // #243
    ("w:commentReference", "comment anchor"),  // #243
    ("w:ffData", "form field"),                // #244
    ("w:sdt", "sdt"),                          // #245
    ("w:fldSimple", "fldSimple"),              // #246
    ("_GoBack", "fldSimple"),                  // #246
    ("moveFrom", "move"),                      // #247
    ("moveTo", "move"),                        // #247
    ("w:tbl", "table"),                        // #248
    ("<w:tc", "table"),                        // #248
    ("<w:tr", "table"),                        // #248
    ("w:rPr", "rPr"),                          // #249
];

/// Bytes of context inspected on each side of the rewritten span when
/// classifying it — enough to see an immediately-enclosing element
/// (`<w:hyperlink>`, `<w:sdt>`) without walking the full tree. The
/// scripted edit always lands at `end_of_document()`, so the enclosing
/// construct is always close by.
const REWRITE_CAUSE_WINDOW: usize = 400;

/// Issue #251 — classify why an edited save rewrote original bytes, by a
/// cheap substring scan of the ORIGINAL xml around the rewritten span
/// (see [`REWRITE_CAUSE_MARKERS`] / [`REWRITE_CAUSE_WINDOW`]). Not a real
/// diff — good enough to bucket the corpus against issues #242-#249.
fn classify_rewrite(orig: &[u8], region_start: usize, region_len: u64) -> &'static str {
    if let Some(shape) = classify_one_byte_rewrite(orig, region_start, region_len) {
        return shape;
    }
    if let Some(shape) = classify_regen_shape(orig, region_start, region_len) {
        return shape;
    }
    let win_start = region_start.saturating_sub(REWRITE_CAUSE_WINDOW);
    let win_end = (region_start + region_len as usize + REWRITE_CAUSE_WINDOW).min(orig.len());
    let window = orig.get(win_start..win_end.max(win_start)).unwrap_or(&[]);
    let text = String::from_utf8_lossy(window);
    for (needle, label) in REWRITE_CAUSE_MARKERS {
        if text.contains(needle) {
            return label;
        }
    }
    "other"
}

/// Issue #248 — two one-byte "rewrites" that are really an insertion the
/// single-region metric cannot express, tagged by shape BEFORE the
/// substring markers (which would otherwise blame whatever construct is
/// nearby, typically a table):
///
/// - `"empty <w:p/>"` (#267): text typed into a self-closing `<w:p …/>`
///   opens it — the `/` of `/>` is the one rewritten byte;
/// - `"t preserve"` (#199 rule): a bare source `<w:t>` gains
///   `xml:space="preserve"` because the inserted text put whitespace at
///   its edge — two insertions (attribute + text) around the source `>`.
fn classify_one_byte_rewrite(
    orig: &[u8],
    region_start: usize,
    region_len: u64,
) -> Option<&'static str> {
    if region_len != 1 {
        return None;
    }
    let before = orig.get(..region_start)?;
    match orig.get(region_start)? {
        b'/' if orig.get(region_start + 1) == Some(&b'>') => {
            let tag_start = before.iter().rposition(|&b| b == b'<')?;
            let tag = &before[tag_start..];
            let is_p = tag.starts_with(b"<w:p")
                && matches!(tag.get(4), Some(b' ' | b'\t' | b'\r' | b'\n') | None);
            is_p.then_some("empty <w:p/>")
        }
        b'>' if before.ends_with(b"<w:t") => Some("t preserve"),
        _ => None,
    }
}

/// Issue #384 — the regeneration classes of `--regen-check`
/// ([`crate::regen`]), recognised by the shape of the rewritten region of
/// the ORIGINAL itself (never by a nearby construct, which would blame
/// every paragraph with a `<w:proofErr/>`): inside an `<w:instrText>`
/// (`instrText-space`), only whitespace (`whitespace`), holding a
/// `<w:proofErr/>` (`proofErr-order`) or an inline `<w:smartTag>` /
/// `<w:customXml>` tag (`smartTag`, issue #272).
fn classify_regen_shape(orig: &[u8], region_start: usize, region_len: u64) -> Option<&'static str> {
    let end = region_start.checked_add(region_len as usize)?;
    let region = orig.get(region_start..end)?;
    if region.is_empty() {
        return None;
    }
    let has = |needle: &[u8]| region.windows(needle.len()).any(|w| w == needle);
    if has(b"<w:smartTag") || has(b"</w:smartTag") || has(b"<w:customXml ") {
        return Some("smartTag");
    }
    let before = orig.get(..region_start)?;
    let last = |needle: &[u8]| before.windows(needle.len()).rposition(|w| w == needle);
    if let Some(open) = last(b"<w:instrText")
        && last(b"</w:instrText>").is_none_or(|close| close < open)
    {
        return Some("instrText-space");
    }
    if region.iter().all(u8::is_ascii_whitespace) {
        return Some("whitespace");
    }
    has(b"<w:proofErr").then_some("proofErr-order")
}

/// Issue #199 / #251 — `(prefix_len, original_span, edited_span)`: the
/// byte offset the ORIGINAL and edited parts start to differ at, and the
/// lengths of the region between the longest common prefix and the
/// longest common suffix of the two parts.
fn rewritten_region(orig: &[u8], edited: &[u8]) -> (usize, u64, u64) {
    let prefix = orig.iter().zip(edited).take_while(|(a, b)| a == b).count();
    let max_suffix = orig.len().min(edited.len()) - prefix;
    let suffix = orig
        .iter()
        .rev()
        .zip(edited.iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    (
        prefix,
        (orig.len() - prefix - suffix) as u64,
        (edited.len() - prefix - suffix) as u64,
    )
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DocResult {
    pub path: String,
    pub size_bytes: u64,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panic_signature: Option<String>,
    pub elapsed_ms: u128,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paragraph_count: Option<u32>,
    /// Issue #556 — the top-level paragraphs (the [`Self::paragraph_count`]
    /// population) that name no style the document defines: the ones
    /// formatted with the DEFAULT paragraph style when the document has
    /// one ([`Self::default_paragraph_style`]) — whose layout #556 changed
    /// when that style carries formatting ([`Self::default_style_formats`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unstyled_paragraphs: Option<u32>,
    /// Issue #556 — the default paragraph style's id (`Normal`, `a`,
    /// `Standard`, …); absent when the document defines none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_paragraph_style: Option<String>,
    /// Issue #556 — the default paragraph style carries paragraph or run
    /// formatting (so its unstyled paragraphs lay out differently since
    /// #556); absent when the document defines no default style.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_style_formats: Option<bool>,
    /// Issue #558 — the runs of the top-level paragraphs that name no
    /// character style (spans without `<w:rStyle>`, and the text no span
    /// covers): the ones the DEFAULT character style formats — whose
    /// layout #558 changed when that style carries formatting
    /// ([`Self::default_char_style_formats`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unstyled_runs: Option<u32>,
    /// Issue #558 — the document's default character style carries run
    /// formatting (`DocumentTree::default_char_style` is set).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_char_style_formats: Option<bool>,
    /// Pages of the document as it was written and read again;
    /// [`Self::engine_page_count`] are those before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_count_after: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_count_stable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plain_text_equal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sibling_bytes_identical: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sibling_drift_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_xml_unchanged: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_xml_delta_noedit_bytes: Option<u64>,
    /// Issue #112 — `document.xml` reproduced byte for byte by the
    /// zero-edit resave (the size delta above can be 0 while the bytes
    /// still differ).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_xml_byte_identical: Option<bool>,
    /// Issue #112 — raw offset of the first differing byte (see
    /// [`crate::drift`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_drift_offset: Option<usize>,
    /// Issue #112 — innermost element of the ORIGINAL part the first
    /// differing byte falls in (`w:sectPr`, `#text`, `<prolog>`, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_drift_element: Option<String>,
    /// Issue #112 — `parent/element` bucket key for the drift histogram
    /// (`w:body/w:sdt`, `/w:document`, `<prolog>`, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_drift_context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf_bytes_len: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf_pages: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_check: Option<EditCheck>,
    /// Issue #134 — the live editor's save path (`format_docx::save_docx`,
    /// what engine-wasm `SaveDocx` / `SaveDocument` call with the tree
    /// alone, using its retained `source_package`): every source sibling
    /// entry re-emitted byte-identical, none dropped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_save_siblings_identical: Option<bool>,
    /// Issue #134 — the UI-path save is byte-identical to the harness
    /// path (`write_docx` against the source archive), for the zero-edit
    /// save and — with the scripted edit — the edited one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_save_matches_write_docx: Option<bool>,
    /// Issue #282 — see [`CommentCheck`] (with the scripted edit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment_check: Option<CommentCheck>,
    /// Issue #419 — see [`PprCheck`] (with the scripted edit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ppr_check: Option<PprCheck>,
    /// Issue #371 — see [`StyleCheck`] (with the scripted edit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_check: Option<StyleCheck>,
    /// Issue #318 — wall-clock ms of the PRODUCTION layout
    /// (`engine-wasm`'s `Engine::build_pages`: the real table grid +
    /// autofit, header/footer bands, notes, wrap convergence), driven
    /// through the canvas-less `fuzz-native` surface: what a worker spends
    /// before its first paint.
    /// Absent when the stage was skipped (`--no-engine-layout`) or did
    /// not finish inside `--layout-budget-ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_layout_ms: Option<u128>,
    /// Issue #318 — page count of the production layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_page_count: Option<usize>,
    /// Issue #418 — CPU milliseconds (user + system) the production
    /// layout consumed. THIS is what `--layout-budget-ms` bounds: wall
    /// clock stretches under machine load (two different documents
    /// "timed out" at load 30-60 and lay out in 2-3.5 s alone), CPU time
    /// does not. Also set on a timeout (the CPU spent when the layout
    /// was abandoned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_layout_cpu_ms: Option<u128>,
    /// Issue #418 — wall-clock ms the production layout was observed to
    /// take: the full duration when it finished (same value as
    /// [`Self::engine_layout_ms`]), the time at which it was abandoned on
    /// a timeout. Together with the CPU column it tells a load-inflated
    /// run (wall >> cpu) from a genuinely slow one (cpu ~ wall).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_layout_wall_ms: Option<u128>,
    /// Issue #418 — present when the first attempt at this document
    /// timed out and it was run a second time, alone. If `recovered`,
    /// the record IS the second (non-timeout) attempt and the first was
    /// a false timeout (load); otherwise the record is the second
    /// timeout too, i.e. a CONFIRMED one - the only kind
    /// `tools/corpus/report.mjs` flags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_retry: Option<TimeoutRetry>,
    /// Issue #318 — `layout::geometry_fingerprint` of the production
    /// layout (hex), so two corpus runs on two builds of the engine can
    /// be diffed document by document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_fingerprint: Option<String>,
    /// Issue #318 — every `LayoutDegradeReason` the production layout
    /// reported (`Event::Painted.layout_degraded`), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub engine_degradations: Vec<String>,
    /// Issue #379 — ms a second full production layout took with every
    /// cross-paint layout cache warm (paragraph LRU + content-keyed table
    /// cache): the repaint an edit elsewhere triggers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_repaint_ms: Option<u128>,
    /// Issue #379 — whether that warm repaint reproduced the cold layout
    /// exactly (page count, geometry fingerprint, degradations). `false`
    /// is a cache bug — `tools/corpus/report.mjs` flags it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_repaint_consistent: Option<bool>,
    /// Issue #355 — how the document's runs resolve theme fonts. Absent
    /// when the read failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_fonts: Option<ThemeFontCensus>,
    /// Issue #329 — the font substitutions the editor's boot faces make
    /// for the document. Absent when the read failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_substitutions: Option<SubstitutionCensus>,
    /// Issues #325 / #394 — the parts the reader re-prefixed into the
    /// canonical namespace spelling (`DocxWarning::NonCanonicalNamespaces`
    /// with `normalized`) and, issue #434, the malformed parts it repaired
    /// up front (`DocxWarning::MalformedPart` with `repaired`): each is
    /// regenerate-only, so its zero-edit save
    /// re-emits the normalised bytes, not the source's — a fidelity cost
    /// the sibling / `document.xml` identity columns (which compare the
    /// archive as read) do not show. Empty for canonical packages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub normalized_parts: Vec<String>,
    /// Issue #501 - how many `<w:sz>` / `<w:szCs>` values the reader
    /// clamped into Word's 1..=1638 pt (`DocxWarning::MeasureClamped`
    /// naming `w:sz/@w:val` or `w:szCs/@w:val`; the reader's warning list
    /// is capped, so a large count is a lower bound). 0 for a document
    /// whose sizes were all in range.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub font_size_clamps: usize,
    /// Issue #503 - how many `<w:pgMar>` margins the reader repaired
    /// because the four together left less than 0.1 in of text area
    /// (`DocxWarning::MeasureClamped` naming `w:pgMar/@w:...` with the
    /// "margins leave" note; the warning list is capped, so a large count
    /// is a lower bound).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub margin_text_area_clamps: usize,
    /// Issue #503 - how many page / paragraph point attributes the reader
    /// clamped into Word's 22 in (`DocxWarning::MeasureClamped` naming
    /// `w:pgSz` / `w:pgMar` / `w:ind` / `w:spacing` / `w:tab` / `w:cols`
    /// attributes - the measure reader's per-attribute clamp, #349/#407,
    /// plus the margin repair above; capped list, lower bound).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub point_field_clamps: usize,
    /// Issue #503 (residue) - how many border `w:sz` widths the reader
    /// clamped into Word's 2..=48 eighths of a point
    /// (`DocxWarning::MeasureClamped` naming `w:top/@w:sz` ... on a
    /// paragraph, cell, table or page border edge; capped list, lower
    /// bound).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub border_width_clamps: usize,
    /// Issue #503 (residue) - how many `<w:tabs>` lists held more than
    /// Word's 64 stops and were cut to the first 64
    /// (`DocxWarning::MeasureClamped` naming `w:tabs`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tab_list_clamps: usize,
    /// Issue #384 — `--regen-check`: every clean paragraph regenerated
    /// with no edit and compared with its source bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regen_check: Option<crate::regen::RegenCheck>,
    /// Issue #434 — the MAIN part is among `normalized_parts`: its zero-edit
    /// save re-emits the normalised / repaired bytes by design, so the
    /// `document.xml` identity column does not count it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub main_part_regenerate_only: bool,
}

/// Issue #355 — theme-font resolution over every paragraph (body, table
/// cells, headers / footers): each style span and each unstyled stretch
/// is one "run", resolved (`SpanStyle::resolve_font` over the run
/// cascade) for the text it actually holds — the Latin slot when it has
/// non-Arabic letters (the slot of its first one: `FontClass::leading`), the
/// complex-script slot when it has Arabic.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ThemeFontCensus {
    /// The package has a theme part.
    pub has_theme: bool,
    /// Runs inspected.
    pub runs: u64,
    /// Runs whose Latin face comes from the theme.
    pub latin_from_theme: u64,
    /// Runs whose complex-script (Arabic) face comes from the theme.
    pub cs_from_theme: u64,
    /// Runs with a theme-resolved face for some class and no explicit
    /// family — before #355 they fell to the font stack's fallback.
    pub newly_resolved: u64,
    /// The distinct theme faces those runs resolve to, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<String>,
}

impl ThemeFontCensus {
    fn of(doc: &engine::DocumentTree) -> ThemeFontCensus {
        fn walk(blocks: &[engine::Block], f: &mut impl FnMut(&engine::Paragraph)) {
            for b in blocks {
                match b {
                    engine::Block::Paragraph(p) => f(p),
                    engine::Block::Table(t) => {
                        for row in &t.rows {
                            for cell in &row.cells {
                                walk(&cell.blocks, f);
                            }
                        }
                    }
                }
            }
        }
        let theme = doc.theme.as_deref();
        let mut c = ThemeFontCensus {
            has_theme: theme.is_some(),
            ..Default::default()
        };
        let mut faces = std::collections::BTreeSet::new();
        let mut visit = |p: &engine::Paragraph| {
            /* Issue #558 — through the engine's one text-style fold (the
            default character style under a run naming none). */
            let styles = doc.style_cascade();
            let base = doc.resolve_style_run_cascade(p.style_id.as_deref());
            let plain = styles.text_style(&base, None);
            /* `(style, text)` per span plus every unstyled gap. */
            let mut runs: Vec<(engine::SpanStyle, &str)> = Vec::new();
            let mut cursor = 0usize;
            for r in &p.spans {
                let (s, e) = (r.start as usize, r.end as usize);
                if s > cursor {
                    runs.push((plain.clone(), p.text.get(cursor..s).unwrap_or("")));
                }
                runs.push((
                    styles.text_style(&base, Some(&r.style)),
                    p.text.get(s..e).unwrap_or(""),
                ));
                cursor = cursor.max(e);
            }
            if cursor < p.text.len() {
                runs.push((plain.clone(), p.text.get(cursor..).unwrap_or("")));
            }
            let arabic = |ch: char| matches!(ch, '\u{0600}'..='\u{08FF}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}');
            for (style, text) in runs {
                c.runs += 1;
                let latin = text
                    .chars()
                    .any(|ch| ch.is_alphanumeric() && !arabic(ch))
                    .then(|| style.resolve_font(theme, engine::FontClass::leading(text), None))
                    .flatten();
                let cs = text
                    .chars()
                    .any(arabic)
                    .then(|| {
                        style.resolve_font(theme, engine::FontClass::ComplexScript, Some("Arab"))
                    })
                    .flatten();
                let mut themed = false;
                for (r, count) in [(latin, &mut c.latin_from_theme), (cs, &mut c.cs_from_theme)] {
                    if let Some(r) = r.filter(|r| r.from_theme) {
                        *count += 1;
                        themed = true;
                        faces.insert(r.family.display_name().to_string());
                    }
                }
                if themed && style.font_family.is_none() && style.raw_font_family.is_none() {
                    c.newly_resolved += 1;
                }
            }
        };
        let body: Vec<engine::Block> = doc.blocks.iter().cloned().collect();
        walk(&body, &mut visit);
        for blocks in doc.headers.values().chain(doc.footers.values()) {
            walk(blocks, &mut visit);
        }
        c.faces = faces.into_iter().collect();
        c
    }
}

/// Issue #329 — what the editor substitutes for the families a document
/// names (`engine_wasm::Engine::font_substitutions_for_tools` against the
/// shell's boot faces, `fonts::editor_stack`): the walk behind
/// `Event::DocumentLoaded.substituted`, one entry per (family, slot).
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct SubstitutionCensus {
    /// Latin-slot substitutions, `"Calibri→Carlito"`, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub latin: Vec<String>,
    /// Complex-script substitutions, `"Arial→Noto Naskh Arabic"`, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub complex_script: Vec<String>,
    /// How many of them are metric-compatible (widths kept).
    pub metric_compatible: u32,
}

impl SubstitutionCensus {
    pub fn of(doc: &engine::DocumentTree, stack: &text_pipeline::FontStack) -> SubstitutionCensus {
        let mut c = SubstitutionCensus::default();
        for s in engine_wasm::Engine::font_substitutions_for_tools(doc, stack) {
            let entry = format!("{}→{}", s.family, s.substitute);
            if s.slot == bridge::FontSlot::ComplexScript {
                c.complex_script.push(entry);
            } else {
                c.latin.push(entry);
            }
            c.metric_compatible += u32::from(s.metric_compatible);
        }
        c
    }

    /// Substitutions in both slots.
    pub fn total(&self) -> usize {
        self.latin.len() + self.complex_script.len()
    }
}

/// Issue #318 — the production-layout stage's switches.
#[derive(Debug, Clone, Copy)]
pub struct EngineLayoutOpts {
    /// Run the stage at all (`--no-engine-layout` turns it off).
    pub enabled: bool,
    /// Per-document budget (`--layout-budget-ms`), in **CPU** time since
    /// issue #418 (wall-clock only where the OS gives no process CPU
    /// clock), with a wall-clock backstop of [`WALL_BUDGET_FACTOR`] x the
    /// budget so a layout that blocks without burning CPU still ends. A
    /// layout still running past it is reported as [`Outcome::Timeout`] with stage
    /// `engine_layout` — every other column of the record is kept — and
    /// the worker process exits, abandoning the layout thread. The
    /// driver's `--timeout-secs` stays the hard backstop for the rest of
    /// the pipeline.
    pub budget: Duration,
}

impl DocResult {
    fn new(path: &str, size_bytes: u64) -> Self {
        Self {
            path: path.to_string(),
            size_bytes,
            outcome: Outcome::Ok,
            stage: None,
            message: None,
            panic_signature: None,
            elapsed_ms: 0,
            paragraph_count: None,
            unstyled_paragraphs: None,
            default_paragraph_style: None,
            default_style_formats: None,
            unstyled_runs: None,
            default_char_style_formats: None,
            page_count_after: None,
            page_count_stable: None,
            plain_text_equal: None,
            sibling_bytes_identical: None,
            sibling_drift_bytes: None,
            document_xml_unchanged: None,
            document_xml_delta_noedit_bytes: None,
            document_xml_byte_identical: None,
            first_drift_offset: None,
            first_drift_element: None,
            first_drift_context: None,
            pdf_bytes_len: None,
            pdf_pages: None,
            edit_check: None,
            ui_save_siblings_identical: None,
            ui_save_matches_write_docx: None,
            comment_check: None,
            ppr_check: None,
            style_check: None,
            engine_layout_ms: None,
            engine_layout_cpu_ms: None,
            engine_layout_wall_ms: None,
            timeout_retry: None,
            engine_page_count: None,
            engine_fingerprint: None,
            theme_fonts: None,
            font_substitutions: None,
            engine_degradations: Vec::new(),
            engine_repaint_ms: None,
            engine_repaint_consistent: None,
            normalized_parts: Vec::new(),
            font_size_clamps: 0,
            margin_text_area_clamps: 0,
            point_field_clamps: 0,
            border_width_clamps: 0,
            tab_list_clamps: 0,
            regen_check: None,
            main_part_regenerate_only: false,
        }
    }

    /// Built by `main.rs` when a document's worker subprocess doesn't exit
    /// within the wall-clock budget — see [`Outcome::Timeout`].
    pub fn timed_out(path: &str, size_bytes: u64, timeout_secs: u64) -> Self {
        let mut rec = Self::new(path, size_bytes);
        rec.outcome = Outcome::Timeout;
        rec.message = Some(format!("exceeded {timeout_secs}s wall-clock budget"));
        rec.elapsed_ms = (timeout_secs as u128) * 1000;
        rec
    }

    /// Built by `main.rs` when a document's worker subprocess died without
    /// producing a valid JSON record — see [`Outcome::Crash`].
    pub fn crashed(path: &str, size_bytes: u64, message: &str) -> Self {
        let mut rec = Self::new(path, size_bytes);
        rec.outcome = Outcome::Crash;
        rec.message = Some(truncate(message, MAX_MESSAGE_LEN));
        rec
    }

    fn mark_panic(&mut self, stage: &str, p: &CaughtPanic) {
        self.outcome = Outcome::Panic;
        self.stage = Some(stage.to_string());
        self.message = Some(truncate(&p.message, MAX_MESSAGE_LEN));
        self.panic_signature = Some(panics::normalize_signature(stage, &p.location, &p.message));
    }

    fn mark_error(&mut self, stage: &str, message: &str) {
        self.outcome = Outcome::Error;
        self.stage = Some(stage.to_string());
        self.message = Some(truncate(message, MAX_MESSAGE_LEN));
    }
}

/// Cap a message before it goes in the JSONL — a handful of pathological
/// inputs could otherwise produce a multi-megabyte panic/error string
/// (e.g. a `Debug`-formatted giant XML fragment) and blow up both the
/// per-line JSON size and, worse, the pipe buffer `main.rs`'s subprocess
/// wrapper reads a worker's stdout through.
const MAX_MESSAGE_LEN: usize = 4000;

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...<truncated>", &s[..end])
}

/// Issue #556 — the effect size of the default paragraph style: which
/// style it is, whether it formats anything, and how many top-level
/// paragraphs take it because they name no style the document defines
/// (the engine's own rule, `StyleCascade::applied_style`).
fn default_style_census(doc: &engine::DocumentTree, rec: &mut DocResult) {
    if let Some(default) = doc.style_cascade().default_style() {
        rec.default_paragraph_style = Some(default.id.clone());
        rec.default_style_formats = Some(
            default.para != engine::ParaProperties::default()
                || default.run != engine::SpanStyle::default(),
        );
    }
    let unstyled = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            engine::Block::Paragraph(p) => Some(p),
            engine::Block::Table(_) => None,
        })
        .filter(|p| {
            p.style_id
                .as_deref()
                .is_none_or(|id| !doc.styles.contains_key(id))
        })
        .count();
    rec.unstyled_paragraphs = Some(unstyled as u32);
    /* Issue #558 — the default CHARACTER style: does it format anything,
    and how many top-level runs name no character style (the ones it
    formats — `StyleCascade::text_style`'s rule)? */
    rec.default_char_style_formats = Some(doc.style_cascade().default_character().is_some());
    rec.unstyled_runs = Some(
        doc.blocks
            .iter()
            .filter_map(|b| match b {
                engine::Block::Paragraph(p) => Some(unstyled_runs_of(p)),
                engine::Block::Table(_) => None,
            })
            .sum::<usize>() as u32,
    );
}

/// Issue #558 — the runs of `p` that name no character style: every span
/// without one, plus every stretch of text no span covers.
fn unstyled_runs_of(p: &engine::Paragraph) -> usize {
    let mut runs = 0;
    let mut cursor = 0u32;
    for s in &p.spans {
        runs += usize::from(s.start > cursor);
        runs += usize::from(s.style.char_style.is_none());
        cursor = cursor.max(s.end);
    }
    runs + usize::from((cursor as usize) < p.text.len())
}

fn extract_doc_xml(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut file = archive.by_name("word/document.xml")?;
    let mut out = Vec::new();
    file.read_to_end(&mut out)?;
    Ok(out)
}

/// Sibling-entry byte-identity (`.claude/rules/docx.md` invariant #1):
/// every non-`word/document.xml` archive entry must survive a save
/// verbatim. Returns `(identical, drift_bytes)` — drift is the summed size
/// delta of every entry that changed, plus the full size of any entry that
/// went missing.
fn compare_siblings(a: &DocxArchive, b: &DocxArchive) -> (bool, u64) {
    let mut identical = true;
    let mut drift: u64 = 0;
    for (name, bytes_a) in &a.other_entries {
        match b.other_entries.iter().find(|(n, _)| n == name) {
            Some((_, bytes_b)) if bytes_b == bytes_a => {}
            Some((_, bytes_b)) => {
                identical = false;
                drift += bytes_a.len().abs_diff(bytes_b.len()) as u64;
            }
            None => {
                identical = false;
                drift += bytes_a.len() as u64;
            }
        }
    }
    (identical, drift)
}

/// Run the full pipeline on one document's raw bytes. `path_label` is the
/// path relative to the corpus root, used only for the JSONL record and
/// panic-reproduction pointer — never touched as a filesystem path here.
pub fn run_one(
    path_label: &str,
    bytes: &[u8],
    with_edit: bool,
    dump_drift: Option<&std::path::Path>,
    engine_opts: EngineLayoutOpts,
    regen_check: bool,
) -> DocResult {
    let mut rec = DocResult::new(path_label, bytes.len() as u64);
    let overall_start = Instant::now();
    /* Issue #112 — `--dump-drift DIR`: write the original and the resaved
    `document.xml` of every document that does not round-trip byte for
    byte (or whose resave fails the well-formedness guard) so the drift
    can be diffed by hand. */
    let dump = |suffix: &str, xml: &[u8]| {
        if let Some(dir) = dump_drift {
            let stem = drift_dump_stem(path_label);
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join(format!("{stem}.{suffix}.xml")), xml);
        }
    };

    /* Issue #380 - the production layout needs only a document that READS.
    `read_doc` is set the moment `read_docx_1` succeeds; every early return
    below (a failed or panicked later stage) runs the engine-layout stage
    first, so a document that dies at the round trip still reports its
    layout time / page count / degradations. `n/a` (all columns `None`)
    stays reserved for files `read_docx` itself rejects. */
    let mut read_doc: Option<engine::DocumentTree> = None;
    macro_rules! bail_with_layout {
        () => {{
            if engine_opts.enabled
                && let Some(doc) = read_doc.as_ref()
            {
                engine_layout(&mut rec, doc, None, engine_opts.budget);
            }
            rec.elapsed_ms = overall_start.elapsed().as_millis();
            return rec;
        }};
    }

    macro_rules! stage {
        ($stage:literal, $expr:expr) => {{
            match panics::catch(|| $expr) {
                Ok(Ok(v)) => v,
                Ok(Err(e)) => {
                    rec.mark_error($stage, &e.to_string());
                    bail_with_layout!();
                }
                Err(p) => {
                    rec.mark_panic($stage, &p);
                    bail_with_layout!();
                }
            }
        }};
    }
    macro_rules! stage_infallible {
        ($stage:literal, $expr:expr) => {{
            match panics::catch(|| $expr) {
                Ok(v) => v,
                Err(p) => {
                    rec.mark_panic($stage, &p);
                    bail_with_layout!();
                }
            }
        }};
    }

    /* 1. read_docx. */
    let archive_a: DocxArchive = stage!("read_docx_1", format_docx::read_docx(bytes));
    read_doc = Some(archive_a.document.clone());
    rec.paragraph_count = Some(archive_a.document.paragraph_count());
    default_style_census(&archive_a.document, &mut rec);
    rec.theme_fonts = Some(ThemeFontCensus::of(&archive_a.document));
    rec.font_substitutions = Some(SubstitutionCensus::of(
        &archive_a.document,
        crate::fonts::editor_stack_cached(),
    ));
    rec.normalized_parts = archive_a
        .warnings
        .iter()
        .filter_map(|w| match w {
            format_docx::DocxWarning::NonCanonicalNamespaces {
                part,
                normalized: true,
                ..
            }
            | format_docx::DocxWarning::MalformedPart {
                part,
                repaired: true,
                ..
            } => Some(part.clone()),
            _ => None,
        })
        .collect();
    rec.main_part_regenerate_only = rec.normalized_parts.contains(&archive_a.part_names.main);
    rec.font_size_clamps = archive_a
        .warnings
        .iter()
        .filter(|w| {
            matches!(w, format_docx::DocxWarning::MeasureClamped { attr, .. }
                if attr == "w:sz/@w:val" || attr == "w:szCs/@w:val")
        })
        .count();
    rec.margin_text_area_clamps = archive_a
        .warnings
        .iter()
        .filter(|w| {
            matches!(w, format_docx::DocxWarning::MeasureClamped { attr, value, .. }
                if attr.starts_with("w:pgMar/@") && value.contains("margins leave"))
        })
        .count();
    rec.point_field_clamps = archive_a
        .warnings
        .iter()
        .filter(|w| {
            matches!(w, format_docx::DocxWarning::MeasureClamped { attr, .. }
                if ["w:pgSz/", "w:pgMar/", "w:ind/", "w:spacing/", "w:tab/", "w:cols/"]
                    .iter()
                    .any(|p| attr.starts_with(p)))
        })
        .count();
    rec.border_width_clamps = archive_a
        .warnings
        .iter()
        .filter(|w| {
            matches!(w, format_docx::DocxWarning::MeasureClamped { attr, .. }
                if attr.starts_with("w:") && attr.ends_with("/@w:sz"))
        })
        .count();
    rec.tab_list_clamps = archive_a
        .warnings
        .iter()
        .filter(|w| matches!(w, format_docx::DocxWarning::MeasureClamped { attr, .. } if attr == "w:tabs"))
        .count();

    /* 2. write_docx with NO edits — the "unchanged" resave. */
    let resaved_bytes: Vec<u8> = stage!(
        "write_docx_noedit",
        format_docx::write_docx(&archive_a, &archive_a.document)
    );

    /* Issue #112 — dump a drifting resave before any guard can end the
    record, so a malformed resave is diffable too. */
    if let (Ok(orig), Ok(resaved)) = (extract_doc_xml(bytes), extract_doc_xml(&resaved_bytes))
        && orig != resaved
    {
        dump("orig", &orig);
        dump("resaved", &resaved);
    }

    /* 2b. Issue #110 — strict well-formedness of the saved part, BEFORE
    our own reader gets a say. A misaligned passthrough splice is
    unparseable XML; it must surface as its own stage, never as a
    downstream "read_docx_2" error or a byte-delta number. */
    stage!(
        "wellformed_noedit",
        format_docx::check_document_xml_well_formed(&resaved_bytes)
    );

    /* 3. read_docx again. */
    let archive_b: DocxArchive = stage!("read_docx_2", format_docx::read_docx(&resaved_bytes));

    /* 4a. Sibling parts byte-identical. */
    let (sibling_identical, sibling_drift) = compare_siblings(&archive_a, &archive_b);
    rec.sibling_bytes_identical = Some(sibling_identical);
    rec.sibling_drift_bytes = Some(sibling_drift);

    /* 4b. `document.xml` unchanged when nothing was edited. */
    if let (Ok(doc_xml_orig), Ok(doc_xml_resaved)) =
        (extract_doc_xml(bytes), extract_doc_xml(&resaved_bytes))
    {
        let delta = (doc_xml_resaved.len() as i64 - doc_xml_orig.len() as i64).unsigned_abs();
        rec.document_xml_unchanged = Some(delta == 0);
        rec.document_xml_delta_noedit_bytes = Some(delta);
        /* Issue #112 — true byte identity + the construct the first
        differing byte belongs to, so the corpus histograms by bucket. */
        match drift::first_difference(&doc_xml_orig, &doc_xml_resaved) {
            None => rec.document_xml_byte_identical = Some(true),
            Some(offset) => {
                let point = drift::locate(&doc_xml_orig, offset);
                rec.document_xml_byte_identical = Some(false);
                rec.first_drift_offset = Some(point.offset);
                rec.first_drift_element = Some(point.element);
                rec.first_drift_context = Some(point.context);
            }
        }
    }

    /* 4c. No text loss. */
    let plain_a = archive_a.document.to_plain_text();
    let plain_b = archive_b.document.to_plain_text();
    rec.plain_text_equal = Some(plain_a == plain_b);

    /* 4d. Issue #134 — the UI save path. The live editor holds only the
    tree; `save_docx` must find the retained source package on it and
    write through `write_docx`, not synthesize a minimal package. */
    let ui_bytes: Vec<u8> = stage!(
        "ui_save_noedit",
        format_docx::save_docx(&archive_a.document)
    );
    stage!(
        "ui_save_wellformed",
        format_docx::check_document_xml_well_formed(&ui_bytes)
    );
    rec.ui_save_matches_write_docx = Some(ui_bytes == resaved_bytes);
    let archive_ui: DocxArchive = stage!("ui_save_reread", format_docx::read_docx(&ui_bytes));
    rec.ui_save_siblings_identical = Some(compare_siblings(&archive_a, &archive_ui).0);

    /* 5. Optional scripted edit + the issue #251 fidelity bound
    (`.claude/rules/docx.md`). Mirrors `tools/roundtrip`'s default-mode
    check: edit the FIRST parse, save, compare `document.xml` against the
    ORIGINAL file's bytes. */
    if with_edit {
        let end = stage_infallible!("edit_end_of_document", archive_a.document.end_of_document());
        let edited_doc = stage_infallible!(
            "edit_insert_text",
            archive_a.document.insert_text(end.clone(), EDIT_MARKER)
        );
        let edited_bytes: Vec<u8> = stage!(
            "edit_write_docx",
            format_docx::write_docx(&archive_a, &edited_doc)
        );
        /* Issue #134 — the UI path writes the same edited file. */
        let ui_edited: Vec<u8> = stage!("ui_save_edit", format_docx::save_docx(&edited_doc));
        if ui_edited != edited_bytes {
            rec.ui_save_matches_write_docx = Some(false);
        }
        /* Issue #110 — same strict guard on the edited save. */
        stage!(
            "wellformed_edit",
            format_docx::check_document_xml_well_formed(&edited_bytes)
        );
        if let (Ok(doc_xml_orig), Ok(doc_xml_edited)) =
            (extract_doc_xml(bytes), extract_doc_xml(&edited_bytes))
        {
            let delta = (doc_xml_edited.len() as i64 - doc_xml_orig.len() as i64).unsigned_abs();
            let bound = (EDIT_MARKER.len() as u64) * 2;
            let (rewrite_start, source_bytes_rewritten, edited_region_bytes) =
                rewritten_region(&doc_xml_orig, &doc_xml_edited);
            let fidelity_ok = source_bytes_rewritten == 0;
            let new_runs = count_run_open_tags(&doc_xml_edited)
                .saturating_sub(count_run_open_tags(&doc_xml_orig))
                as u64;
            let new_run_allowance_bytes = new_runs * NEW_RUN_ALLOWANCE_BYTES;
            let secondary_bound_bytes = bound + new_run_allowance_bytes;
            let within_secondary_bound = delta <= secondary_bound_bytes;
            let rewrite_cause = (!fidelity_ok).then(|| {
                classify_rewrite(&doc_xml_orig, rewrite_start, source_bytes_rewritten).to_string()
            });
            /* Issue #199 / #251 — `--dump-drift DIR` also dumps an edited
            save that breaks the fidelity or secondary bound, so the
            regeneration drift can be diffed against the original. */
            if !fidelity_ok || !within_secondary_bound {
                dump("edit-orig", &doc_xml_orig);
                dump("edited", &doc_xml_edited);
            }
            /* Issue #250 — the same net edit in track-changes mode. */
            let (tracked_source_bytes_rewritten, tracked_markup_in_step) =
                match tracked_edit(&archive_a, end.clone()) {
                    Some((doc, bytes)) => (
                        extract_doc_xml(&bytes)
                            .ok()
                            .map(|x| rewritten_region(&doc_xml_orig, &x).1),
                        markup_in_step(&doc, &end),
                    ),
                    None => (None, None),
                };
            rec.edit_check = Some(EditCheck {
                inserted_bytes: EDIT_MARKER.len(),
                document_xml_delta_bytes: delta,
                bound_bytes: bound,
                within_bound: delta <= bound,
                source_bytes_rewritten,
                edited_region_bytes,
                tracked_source_bytes_rewritten,
                markup_in_step: markup_in_step(&edited_doc, &end),
                tracked_markup_in_step,
                fidelity_ok,
                new_run_allowance_bytes,
                secondary_bound_bytes,
                within_secondary_bound,
                rewrite_cause,
            });
            /* Issue #282 — comments on untouched paragraphs. */
            rec.comment_check =
                stage_infallible!("comment_check", comment_check(&archive_a, &doc_xml_orig));
            /* Issue #419 — a paragraph-property change. */
            rec.ppr_check = stage_infallible!("ppr_check", ppr_check(&archive_a, &doc_xml_orig));
            /* Issue #371 — a style edit. */
            rec.style_check = stage_infallible!("style_check", style_check(&archive_a));
        }
    }

    /* 5b. Issue #384 — `--regen-check`: regenerate every clean paragraph
    with no edit; `--dump-drift DIR` also writes each mismatching pair. */
    if regen_check {
        let report = stage!(
            "regen_check",
            format_docx::writer::regen_check::regen_check(&archive_a, &archive_a.document)
        );
        for (i, m) in report.mismatches.iter().enumerate() {
            let class = crate::regen::classify(&m.source, &m.regenerated);
            dump(&format!("regen-{i}-{class}.orig"), m.source.as_bytes());
            dump(
                &format!("regen-{i}-{class}.regen"),
                m.regenerated.as_bytes(),
            );
        }
        rec.regen_check = Some(crate::regen::RegenCheck::of(&report));
    }

    /* 6. Issue #318 — the layout, the PDF and the layout of the resaved
    document, timed under the budget. Last, so a document that blows the
    budget still reports every round-trip column above. */
    if engine_opts.enabled {
        let resaved = Some(&archive_b.document);
        engine_layout(&mut rec, &archive_a.document, resaved, engine_opts.budget);
    }
    rec.elapsed_ms = overall_start.elapsed().as_millis();
    rec
}

/// Issue #318 — stack for the production-layout thread. Table layout
/// recurses once per nesting level (the reader caps the typed tree at
/// `MAX_TABLE_NESTING_DEPTH`); a spawned thread's 2 MiB default is far
/// below what the worker's main thread gets, so ask for plenty.
const ENGINE_LAYOUT_STACK_BYTES: usize = 256 << 20;

/// What one step of the layout thread left.
type Step<T> = Result<Result<T, String>, CaughtPanic>;

/// The cold layout's probe, how long it took and, issue #379, the warm
/// repaint's probe and duration (`Err` when it failed outright).
type FirstLayout = (engine_wasm::LayoutProbe, Duration, WarmRepaint);
type WarmRepaint = Result<(engine_wasm::LayoutProbe, Duration), String>;

/// Issue #418 — the wall-clock backstop is this many times the (CPU)
/// budget: generous enough that a machine at load 8x its core count still
/// finishes a layout that needs the whole budget, tight enough that a
/// layout blocked without burning CPU (a lock, a sleeping dependency)
/// still ends well before the driver's `--timeout-secs`.
const WALL_BUDGET_FACTOR: u32 = 8;

/// How often the waiter re-reads the CPU clock while the layout runs.
const CPU_POLL: Duration = Duration::from_millis(25);

/// The time one step may take: CPU time (issue #418) with the wall-clock
/// backstop of [`WALL_BUDGET_FACTOR`]. The worker process runs nothing else
/// beside the layout thread, so the process CPU clock's delta is the step's.
struct Budget {
    limit: Duration,
    cpu_base: Option<Duration>,
    wall_start: Instant,
}

impl Budget {
    fn start(limit: Duration) -> Self {
        Self {
            limit,
            cpu_base: cputime::process_cpu(),
            wall_start: Instant::now(),
        }
    }

    fn cpu(&self) -> Option<Duration> {
        Some(cputime::process_cpu()?.saturating_sub(self.cpu_base?))
    }

    /// Without a CPU clock the budget degrades to the old wall-clock rule.
    fn is_spent(&self) -> bool {
        let wall_limit = match self.cpu_base {
            Some(_) => self.limit.saturating_mul(WALL_BUDGET_FACTOR),
            None => self.limit,
        };
        self.cpu().is_some_and(|c| c > self.limit) || self.wall_start.elapsed() > wall_limit
    }

    /// What the step `stage` left, else `None` with its failure in `rec`,
    /// where a failure of an earlier stage outranks it.
    fn wait<T>(&self, rec: &mut DocResult, stage: &str, rx: &mpsc::Receiver<Step<T>>) -> Option<T> {
        let received = loop {
            match rx.recv_timeout(CPU_POLL) {
                Ok(step) => break Some(step),
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(mpsc::RecvTimeoutError::Timeout) if self.is_spent() => break None,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        let first_failure = rec.outcome == Outcome::Ok;
        match received {
            Some(Ok(Ok(value))) => return Some(value),
            _ if !first_failure => {}
            Some(Ok(Err(e))) => rec.mark_error(stage, &e),
            Some(Err(p)) => rec.mark_panic(stage, &p),
            None => {
                rec.outcome = Outcome::Timeout;
                rec.stage = Some(stage.into());
                rec.message = Some(format!(
                    "{stage} exceeded the {} ms per-document budget (cpu {} ms, wall {} ms)",
                    self.limit.as_millis(),
                    self.cpu()
                        .map_or_else(|| "n/a".to_string(), |v| v.as_millis().to_string()),
                    self.wall_start.elapsed().as_millis(),
                ));
            }
        }
        None
    }
}

/// `doc` laid out as the editor lays it out: `new_headless` has the shell's
/// boot config (issue #498, `RenderConfig::shell_default`), and it gets the
/// editor's boot fonts (issue #476), so its pages ARE the editor's
/// (`tests/perf/50p.docx` -> 50).
fn laid_out(doc: engine::DocumentTree) -> Result<engine_wasm::Engine, String> {
    let mut engine = engine_wasm::Engine::new_headless(doc);
    crate::fonts::register_editor_fonts(&mut engine)?;
    engine
        .ensure_layout_for_fuzzing()
        .map_err(|e| format!("{e:?}"))?;
    Ok(engine)
}

fn first_layout(doc: engine::DocumentTree) -> Result<(engine_wasm::Engine, FirstLayout), String> {
    let probe = |engine: &engine_wasm::Engine| {
        engine
            .layout_probe_for_fuzzing()
            .ok_or_else(|| "no layout snapshot after layout".to_string())
    };
    let t0 = Instant::now();
    let mut engine = laid_out(doc)?;
    let took = t0.elapsed();
    let cold = probe(&engine)?;
    /* Issue #379 — the same layout again, caches warm. */
    let t1 = Instant::now();
    let warm = engine
        .relayout_warm_for_fuzzing()
        .map_err(|e| format!("{e:?}"))
        .and_then(|()| probe(&engine))
        .map(|p| (p, t1.elapsed()));
    Ok((engine, (cold, took, warm)))
}

/// The bytes and the pages of the document's plain PDF.
fn export_pdf(engine: &mut engine_wasm::Engine) -> Result<(usize, usize), String> {
    match engine.apply_sync(bridge::Command::ExportPdf {
        conformance: bridge::PdfConformance::Plain,
        page_background: None,
    }) {
        bridge::Event::PdfExported { bytes, pages, .. } => Ok((bytes.len(), pages as usize)),
        other => Err(format!("ExportPdf answered {other:?}")),
    }
}

/// Issues #318 / #418 / #606 - `engine-wasm`'s production layout over `doc`,
/// its PDF, and the layout of `resaved` (the same document, written and read
/// again), on a helper thread. Each step has `budget`. A layout cannot be
/// cancelled from outside, so a blown budget marks the record
/// [`Outcome::Timeout`] and leaves the thread behind - the worker process
/// exits right after printing the record.
fn engine_layout(
    rec: &mut DocResult,
    doc: &engine::DocumentTree,
    resaved: Option<&engine::DocumentTree>,
    budget: Duration,
) {
    let (doc, resaved) = (doc.clone(), resaved.cloned());
    let again = resaved.is_some();
    let (layout_tx, layout_rx) = mpsc::channel::<Step<FirstLayout>>();
    let (pdf_tx, pdf_rx) = mpsc::channel::<Step<(usize, usize)>>();
    let (resaved_tx, resaved_rx) = mpsc::channel::<Step<usize>>();
    let clock = Budget::start(budget);
    let spawned = std::thread::Builder::new()
        .name("engine-layout".into())
        .stack_size(ENGINE_LAYOUT_STACK_BYTES)
        .spawn(move || {
            let mut engine = match panics::catch(|| first_layout(doc)) {
                Ok(Ok((engine, report))) => {
                    let _ = layout_tx.send(Ok(Ok(report)));
                    engine
                }
                Ok(Err(e)) => return drop(layout_tx.send(Ok(Err(e)))),
                Err(p) => return drop(layout_tx.send(Err(p))),
            };
            let _ = pdf_tx.send(panics::catch(|| export_pdf(&mut engine)));
            if let Some(doc) = resaved {
                let _ = resaved_tx.send(panics::catch(|| {
                    laid_out(doc).map(|engine| engine.layout_page_count_for_fuzzing())
                }));
            }
        });
    if let Err(e) = spawned {
        rec.mark_error("engine_layout", &format!("spawn failed: {e}"));
        return;
    }
    let first = clock.wait(rec, "engine_layout", &layout_rx);
    rec.engine_layout_cpu_ms = clock.cpu().map(|c| c.as_millis());
    rec.engine_layout_wall_ms = Some(clock.wall_start.elapsed().as_millis());
    let Some((probe, took, warm)) = first else {
        return;
    };
    rec.engine_layout_ms = Some(took.as_millis());
    match warm {
        Ok((warm, warm_took)) => {
            rec.engine_repaint_ms = Some(warm_took.as_millis());
            rec.engine_repaint_consistent = Some(warm == probe);
        }
        Err(_) => rec.engine_repaint_consistent = Some(false),
    }
    rec.engine_page_count = Some(probe.page_count);
    rec.engine_fingerprint = Some(format!("{:#018x}", probe.fingerprint));
    rec.engine_degradations = probe.degradations;

    let clock = Budget::start(budget);
    let Some((bytes, pages)) = clock.wait(rec, "pdf_export", &pdf_rx) else {
        return;
    };
    rec.pdf_bytes_len = Some(bytes);
    rec.pdf_pages = Some(pages);
    if !again {
        return;
    }
    let clock = Budget::start(budget);
    let after = clock.wait(rec, "engine_layout_resaved", &resaved_rx);
    rec.page_count_after = after;
    rec.page_count_stable = after.map(|pages| pages == probe.page_count);
}

/// Issue #418 - process CPU time, the load-independent half of the layout
/// budget.
mod cputime {
    use std::time::Duration;

    /// User + system CPU time this process has consumed so far, `None`
    /// where the platform has no such clock (the budget then falls back to
    /// wall-clock).
    #[cfg(unix)]
    pub fn process_cpu() -> Option<Duration> {
        let mut ru = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        // SAFETY: `getrusage` writes a full `rusage` through the pointer
        // and reads nothing else; `RUSAGE_SELF` is always valid.
        let ru = unsafe {
            if libc::getrusage(libc::RUSAGE_SELF, ru.as_mut_ptr()) != 0 {
                return None;
            }
            ru.assume_init()
        };
        let tv = |t: libc::timeval| {
            Duration::new(
                u64::try_from(t.tv_sec).unwrap_or(0),
                u32::try_from(t.tv_usec).unwrap_or(0).saturating_mul(1000),
            )
        };
        Some(tv(ru.ru_utime) + tv(ru.ru_stime))
    }

    #[cfg(not(unix))]
    pub fn process_cpu() -> Option<Duration> {
        None
    }
}

/// Issue #452 - the file stem a `--dump-drift` pair is written under:
/// the document's basename (readable) plus a short stable FNV-1a hash of
/// its FULL path label, so `a/x.docx` and `b/x.docx` never overwrite
/// each other. Filesystem-hostile characters in the basename are
/// replaced; the result is deterministic across runs.
pub(crate) fn drift_dump_stem(path_label: &str) -> String {
    let base = std::path::Path::new(path_label)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "document".into());
    let base: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path_label.replace('\\', "/").bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{base}-{:08x}", h >> 32)
}

/// serde `skip_serializing_if` for a zero count.
fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod layout_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_dump_stem_separates_same_named_documents() {
        let a = drift_dump_stem("corpus/a/x.docx");
        let b = drift_dump_stem("corpus/b/x.docx");
        assert_ne!(a, b);
        assert!(a.starts_with("x.docx-") && b.starts_with("x.docx-"));
        assert_eq!(a, drift_dump_stem("corpus/a/x.docx"));
        assert!(!drift_dump_stem("d/we ird:name.docx").contains([' ', ':']));
    }

    #[test]
    fn rewritten_region_reports_prefix_and_spans() {
        // Pure append: no rewrite, everything after the shared prefix is new.
        let (start, orig_span, edited_span) = rewritten_region(b"abc", b"abcXYZ");
        assert_eq!(start, 3);
        assert_eq!(orig_span, 0);
        assert_eq!(edited_span, 3);

        // A respelled middle byte: both sides report a 1-byte span at the
        // same offset.
        let (start, orig_span, edited_span) = rewritten_region(b"abcdef", b"abcXef");
        assert_eq!(start, 3);
        assert_eq!(orig_span, 1);
        assert_eq!(edited_span, 1);

        // Byte-identical: no span at all.
        let (_, orig_span, edited_span) = rewritten_region(b"same", b"same");
        assert_eq!(orig_span, 0);
        assert_eq!(edited_span, 0);
    }

    #[test]
    fn count_run_open_tags_ignores_lookalike_elements() {
        let xml = br#"<w:r><w:rPr><w:rFonts w:ascii="Arial"/></w:rPr><w:t>a</w:t></w:r><w:r/><w:r w:rsidR="1"><w:t>b</w:t></w:r>"#;
        // Three real `<w:r...>` opens: `<w:r>`, `<w:r/>`, `<w:r w:rsidR=...>`.
        // `<w:rPr>` / `<w:rFonts>` must not count.
        assert_eq!(count_run_open_tags(xml), 3);
    }

    #[test]
    fn count_run_open_tags_handles_short_input() {
        assert_eq!(count_run_open_tags(b""), 0);
        assert_eq!(count_run_open_tags(b"<w:"), 0);
    }

    #[test]
    fn classify_rewrite_prioritizes_markers_in_issue_order() {
        let hyperlink =
            br#"<w:p><w:hyperlink r:id="rId1"><w:r><w:t>x</w:t></w:r></w:hyperlink></w:p>"#;
        let region_start = hyperlink
            .windows(5)
            .position(|w| w == b"<w:t>")
            .expect("needle");
        assert_eq!(classify_rewrite(hyperlink, region_start, 3), "hyperlink");

        let comment = br#"<w:p><w:commentRangeStart w:id="0"/><w:r><w:t>x</w:t></w:r><w:commentRangeEnd w:id="0"/></w:p>"#;
        let region_start = comment
            .windows(5)
            .position(|w| w == b"<w:t>")
            .expect("needle");
        assert_eq!(classify_rewrite(comment, region_start, 3), "comment anchor");

        let table =
            br#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let region_start = table
            .windows(5)
            .position(|w| w == b"<w:t>")
            .expect("needle");
        assert_eq!(classify_rewrite(table, region_start, 3), "table");

        let plain = br#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#;
        let region_start = plain
            .windows(5)
            .position(|w| w == b"<w:t>")
            .expect("needle");
        assert_eq!(classify_rewrite(plain, region_start, 3), "other");
    }

    /// Issue #248 — the two one-byte insertion shapes are tagged by shape,
    /// not by the table they happen to sit next to.
    #[test]
    fn classify_rewrite_tags_one_byte_insertion_shapes() {
        let empty_p = br#"<w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p w:rsidR="1"/>"#;
        let slash = empty_p.len() - 2;
        assert_eq!(classify_rewrite(empty_p, slash, 1), "empty <w:p/>");
        let bare_t =
            br#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let gt = bare_t.windows(5).position(|w| w == b"<w:t>").unwrap() + 4;
        assert_eq!(classify_rewrite(bare_t, gt, 1), "t preserve");
        /* A self-closing non-paragraph element stays with the markers. */
        let pr = br#"<w:tbl><w:tblPr/></w:tbl>"#;
        let slash = pr.windows(2).position(|w| w == b"/>").unwrap();
        assert_eq!(classify_rewrite(pr, slash, 1), "table");
    }

    /// Issue #384 — the regeneration classes, by the rewritten region's
    /// own shape.
    #[test]
    fn classify_rewrite_tags_regeneration_shapes() {
        let pretty = b"<w:p>\n  <w:r><w:t>x</w:t></w:r>\n</w:p>";
        assert_eq!(classify_rewrite(pretty, 5, 3), "whitespace");
        let instr = br#"<w:r><w:instrText> PAGE </w:instrText></w:r>"#;
        let space = instr.windows(5).position(|w| w == b" PAGE").unwrap();
        assert_eq!(classify_rewrite(instr, space, 1), "instrText-space");
        let proof = br#"<w:r><w:t>x</w:t></w:r><w:proofErr w:type="spellEnd"/></w:hyperlink>"#;
        let at = proof.windows(11).position(|w| w == b"<w:proofErr").unwrap();
        assert_eq!(classify_rewrite(proof, at, 20), "proofErr-order");
        let tag = br#"<w:smartTag w:uri="u"><w:r><w:t>x</w:t></w:r></w:smartTag>"#;
        assert_eq!(classify_rewrite(tag, 0, 12), "smartTag");
    }

    #[test]
    fn classify_rewrite_clamps_window_at_document_edges() {
        // A rewrite near byte 0 (window start would underflow) and one at
        // the very end (window end would overflow) must not panic.
        let xml = br#"<w:t>x</w:t>"#;
        let _ = classify_rewrite(xml, 0, 1);
        let _ = classify_rewrite(xml, xml.len(), 1);
        let _ = classify_rewrite(xml, xml.len() + 1000, 1);
    }
}
