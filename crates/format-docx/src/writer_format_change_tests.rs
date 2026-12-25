//! Issue #381 — a formatting change made with review mode on is written as
//! the run's `<w:rPrChange>` holding the previous run properties, as a pure
//! insertion into the source bytes, with a package-unique id; the reader
//! reads it back as the same `FormatChange`, so accept / reject work after
//! a reopen.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, DocumentTree, GrabBag, LogicalPos};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const DATE: &str = "2026-11-27T00:00:00Z";

fn document(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    )
}

fn open(body: &str) -> (String, DocxArchive) {
    let xml = document(body);
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read fixture");
    (xml, archive)
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset,
    }
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    }
}

fn tracked(doc: &DocumentTree, block: u32, a: u32, b: u32, patch: SpanStyle) -> DocumentTree {
    let targets = doc.range_targets(&at(block, a), &at(block, b));
    doc.tracked_apply_style_targets(&targets, patch, "Reviewer", DATE)
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> String {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    document_xml_of(&bytes)
}

/// `true` when every byte of `source` survives in `saved`, in order: the
/// save only inserted (issue #251).
fn pure_insertion(source: &str, saved: &str) -> bool {
    let mut it = saved.bytes();
    source.bytes().all(|b| it.any(|c| c == b))
}

fn format_changes(doc: &DocumentTree, block: u32) -> Vec<(u32, u32, Option<SpanStyle>)> {
    doc.nth_paragraph(block)
        .map(|p| {
            p.revisions
                .iter()
                .filter(|r| r.kind == engine::RevisionKind::FormatChange)
                .map(|r| (r.start, r.end, r.prev_attrs.clone()))
                .collect()
        })
        .unwrap_or_default()
}

const TWO_RUNS: &str =
    r#"<w:p><w:r><w:t xml:space="preserve">Hello </w:t></w:r><w:r><w:t>world</w:t></w:r></w:p>"#;

#[test]
fn a_tracked_bold_writes_an_rprchange_holding_the_previous_properties() {
    let (xml, archive) = open(TWO_RUNS);
    let edited = tracked(&archive.document, 0, 6, 11, bold());
    let saved = save(&archive, &edited);
    let inserted = format!(
        r#"<w:rPr><w:b/><w:rPrChange w:id="1" w:author="Reviewer" w:date="{DATE}"><w:rPr/></w:rPrChange></w:rPr>"#
    );
    let expected = xml.replacen("<w:r><w:t>world", &format!("<w:r>{inserted}<w:t>world"), 1);
    assert_eq!(saved, expected);
}

#[test]
fn the_reader_reads_it_back_and_accept_or_reject_resolve_it() {
    let (xml, archive) = open(TWO_RUNS);
    let edited = tracked(&archive.document, 0, 6, 11, bold());
    let reread = read_docx(&write_docx(&archive, &edited).unwrap()).unwrap();
    let doc = &reread.document;
    assert_eq!(
        format_changes(doc, 0),
        vec![(6, 11, Some(SpanStyle::default()))]
    );
    let p = doc.nth_paragraph(0).unwrap();
    let rev = &p.revisions[0];
    assert_eq!(
        (rev.author.as_str(), rev.date.as_str(), rev.id),
        ("Reviewer", DATE, Some(1))
    );
    assert_eq!(p.style_at(6).bold, Some(true));
    /* A zero-edit save of the reopened file is byte-identical. */
    let resaved = save(&reread, doc);
    assert_eq!(resaved, save(&archive, &edited));

    let accepted = doc.resolve_all_revisions(true);
    let p = accepted.nth_paragraph(0).unwrap();
    assert_eq!(p.style_at(6).bold, Some(true));
    let out = save(&reread, &accepted);
    assert!(!out.contains("rPrChange"), "{out}");
    assert!(out.contains("<w:b/>"), "{out}");

    let rejected = doc.resolve_all_revisions(false);
    let p = rejected.nth_paragraph(0).unwrap();
    assert!(p.spans.is_empty(), "{:?}", p.spans);
    let out = save(&reread, &rejected);
    assert_eq!(out, xml, "reject restores the source run");
}

#[test]
fn the_record_keeps_formatting_and_character_style_of_the_run() {
    let (xml, archive) = open(
        r#"<w:p><w:r><w:rPr><w:rStyle w:val="Emphasis"/><w:i/><w:lang w:val="en-GB"/></w:rPr><w:t>word</w:t></w:r></w:p>"#,
    );
    let edited = tracked(&archive.document, 0, 0, 4, bold());
    let saved = save(&archive, &edited);
    assert!(pure_insertion(&xml, &saved), "{saved}");
    assert!(
        saved.contains(
            r#"<w:rPrChange w:id="1" w:author="Reviewer" w:date="2026-11-27T00:00:00Z"><w:rPr><w:rStyle w:val="Emphasis"/><w:i/><w:lang w:val="en-GB"/></w:rPr></w:rPrChange></w:rPr>"#
        ),
        "{saved}"
    );
    let reread = read_docx(&write_docx(&archive, &edited).unwrap()).unwrap();
    let rejected = reread.document.resolve_all_revisions(false);
    let p = rejected.nth_paragraph(0).unwrap();
    let style = p.style_at(0);
    assert_eq!(
        (style.bold, style.italic, style.char_style.as_deref()),
        (None, Some(true), Some("Emphasis"))
    );
}

#[test]
fn each_run_of_a_mixed_range_records_its_own_formatting_with_its_own_id() {
    let (xml, archive) = open(
        r#"<w:p><w:r><w:t xml:space="preserve">plain </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>slanted</w:t></w:r></w:p>"#,
    );
    let edited = tracked(&archive.document, 0, 0, 13, bold());
    let saved = save(&archive, &edited);
    assert!(pure_insertion(&xml, &saved), "{saved}");
    assert!(saved.contains(r#"<w:rPrChange w:id="1" w:author="Reviewer" w:date="2026-11-27T00:00:00Z"><w:rPr/></w:rPrChange>"#), "{saved}");
    assert!(saved.contains(r#"<w:rPrChange w:id="2" w:author="Reviewer" w:date="2026-11-27T00:00:00Z"><w:rPr><w:i/></w:rPr></w:rPrChange>"#), "{saved}");
    let reread = read_docx(&write_docx(&archive, &edited).unwrap()).unwrap();
    let rejected = reread.document.resolve_all_revisions(false);
    assert_eq!(save(&reread, &rejected), xml);
}

#[test]
fn a_run_with_a_source_record_keeps_that_one() {
    /* Bold now, italic before an earlier change (`w:id="8"`); italicize it
    with review on: Word keeps ONE record, the original. */
    let (_, archive) = open(
        r#"<w:p><w:r><w:rPr><w:b/><w:rPrChange w:id="8" w:author="A" w:date="2026-01-01T00:00:00Z"><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr><w:t>abc</w:t></w:r></w:p>"#,
    );
    let underline = SpanStyle {
        underline: Some(engine::UnderlineStyle::Single),
        ..SpanStyle::default()
    };
    let edited = tracked(&archive.document, 0, 0, 3, underline);
    assert_eq!(format_changes(&edited, 0).len(), 1);
    let saved = save(&archive, &edited);
    assert_eq!(saved.matches("<w:rPrChange ").count(), 1, "{saved}");
    assert!(saved.contains(r#"<w:rPrChange w:id="8""#), "{saved}");
    assert!(saved.contains(r#"<w:u w:val="single"/>"#), "{saved}");
}

#[test]
fn engine_authored_documents_and_cells_write_unique_records() {
    let doc = DocumentTree::from_paragraphs(["one".into(), "two".into()]);
    let doc = tracked(&doc, 0, 0, 3, bold());
    let doc = tracked(&doc, 1, 0, 3, bold());
    let doc = doc.tracked_insert_text(at(1, 3), "!", "Reviewer".into(), DATE.into());
    let bytes = crate::save_docx(&doc).expect("save");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    let xml = document_xml_of(&bytes);
    assert_eq!(xml.matches("<w:rPrChange ").count(), 2, "{xml}");
    let mut ids: Vec<&str> = xml
        .split("w:id=\"")
        .skip(1)
        .map(|v| &v[..v.find('"').unwrap()])
        .collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!((n, ids.len()), (3, 3), "{xml}");
    let reread = read_docx(&bytes).unwrap();
    assert_eq!(format_changes(&reread.document, 0).len(), 1);
    assert_eq!(format_changes(&reread.document, 1).len(), 1);
}

#[test]
fn an_untouched_change_free_document_is_unaffected() {
    let (xml, archive) = open(TWO_RUNS);
    assert_eq!(save(&archive, &archive.document), xml);
    /* Untracked formatting writes no record. */
    let edited = archive.document.apply_style(at(0, 6), at(0, 11), bold());
    assert!(!save(&archive, &edited).contains("rPrChange"));
}

/* ===================================================== the mark (#372) ==== */

fn mark_changes(doc: &DocumentTree, block: u32) -> Vec<engine::Revision> {
    doc.nth_paragraph(block)
        .map(|p| {
            p.mark_revisions
                .iter()
                .filter(|r| r.kind == engine::RevisionKind::FormatChange)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

const TWO_PARAGRAPHS: &str =
    r#"<w:p><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>"#;

/// Issue #372 — a tracked format over a range that crosses the first
/// paragraph's end formats its MARK (#489) and records it: the mark
/// `<w:pPr><w:rPr>` gets the new formatting and, as its last child, the
/// `<w:rPrChange>` holding the old one — a pure insertion.
#[test]
fn a_formatted_mark_writes_its_rprchange_last_in_the_mark_rpr() {
    let (xml, archive) = open(TWO_PARAGRAPHS);
    let targets = archive.document.range_targets(&at(0, 0), &at(1, 0));
    let edited = archive
        .document
        .tracked_apply_style_targets(&targets, bold(), "Reviewer", DATE);
    assert_eq!(mark_changes(&edited, 0).len(), 1);
    let saved = save(&archive, &edited);
    assert!(pure_insertion(&xml, &saved), "{saved}");
    assert!(
        saved.contains(&format!(
            r#"<w:pPr><w:rPr><w:b/><w:rPrChange w:id="1" w:author="Reviewer" w:date="{DATE}"><w:rPr/></w:rPrChange></w:rPr></w:pPr>"#
        )),
        "{saved}"
    );
    assert_eq!(saved.matches("<w:rPrChange ").count(), 2, "text + mark");

    /* Reopen: the mark change reads back as the same revision, the
    reopened document re-saves byte-identically. */
    let reread = read_docx(&write_docx(&archive, &edited).unwrap()).unwrap();
    let doc = &reread.document;
    let marks = mark_changes(doc, 0);
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(
        (
            marks[0].author.as_str(),
            marks[0].date.as_str(),
            marks[0].id
        ),
        ("Reviewer", DATE, Some(1))
    );
    assert_eq!(marks[0].prev_attrs, Some(SpanStyle::default()));
    let p = doc.nth_paragraph(0).unwrap();
    assert_eq!(p.mark_style.as_deref().and_then(|m| m.bold), Some(true));
    assert!(
        !GrabBag::fragments_of(&p.props.grab_bag)
            .iter()
            .any(|f| f.windows(12).any(|w| w == b"<w:rPrChange")),
        "lifted out of the mark rPr fragment"
    );
    assert_eq!(save(&reread, doc), saved);

    /* Accept keeps the bold mark; reject restores the source. */
    let accepted = doc.resolve_all_revisions(true);
    let out = save(&reread, &accepted);
    assert!(!out.contains("rPrChange"), "{out}");
    assert!(
        out.contains("<w:pPr><w:rPr><w:b/></w:rPr></w:pPr>"),
        "{out}"
    );
    let rejected = doc.resolve_all_revisions(false);
    assert!(mark_changes(&rejected, 0).is_empty());
    /* The #419 splice keeps the reopened file's (now empty) `<w:pPr>`. */
    assert_eq!(
        save(&reread, &rejected).replace("<w:pPr></w:pPr>", ""),
        xml,
        "reject restores the source"
    );
    /* Rejected before any save, the paragraph is the source again. */
    assert_eq!(save(&archive, &edited.resolve_all_revisions(false)), xml);
}

/// Issue #372 — a mark `<w:rPrChange>` Word wrote: lifted into the model
/// (listed, resolved) while a zero-edit save — and an edit elsewhere in
/// the paragraph — keep its bytes; a record of unmodeled children keeps
/// them when its mark is regenerated.
#[test]
fn a_source_mark_rprchange_is_modeled_and_kept_verbatim() {
    let source = r#"<w:p><w:pPr><w:rPr><w:b/><w:rPrChange w:id="7" w:author="A" w:date="2026-01-01T00:00:00Z"><w:rPr><w:i/><w:lang w:val="en-GB"/></w:rPr></w:rPrChange></w:rPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#;
    let (xml, archive) = open(source);
    let doc = &archive.document;
    let marks = mark_changes(doc, 0);
    assert_eq!(marks.len(), 1, "{marks:?}");
    let prev = marks[0].prev_attrs.clone().unwrap();
    assert_eq!((prev.italic, prev.bold), (Some(true), None));
    assert_eq!(
        GrabBag::fragments_of(&prev.grab_bag),
        &[br#"<w:lang w:val="en-GB"/>"#.to_vec()]
    );
    assert_eq!(save(&archive, doc), xml, "zero-edit");
    let typed = doc.insert_text(at(0, 1), "y");
    let out = save(&archive, &typed);
    assert!(pure_insertion(&xml, &out), "{out}");
    assert_eq!(out.matches("<w:rPrChange ").count(), 1, "{out}");

    /* An untracked change of the mark regenerates its rPr: the record
    comes back last, with its unmodeled child. */
    let targets = doc.range_targets_with_end_mark(&at(0, 0), &at(0, 1), true);
    let sized = SpanStyle {
        font_size: Some(14.0),
        ..SpanStyle::default()
    };
    let resized = doc.apply_style_targets(&targets, sized);
    let out = save(&archive, &resized);
    assert!(
        out.contains(r#"<w:pPr><w:rPr><w:b/><w:sz w:val="28"/><w:rPrChange w:id="7" w:author="A" w:date="2026-01-01T00:00:00Z"><w:rPr><w:i/><w:lang w:val="en-GB"/></w:rPr></w:rPrChange></w:rPr></w:pPr>"#),
        "{out}"
    );

    /* Accept / reject resolve it. */
    let accepted = doc.resolve_all_revisions(true);
    let out = save(&archive, &accepted);
    assert!(!out.contains("rPrChange"), "{out}");
    assert!(
        out.contains("<w:pPr><w:rPr><w:b/></w:rPr></w:pPr>"),
        "{out}"
    );
    let rejected = doc.resolve_all_revisions(false);
    let p = rejected.nth_paragraph(0).unwrap();
    let mark = p.mark_style.as_deref().unwrap();
    assert_eq!((mark.italic, mark.bold), (Some(true), None));
    let out = save(&archive, &rejected);
    assert!(!out.contains("rPrChange"), "{out}");
    assert!(
        out.contains(r#"<w:pPr><w:rPr><w:i/><w:lang w:val="en-GB"/></w:rPr></w:pPr>"#),
        "{out}"
    );
}

/// Issue #372 — an engine-made mark record spells the mark's unmodeled
/// children too (the editor never changes them), so a reject in Word does
/// not strip an Arabic mark's `<w:rtl/>` / `<w:lang>`.
#[test]
fn an_engine_made_mark_record_keeps_the_marks_unmodeled_children() {
    let (_, archive) = open(
        r#"<w:p><w:pPr><w:rPr><w:rtl/><w:lang w:bidi="ar-SA"/></w:rPr></w:pPr><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>"#,
    );
    let targets = archive.document.range_targets(&at(0, 0), &at(1, 0));
    let edited = archive
        .document
        .tracked_apply_style_targets(&targets, bold(), "Reviewer", DATE);
    let saved = save(&archive, &edited);
    assert!(
        saved.contains(&format!(
            r#"<w:rPrChange w:id="1" w:author="Reviewer" w:date="{DATE}"><w:rPr><w:rtl/><w:lang w:bidi="ar-SA"/></w:rPr></w:rPrChange></w:rPr></w:pPr>"#
        )),
        "{saved}"
    );
    let reread = read_docx(&write_docx(&archive, &edited).unwrap()).unwrap();
    let rejected = reread.document.resolve_all_revisions(false);
    let out = save(&reread, &rejected);
    assert!(!out.contains("rPrChange"), "{out}");
    assert!(
        out.contains(r#"<w:pPr><w:rPr><w:rtl/><w:lang w:bidi="ar-SA"/></w:rPr></w:pPr>"#),
        "{out}"
    );
}
