//! Issue #826 — the gap between two paragraphs is the LARGER of the space
//! after the first and the space before the second, in every place the
//! layout crate stacks blocks: the paginator's flow, the column balance, a
//! note cut at a page boundary and [`StackCursor`].

use super::tests::{a4_geometry, fake_paragraph};
use super::*;
use crate::boxes::stacked_height;

fn spaced(lines: usize, before: f32, after: f32) -> LayoutBlock {
    let mut p = fake_paragraph(lines, 16.0);
    p.flow.space_before = before;
    p.flow.space_after = after;
    LayoutBlock::Paragraph(p)
}

fn tops(blocks: &[LayoutBlock]) -> Vec<f32> {
    blocks.iter().map(|b| b.origin().y).collect()
}

fn paginator<'r>(rule: GapRule) -> Paginator<'r> {
    Paginator::with_default_bands(a4_geometry(), None, None)
        .with_strict_watchdog(true)
        .with_gap_rule(rule)
}

/// `(after, before)` pairs in one-line paragraphs of a page.
fn flow(rule: GapRule, spacing: &[(f32, f32)]) -> Vec<f32> {
    let mut pag = paginator(rule);
    for &(before, after) in spacing {
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph(1, 16.0)),
            before,
            after,
        );
    }
    tops(&pag.finish()[0].blocks)
}

/// The four pairs measured in Word for the web: 8 / 0, 8 / 48, 48 / 48 and
/// 72 / 48 pt (after / before) leave 8, 48, 48 and 72 pt.
#[test]
fn the_larger_of_after_and_before_is_the_gap() {
    for (after, before, gap) in [
        (8.0, 0.0, 8.0),
        (8.0, 48.0, 48.0),
        (48.0, 48.0, 48.0),
        (72.0, 48.0, 72.0),
        (0.0, 18.0, 18.0),
    ] {
        assert_eq!(GapRule::Larger.between(after, before), gap);
        assert_eq!(
            flow(GapRule::Larger, &[(0.0, after), (before, 0.0)]),
            vec![0.0, 16.0 + gap],
            "{after} after, {before} before"
        );
        let mut at = StackCursor::new(GapRule::Larger);
        let (mut a, mut b) = (spaced(1, 0.0, 0.0), spaced(1, 0.0, 0.0));
        at.place(&mut a, 0.0, after);
        at.place(&mut b, before, 5.0);
        assert_eq!(b.origin().y, 16.0 + gap, "stacked");
        assert_eq!(
            b.flow_spacing(),
            (before, 5.0),
            "the box keeps its own spacing"
        );
        assert_eq!(stacked_height(&[a, b]), 16.0 + gap + 16.0 + 5.0);
    }
}

/// `<w:doNotUseHTMLParagraphAutoSpacing/>`: the two add up.
#[test]
fn the_compatibility_rule_adds_the_two() {
    assert_eq!(
        flow(GapRule::Sum, &[(0.0, 8.0), (48.0, 0.0)]),
        vec![0.0, 16.0 + 56.0]
    );
}

/// Only neighbours weigh against each other: a page's first paragraph keeps
/// its whole space-before, a paragraph under a table too, and a page break
/// leaves the space-after of the page above behind.
#[test]
fn a_page_top_and_a_table_have_no_space_after_to_weigh() {
    assert_eq!(flow(GapRule::Larger, &[(12.0, 6.0)]), vec![12.0]);

    let mut pag = paginator(GapRule::Larger);
    pag.push_block(spaced(1, 0.0, 0.0), 0.0, 30.0);
    pag.force_page_break();
    pag.push_block(spaced(1, 0.0, 0.0), 12.0, 0.0);
    let pages = pag.finish();
    assert_eq!(tops(&pages[1].blocks), vec![12.0]);

    let mut pag = paginator(GapRule::Larger);
    pag.push_block(spaced(1, 0.0, 0.0), 0.0, 10.0);
    let table = super::tests::fake_table(&[(40.0, false)]);
    pag.push_block(LayoutBlock::Table(table), 0.0, 0.0);
    pag.push_block(spaced(1, 0.0, 0.0), 12.0, 0.0);
    assert_eq!(
        tops(&pag.finish()[0].blocks),
        vec![0.0, 26.0, 26.0 + 40.0 + 12.0]
    );
}

/// A section that starts below a balanced one weighs its first space-before
/// against the column it lands under: columns end at 50 (+ 30 after) and at
/// 70 (+ 0 after), so 20 pt before lands at `max(50 + 30, 70 + 20)`.
#[test]
fn the_gap_below_balanced_columns_is_the_deepest_columns() {
    let mut pag = paginator(GapRule::Larger);
    pag.set_columns(2, 12.0);
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 50.0)), 0.0, 30.0);
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 70.0)), 0.0, 0.0);
    pag.balance_current_section_columns();
    assert_eq!(pag.cursor_y(), 80.0);
    pag.set_columns(1, 0.0);
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 20.0, 0.0);
    let pages = pag.finish();
    assert_eq!(tops(&pages[0].blocks), vec![0.0, 0.0, 90.0]);
}

/// A note cut at a page boundary keeps the gaps between its paragraphs on
/// both sides of the cut (the slices used to be re-stacked edge to edge),
/// and its continuation opens without a space-before.
#[test]
fn a_cut_note_keeps_its_gaps() {
    let body: Vec<LayoutBlock> = {
        let mut at = StackCursor::default();
        (0..4)
            .map(|_| {
                let mut b = spaced(1, 0.0, 0.0);
                at.place(&mut b, 6.0, 10.0);
                b
            })
            .collect()
    };
    assert_eq!(tops(&body), vec![6.0, 32.0, 58.0, 84.0]);
    let (head, tail, first) = split_note_blocks(&body, 50.0, GapRule::Larger);
    assert_eq!(tops(&head), vec![6.0, 32.0]);
    assert_eq!(tops(&tail), vec![0.0, 26.0]);
    assert_eq!(first, 2);
    /* 47 pt: the second paragraph ends at 48 and no longer fits. */
    let (head, tail, first) = split_note_blocks(&body, 47.0, GapRule::Larger);
    assert_eq!((head.len(), tail.len(), first), (1, 3, 1));
}
