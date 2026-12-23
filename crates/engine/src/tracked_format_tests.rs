//! Issue #381 — recording tracked formatting changes
//! (`DocumentTree::tracked_apply_style_targets`) and dropping the records a
//! later change makes obsolete; issues #667 / #670 (per-stretch records,
//! stacked changes) and #372 (the paragraph MARK's record).

use crate::{
    BlockPath, DocumentTree, GrabBag, LogicalPos, Paragraph, ParagraphStyle, Revision,
    RevisionKind, SpanStyle, StyleRun,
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

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset,
    }
}

fn sized(pt: f32) -> SpanStyle {
    SpanStyle {
        font_size: Some(pt),
        ..SpanStyle::default()
    }
}

/// Issue #667 — a change over text of DIFFERENT formattings, across
/// paragraphs, rejects every stretch back to its own formatting (it used
/// to restyle the whole range with the range start's).
#[test]
fn a_change_across_mixed_paragraphs_rejects_each_stretch_to_its_own_formatting() {
    let heading = SpanStyle {
        font_size: Some(20.0),
        bold: Some(true),
        ..SpanStyle::default()
    };
    let doc = DocumentTree::from_paragraphs(["plain BOLD plain".into(), "Heading".into()])
        .apply_style(pos(0, 0), pos(0, 16), sized(10.0))
        .apply_style(pos(0, 6), pos(0, 10), bold(true))
        .apply_style(pos(1, 0), pos(1, 7), heading);
    let red = SpanStyle {
        color: Some([0xFF, 0, 0, 0xFF]),
        ..SpanStyle::default()
    };
    let changed = doc.tracked_apply_style(pos(0, 0), pos(1, 7), red, "Reviewer", "d");
    for i in 0..2 {
        let p = changed.nth_paragraph(i).unwrap();
        assert!(p.spans.iter().all(|s| s.style.color.is_some()), "{i}");
    }
    let rejected = changed.resolve_all_revisions(false);
    for i in 0..2 {
        let (before, after) = (
            doc.nth_paragraph(i).unwrap(),
            rejected.nth_paragraph(i).unwrap(),
        );
        for off in 0..before.text.len() as u32 {
            assert_eq!(after.style_at(off), before.style_at(off), "p{i} @{off}");
        }
        assert!(after.revisions.is_empty(), "{:?}", after.revisions);
        assert_eq!(after.mark_style, before.mark_style, "p{i} mark");
        assert!(
            after.mark_revisions.is_empty(),
            "{:?}",
            after.mark_revisions
        );
    }
}

/// Issue #670 — two stacked tracked changes over one word: ONE record
/// (the original formatting), so Reject All restores the original and
/// Accept All keeps both changes; a partly overlapping second change
/// records only the bytes the first did not cover.
#[test]
fn stacked_tracked_changes_reject_to_the_original_and_accept_keeps_both() {
    let doc = DocumentTree::from_text("word");
    let stacked = tracked(&tracked(&doc, 0, 4, bold(true)), 0, 4, italic(true));
    assert_eq!(
        format_changes(&stacked),
        vec![(0, 4, Some(SpanStyle::default()))]
    );
    let rejected = stacked.resolve_all_revisions(false);
    assert!(rejected.nth_paragraph(0).unwrap().spans.is_empty());
    let accepted = stacked.resolve_all_revisions(true);
    let p = accepted.nth_paragraph(0).unwrap();
    assert_eq!(
        (p.style_at(0).bold, p.style_at(0).italic),
        (Some(true), Some(true))
    );
    assert!(p.revisions.is_empty());
    /* Bold over [0, 8), italic over [4, 12). */
    let doc = DocumentTree::from_text("abcdefghijkl");
    let overlap = tracked(&tracked(&doc, 0, 8, bold(true)), 4, 12, italic(true));
    assert_eq!(
        format_changes(&overlap),
        vec![
            (0, 8, Some(SpanStyle::default())),
            (8, 12, Some(SpanStyle::default()))
        ]
    );
    let rejected = overlap.resolve_all_revisions(false);
    assert!(rejected.nth_paragraph(0).unwrap().spans.is_empty());
}

fn mark_changes(doc: &DocumentTree, block: u32) -> Vec<Option<SpanStyle>> {
    doc.nth_paragraph(block)
        .expect("paragraph")
        .mark_revisions
        .iter()
        .filter(|r| r.kind == RevisionKind::FormatChange)
        .map(|r| r.prev_attrs.clone())
        .collect()
}

fn mark_of(doc: &DocumentTree, block: u32) -> Option<SpanStyle> {
    doc.nth_paragraph(block)
        .and_then(|p| p.mark_style.as_deref())
        .cloned()
}

fn with_mark(text: &str, mark: Option<SpanStyle>) -> Paragraph {
    let mut p = DocumentTree::from_text(text)
        .nth_paragraph(0)
        .unwrap()
        .clone();
    p.mark_style = mark.map(Box::new);
    p
}

/// Issue #372 — a covered paragraph MARK records its formatting change
/// (the mark `<w:rPrChange>`): reject gives the mark its formatting back,
/// accept keeps the new one; either drops the record.
#[test]
fn a_covered_mark_records_its_previous_formatting() {
    let doc = DocumentTree::from_rich_paragraphs([
        with_mark("one", Some(sized(11.0))),
        with_mark("two", None),
    ]);
    /* A range into the next paragraph covers the first mark only. */
    let changed = doc.tracked_apply_style(pos(0, 0), pos(1, 0), bold(true), "Reviewer", "d");
    assert_eq!(mark_changes(&changed, 0), vec![Some(sized(11.0))]);
    assert_eq!(mark_of(&changed, 0).and_then(|m| m.bold), Some(true));
    assert!(mark_changes(&changed, 1).is_empty());
    let rev = &changed.nth_paragraph(0).unwrap().mark_revisions[0];
    assert_eq!((rev.author.as_str(), rev.id), ("Reviewer", None));
    let rejected = changed.resolve_all_revisions(false);
    assert_eq!(mark_of(&rejected, 0), Some(sized(11.0)));
    assert!(rejected.nth_paragraph(0).unwrap().mark_revisions.is_empty());
    let accepted = changed.resolve_all_revisions(true);
    let mark = mark_of(&accepted, 0).unwrap();
    assert_eq!((mark.bold, mark.font_size), (Some(true), Some(11.0)));
    assert!(accepted.nth_paragraph(0).unwrap().mark_revisions.is_empty());
}

/// Issue #372 — Select All over an EMPTY paragraph: the only thing
/// formatted is its mark, and it records the change; a mark with no
/// modeled formatting rejects back to none.
#[test]
fn an_empty_paragraphs_mark_records_its_change() {
    let doc = DocumentTree::from_rich_paragraphs([with_mark("", None)]);
    let targets = doc.range_targets_with_end_mark(&pos(0, 0), &pos(0, 0), true);
    let changed = doc.tracked_apply_style_targets(&targets, sized(8.0), "Reviewer", "d");
    assert_eq!(mark_changes(&changed, 0), vec![None]);
    assert_eq!(mark_of(&changed, 0), Some(sized(8.0)));
    assert!(changed.has_revisions());
    let rejected = changed.resolve_all_revisions(false);
    assert_eq!(rejected.nth_paragraph(0).unwrap().mark_style, None);
    assert!(!rejected.has_revisions());
}

/// Issue #372 — one record per mark (the original), and a change that
/// makes the mark look as recorded drops it (tracked or not).
#[test]
fn the_mark_keeps_one_record_and_loses_it_when_formatted_back() {
    let doc = DocumentTree::from_rich_paragraphs([with_mark("one", None), with_mark("two", None)]);
    let once = doc.tracked_apply_style(pos(0, 0), pos(1, 0), bold(true), "Reviewer", "d");
    let twice = once.tracked_apply_style(pos(0, 0), pos(1, 0), italic(true), "Other", "e");
    assert_eq!(mark_changes(&twice, 0), vec![None]);
    assert_eq!(
        twice.nth_paragraph(0).unwrap().mark_revisions[0].author,
        "Reviewer"
    );
    /* Un-bold (an explicit OFF looks like the unset bold of before). */
    let back = once.tracked_apply_style(pos(0, 0), pos(1, 0), bold(false), "Reviewer", "d");
    assert!(mark_changes(&back, 0).is_empty());
    let untracked = once.apply_style(pos(0, 0), pos(1, 0), bold(false));
    assert!(mark_changes(&untracked, 0).is_empty());
    /* A record keeping unmodeled children (read from a file) is never
    judged by the modeled look alone. */
    let mut source = once.clone();
    let mut p = source.nth_paragraph(0).unwrap().clone();
    p.mark_revisions[0].prev_attrs = Some(SpanStyle {
        grab_bag: Some(Box::new(GrabBag {
            fragments: vec![b"<w:lang w:val=\"en-GB\"/>".to_vec()],
        })),
        ..SpanStyle::default()
    });
    source = DocumentTree::from_rich_paragraphs([p, with_mark("two", None)]);
    let kept = source.apply_style(pos(0, 0), pos(1, 0), bold(false));
    assert_eq!(mark_changes(&kept, 0).len(), 1);
}

/// Issue #372 — a mark that is format-changed AND deleted: accept merges
/// the paragraphs (the deletion wins), reject keeps them apart with the
/// mark's formatting restored.
#[test]
fn a_format_changed_deleted_mark_resolves_both() {
    let doc = DocumentTree::from_rich_paragraphs([
        with_mark("one", Some(sized(11.0))),
        with_mark("two", None),
    ]);
    let changed = doc.tracked_apply_style(pos(0, 0), pos(1, 0), bold(true), "Reviewer", "d");
    let deleted = changed.tracked_delete_range(pos(0, 3), pos(1, 0), "Reviewer".into(), "d".into());
    let kinds: Vec<RevisionKind> = deleted
        .nth_paragraph(0)
        .unwrap()
        .mark_revisions
        .iter()
        .map(|r| r.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![RevisionKind::FormatChange, RevisionKind::Delete]
    );
    let accepted = deleted.resolve_all_revisions(true);
    assert_eq!(accepted.nth_paragraph(0).unwrap().text, "onetwo");
    let rejected = deleted.resolve_all_revisions(false);
    assert_eq!(rejected.nth_paragraph(0).unwrap().text, "one");
    assert_eq!(mark_of(&rejected, 0), Some(sized(11.0)));
    assert!(!rejected.has_revisions());
}
