//! Issue #381 — a formatting change made with review mode on is written as
//! the run's `<w:rPrChange>` holding the previous run properties, as a pure
//! insertion into the source bytes, with a package-unique id; the reader
//! reads it back as the same `FormatChange`, so accept / reject work after
//! a reopen.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, DocumentTree, LogicalPos};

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
