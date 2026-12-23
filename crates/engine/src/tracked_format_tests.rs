//! Issue #381 — recording tracked formatting changes
//! (`DocumentTree::tracked_apply_style_targets`) and dropping the records a
//! later change makes obsolete.

use crate::{
    BlockPath, DocumentTree, GrabBag, LogicalPos, ParagraphStyle, Revision, RevisionKind,
    SpanStyle, StyleRun,
};

fn at(offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(0),
        offset,
    }
}

fn bold(on: bool) -> SpanStyle {
    SpanStyle {
        bold: Some(on),
        ..SpanStyle::default()
    }
}

fn italic(on: bool) -> SpanStyle {
    SpanStyle {
        italic: Some(on),
        ..SpanStyle::default()
    }
}

fn tracked(doc: &DocumentTree, a: u32, b: u32, patch: SpanStyle) -> DocumentTree {
    let targets = doc.range_targets(&at(a), &at(b));
    doc.tracked_apply_style_targets(&targets, patch, "Reviewer", "2026-11-27T00:00:00Z")
}

fn format_changes(doc: &DocumentTree) -> Vec<(u32, u32, Option<SpanStyle>)> {
    doc.nth_paragraph(0)
        .expect("paragraph")
        .revisions
        .iter()
        .filter(|r| r.kind == RevisionKind::FormatChange)
        .map(|r| (r.start, r.end, r.prev_attrs.clone()))
        .collect()
}

#[test]
fn a_tracked_bold_records_the_previous_formatting_of_the_word() {
    let doc = tracked(&DocumentTree::from_text("hello world"), 6, 11, bold(true));
    assert_eq!(
        format_changes(&doc),
        vec![(6, 11, Some(SpanStyle::default()))]
    );
    let p = doc.nth_paragraph(0).unwrap();
    assert_eq!(p.style_at(6).bold, Some(true));
    let rev = &p.revisions[0];
    assert_eq!(
        (rev.author.as_str(), rev.date.as_str(), rev.id),
        ("Reviewer", "2026-11-27T00:00:00Z", None)
    );
    assert!(p.dirty);
    /* Accept keeps the bold, reject restores the plain word. */
    let accepted = doc.resolve_all_revisions(true);
    let p = accepted.nth_paragraph(0).unwrap();
    assert!(p.revisions.is_empty());
    assert_eq!(p.style_at(6).bold, Some(true));
    let rejected = doc.resolve_all_revisions(false);
    let p = rejected.nth_paragraph(0).unwrap();
    assert!(p.revisions.is_empty());
    assert!(p.spans.is_empty(), "{:?}", p.spans);
}

#[test]
fn a_range_over_two_formats_records_each_stretch_with_its_own_formatting() {
    let doc = DocumentTree::from_text("plain slanted").apply_style(at(6), at(13), italic(true));
    let doc = tracked(&doc, 0, 13, bold(true));
    assert_eq!(
        format_changes(&doc),
        vec![
            (0, 6, Some(SpanStyle::default())),
            (6, 13, Some(italic(true)))
        ]
    );
    /* Reject restores each stretch to ITS formatting, not the start's. */
    let rejected = doc.resolve_all_revisions(false);
    let p = rejected.nth_paragraph(0).unwrap();
    assert_eq!(p.style_at(0), SpanStyle::default());
    assert_eq!(p.style_at(6), italic(true));
    assert!(p.revisions.is_empty());
    let accepted = doc.resolve_all_revisions(true);
    let p = accepted.nth_paragraph(0).unwrap();
    assert_eq!(p.style_at(0).bold, Some(true));
    assert_eq!(p.style_at(6).bold, Some(true));
    assert_eq!(p.style_at(6).italic, Some(true));
    assert!(p.revisions.is_empty());
}

#[test]
fn a_second_tracked_change_keeps_the_original_record() {
    let doc = tracked(&DocumentTree::from_text("hello world"), 0, 5, bold(true));
    let doc = tracked(&doc, 0, 5, italic(true));
    assert_eq!(
        format_changes(&doc),
        vec![(0, 5, Some(SpanStyle::default()))],
        "one record per run: the formatting before the FIRST tracked change"
    );
    /* A wider second change records only the bytes the first did not. */
    let doc = tracked(&doc, 0, 11, italic(true));
    assert_eq!(
        format_changes(&doc),
        vec![
            (0, 5, Some(SpanStyle::default())),
            (5, 11, Some(SpanStyle::default()))
        ]
    );
    let rejected = doc.resolve_all_revisions(false);
    assert!(rejected.nth_paragraph(0).unwrap().spans.is_empty());
}

#[test]
fn bold_then_unbold_leaves_no_revision() {
    let doc = tracked(&DocumentTree::from_text("hello world"), 0, 11, bold(true));
    /* The toolbar's un-bold writes an explicit OFF: in a plain paragraph
    it looks like the unset bold the record holds. */
    let off = tracked(&doc, 0, 11, bold(false));
    assert!(
        format_changes(&off).is_empty(),
        "{:?}",
        format_changes(&off)
    );
    /* Un-bolding only "world" keeps the record on "hello". */
    let half = tracked(&doc, 6, 11, bold(false));
    assert_eq!(
        format_changes(&half),
        vec![(0, 6, Some(SpanStyle::default()))]
    );
    /* Untracked formatting that restores the look drops it too. */
    let untracked = doc.apply_style(at(0), at(11), bold(false));
    assert!(format_changes(&untracked).is_empty());
}

#[test]
fn in_a_bold_paragraph_style_an_explicit_off_is_a_change() {
    let mut doc = DocumentTree::from_text("heading");
    doc.styles.insert(
        "Heading1".into(),
        ParagraphStyle {
            id: "Heading1".into(),
            name: "heading 1".into(),
            run: bold(true),
            ..ParagraphStyle::default()
        },
    );
    let mut p = doc.nth_paragraph(0).unwrap().clone();
    p.style_id = Some("Heading1".into());
    let mut doc2 = DocumentTree::from_rich_paragraphs([p]);
    doc2.styles = doc.styles.clone();
    /* Explicitly not bold: the heading text LOOKS different now. */
    let off = tracked(&doc2, 0, 7, bold(false));
    assert_eq!(
        format_changes(&off),
        vec![(0, 7, Some(SpanStyle::default()))]
    );
    /* Bold again: it looks as before the change — no revision left. */
    let on = tracked(&off, 0, 7, bold(true));
    assert!(format_changes(&on).is_empty(), "{:?}", format_changes(&on));
    /* Bolding text its style already makes bold changes nothing. */
    let noop = tracked(&doc2, 0, 7, bold(true));
    assert!(format_changes(&noop).is_empty());
}

#[test]
fn restoring_a_source_record_drops_its_rprchange_too() {
    /* A run read from `.docx`: bold now, italic before the change; the
    `<w:rPrChange>` rides the run's grab bag (issue #295). */
    let record = b"<w:rPrChange w:id=\"8\" w:author=\"A\"><w:rPr><w:i/></w:rPr></w:rPrChange>";
    let live = SpanStyle {
        bold: Some(true),
        grab_bag: Some(Box::new(GrabBag {
            fragments: vec![record.to_vec()],
        })),
        ..SpanStyle::default()
    };
    let mut p = DocumentTree::from_text("reviewed")
        .nth_paragraph(0)
        .unwrap()
        .clone();
    p.spans = vec![StyleRun {
        start: 0,
        end: 8,
        style: live,
    }];
    p.revisions = vec![Revision {
        start: 0,
        end: 8,
        kind: RevisionKind::FormatChange,
        author: "A".into(),
        date: String::new(),
        id: Some(8),
        prev_attrs: Some(italic(true)),
        move_name: None,
    }];
    let doc = DocumentTree::from_rich_paragraphs([p]);
    /* Italic on: still bold — the record stays, nothing new recorded. */
    let half = tracked(&doc, 0, 8, italic(true));
    assert_eq!(format_changes(&half), vec![(0, 8, Some(italic(true)))]);
    /* Bold off too: the run looks like the record — revision AND the
    bag's `<w:rPrChange>` go. */
    let back = tracked(&half, 0, 8, bold(false));
    let p = back.nth_paragraph(0).unwrap();
    assert!(p.revisions.is_empty(), "{:?}", p.revisions);
    assert!(
        p.spans.iter().all(|s| s.style.grab_bag.is_none()),
        "{:?}",
        p.spans
    );
    assert_eq!(p.style_at(0).italic, Some(true));
}

#[test]
fn untracked_formatting_records_nothing() {
    let doc = DocumentTree::from_text("hello").apply_style(at(0), at(5), bold(true));
    assert!(format_changes(&doc).is_empty());
}
