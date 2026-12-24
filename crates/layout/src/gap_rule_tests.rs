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

/// `blocks` stacked in a container of their own (a note's body) with the
/// spacing stamped on them.
fn stacked(blocks: impl IntoIterator<Item = LayoutBlock>) -> Vec<LayoutBlock> {
    let mut at = StackCursor::default();
    let mut out: Vec<LayoutBlock> = Vec::new();
    for mut b in blocks {
        let (before, after) = b.flow_spacing();
        at.place(out.last_mut(), &mut b, before, after);
        out.push(b);
    }
    out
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
        at.place(None, &mut a, 0.0, after);
        at.place(Some(&mut a), &mut b, before, 5.0);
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

/// Issue #879 (Word's page) — a page break character drops the space-before of
/// what stands on top of the new page; `pageBreakBefore` too, but not in the
/// compatibility modes before 15. A section's first paragraph keeps it.
#[test]
fn a_page_break_drops_the_space_before_on_top_of_the_new_page() {
    let breaks_after = || {
        let mut p = fake_paragraph(1, 16.0);
        p.page_break_after_line = vec![0];
        LayoutBlock::Paragraph(p)
    };
    let breaks_before = || {
        let mut p = fake_paragraph(1, 16.0);
        p.flow.page_break_before = true;
        LayoutBlock::Paragraph(p)
    };
    let plain = || LayoutBlock::Paragraph(fake_paragraph(1, 16.0));
    let second_page = |pag: Paginator<'_>| {
        let pages = pag.finish();
        assert_eq!(pages.len(), 2);
        tops(&pages[1].blocks)
    };

    let mut pag = paginator(GapRule::Larger);
    pag.push_block(breaks_after(), 0.0, 8.0);
    pag.push_block(plain(), 30.0, 10.0);
    pag.push_block(plain(), 30.0, 0.0);
    assert_eq!(second_page(pag), vec![0.0, 16.0 + 30.0]);

    for (kept, top) in [(false, 0.0), (true, 30.0)] {
        let mut pag = paginator(GapRule::Larger).with_page_break_before_gap(kept);
        pag.push_block(plain(), 0.0, 8.0);
        pag.push_block(breaks_before(), 30.0, 0.0);
        assert_eq!(second_page(pag), vec![top]);
        /* On top of the document it breaks nothing. */
        let mut pag = paginator(GapRule::Larger).with_page_break_before_gap(kept);
        pag.push_block(breaks_before(), 30.0, 0.0);
        assert_eq!(tops(&pag.finish()[0].blocks), vec![30.0]);
    }

    let mut pag = paginator(GapRule::Larger);
    pag.push_block(breaks_after(), 0.0, 8.0);
    pag.set_section_cursor(a4_geometry());
    pag.push_block(plain(), 30.0, 0.0);
    assert_eq!(second_page(pag), vec![30.0]);
}

/// Issue #879 (Word's page) — a continuous section in the middle of a page:
/// the space after the section above and the space before its own first
/// paragraph add up, 10 + 30.
#[test]
fn a_continuous_section_adds_the_two_gaps() {
    let plain = || LayoutBlock::Paragraph(fake_paragraph(1, 16.0));
    let mut pag = paginator(GapRule::Larger);
    pag.push_block(plain(), 0.0, 10.0);
    pag.set_section_cursor(a4_geometry());
    pag.push_block(plain(), 30.0, 10.0);
    pag.push_block(plain(), 30.0, 0.0);
    assert_eq!(
        tops(&pag.finish()[0].blocks),
        vec![0.0, 16.0 + 40.0, 72.0 + 30.0]
    );
}

/// Issue #842 — an automatic space-before (`ParaFlow::auto_before`) stands
/// only under another block: none at the top of a page or a column, however
/// it was opened, and whole under a table or a paragraph.
#[test]
fn an_automatic_space_before_never_opens_a_column() {
    let auto = || {
        let mut p = fake_paragraph(1, 16.0);
        p.flow.auto_before = true;
        LayoutBlock::Paragraph(p)
    };
    let plain = || LayoutBlock::Paragraph(fake_paragraph(1, 16.0));

    let mut pag = paginator(GapRule::Larger);
    pag.push_block(auto(), 14.0, 14.0);
    pag.push_block(auto(), 14.0, 14.0);
    pag.push_block(
        LayoutBlock::Table(super::tests::fake_table(&[(40.0, false)])),
        0.0,
        0.0,
    );
    pag.push_block(auto(), 14.0, 0.0);
    pag.force_page_break();
    pag.push_block(auto(), 14.0, 0.0);
    let pages = pag.finish();
    assert_eq!(tops(&pages[0].blocks), vec![0.0, 30.0, 60.0, 114.0]);
    assert_eq!(tops(&pages[1].blocks), vec![0.0]);

    /* A page break before the paragraph; a plain gap stays there. */
    for (flag, want) in [(true, 0.0), (false, 14.0)] {
        let mut p = fake_paragraph(1, 16.0);
        p.flow.auto_before = flag;
        p.flow.page_break_before = true;
        let mut pag = paginator(GapRule::Larger);
        pag.push_block(plain(), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(p), 14.0, 0.0);
        assert_eq!(tops(&pag.finish()[1].blocks), vec![want], "{flag}");
    }

    /* A section that starts further down the page is under something. */
    let mut pag = paginator(GapRule::Larger);
    pag.push_block(plain(), 0.0, 0.0);
    pag.set_section_cursor(a4_geometry());
    pag.push_block(auto(), 14.0, 0.0);
    assert_eq!(tops(&pag.finish()[0].blocks), vec![0.0, 30.0]);
}

/// Issue #842 — a block that opened a column in the flow, so without its
/// automatic gap, has it again where the column balance puts it under
/// another one: 300 + 390 fill the first column and the third block opens the
/// second; balanced, it follows the second block there.
#[test]
fn a_rebalanced_block_has_its_automatic_gap_again() {
    let mut pag = paginator(GapRule::Larger);
    pag.set_columns(2, 12.0);
    for (height, before) in [(300.0, 0.0), (390.0, 0.0), (100.0, 14.0)] {
        let mut p = fake_paragraph(1, height);
        p.flow.auto_before = before > 0.0;
        pag.push_block(LayoutBlock::Paragraph(p), before, 0.0);
    }
    pag.balance_current_section_columns();
    assert_eq!(tops(&pag.finish()[0].blocks), vec![0.0, 0.0, 404.0]);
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
    let body = stacked((0..4).map(|_| spaced(1, 6.0, 10.0)));
    assert_eq!(tops(&body), vec![6.0, 32.0, 58.0, 84.0]);
    let (head, tail, first) = split_note_blocks(&body, 50.0, GapRule::Larger);
    assert_eq!(tops(&head), vec![6.0, 32.0]);
    assert_eq!(tops(&tail), vec![0.0, 26.0]);
    assert_eq!(first, 2);
    /* 47 pt: the second paragraph ends at 48 and no longer fits. */
    let (head, tail, first) = split_note_blocks(&body, 47.0, GapRule::Larger);
    assert_eq!((head.len(), tail.len(), first), (1, 3, 1));
}

/// Issue #857 — the note's hidden paragraphs, whose boxes take no room: one
/// stands with the text above it even where that text's space-after ends
/// below the page, so the continued part starts at the next paragraph of the
/// note (its clicks and its words used to go to the hidden one); alone they
/// are no part of the note.
#[test]
fn a_cut_note_never_ends_or_starts_with_a_hidden_paragraph_alone() {
    let ltr = text_pipeline::ShapingDirection::Ltr;
    let hidden = || LayoutBlock::Paragraph(ParagraphBox::collapsed(100.0, ltr));
    let body = stacked([spaced(1, 0.0, 10.0), hidden(), spaced(1, 0.0, 0.0)]);
    assert_eq!(tops(&body), vec![0.0, 26.0, 26.0]);
    let (head, tail, first) = split_note_blocks(&body, 21.0, GapRule::Larger);
    assert_eq!((head.len(), tail.len(), first), (2, 1, 2));

    let body = stacked([hidden(), spaced(2, 0.0, 0.0)]);
    let (head, tail, first) = split_note_blocks(&body, 8.0, GapRule::Larger);
    assert_eq!((head.len(), tail.len(), first), (0, 2, 0));
    let (head, tail, first) = split_note_blocks(&body, 20.0, GapRule::Larger);
    assert_eq!((head.len(), tail.len(), first), (2, 1, 1));
}

/* ------------------------------------------------------------------ */
/* Issue #648 — inside a shared border box.                            */
/* ------------------------------------------------------------------ */

/// `block` in a box of 1 pt lines, 4 pt from the text: 5 pt of room above
/// and below, less where a neighbour with the same borders continues it.
fn boxed(mut block: LayoutBlock) -> LayoutBlock {
    let edge = Some(engine::BorderStroke {
        style: engine::BorderStyle::Single,
        size_eighth_pt: 8,
        space_pt: Some(4),
        ..Default::default()
    });
    let strokes = engine::CellBorders {
        top: edge.clone(),
        left: edge.clone(),
        bottom: edge.clone(),
        right: edge,
        ..Default::default()
    };
    if let LayoutBlock::Paragraph(p) = &mut block {
        p.set_borders(crate::ParagraphBorders::new(&strokes, [0.0; 2], 1.0));
    }
    block
}

/// The border room above and below each block's text.
fn rooms(blocks: &[LayoutBlock]) -> Vec<(f32, f32)> {
    blocks
        .iter()
        .filter_map(LayoutBlock::as_paragraph)
        .map(|p| {
            let above = p.text_top();
            (above, p.size.height - above - p.text_height())
        })
        .collect()
}

/// The rule decides the gap, then the borders between two members go: what
/// is left between their texts is the plain paragraphs' gap — in the
/// paginator's flow and in a stacked container alike.
#[test]
fn a_shared_border_box_keeps_the_rules_gap_inside() {
    let spacing = [(0.0, 8.0), (12.0, 6.0), (4.0, 0.0)];
    for (rule, gaps) in [(GapRule::Larger, [12.0, 6.0]), (GapRule::Sum, [20.0, 10.0])] {
        let want = vec![0.0, 21.0 + gaps[0], 37.0 + gaps[0] + gaps[1]];
        let mut pag = paginator(rule);
        let mut at = StackCursor::new(rule);
        let mut stack: Vec<LayoutBlock> = Vec::new();
        for (before, after) in spacing {
            pag.push_block(boxed(spaced(1, 0.0, 0.0)), before, after);
            let mut b = boxed(spaced(1, 0.0, 0.0));
            at.place(stack.last_mut(), &mut b, before, after);
            stack.push(b);
        }
        let pages = pag.finish();
        for blocks in [&pages[0].blocks, &stack] {
            assert_eq!(tops(blocks), want, "{rule:?}");
            assert_eq!(rooms(blocks), [(5.0, 0.0), (0.0, 0.0), (0.0, 5.0)]);
        }
    }
}

/// A page break inside a member re-enters the flow at the cursor its gap
/// already moved: neither the gap nor the join counts twice. The box stays
/// open at the break (#823).
#[test]
fn a_forced_break_in_a_boxed_paragraph_counts_its_gap_once() {
    for (rule, gap) in [(GapRule::Larger, 12.0), (GapRule::Sum, 20.0)] {
        let mut pag = paginator(rule);
        pag.push_block(boxed(spaced(1, 0.0, 0.0)), 0.0, 8.0);
        let mut broken = boxed(spaced(2, 0.0, 0.0));
        if let LayoutBlock::Paragraph(p) = &mut broken {
            p.page_break_after_line = vec![0];
        }
        pag.push_block(broken, 12.0, 0.0);
        let pages = pag.finish();
        assert_eq!(tops(&pages[0].blocks), vec![0.0, 21.0 + gap], "{rule:?}");
        assert_eq!(rooms(&pages[0].blocks), [(5.0, 0.0), (0.0, 0.0)]);
        assert_eq!(tops(&pages[1].blocks), vec![0.0]);
        assert_eq!(rooms(&pages[1].blocks), [(0.0, 5.0)]);
    }
}

/// A note cut between two members: their box stays open on both sides of the
/// cut (#823), the gaps stay.
#[test]
fn a_cut_note_leaves_its_box_open_and_keeps_its_gaps() {
    let body = stacked((0..4).map(|_| boxed(spaced(1, 6.0, 10.0))));
    assert_eq!(tops(&body), vec![6.0, 37.0, 63.0, 89.0]);
    let (head, tail, first) = split_note_blocks(&body, 58.0, GapRule::Larger);
    assert_eq!((tops(&head), first), (vec![6.0, 37.0], 2));
    assert_eq!(rooms(&head), [(5.0, 0.0), (0.0, 0.0)]);
    assert_eq!(tops(&tail), vec![0.0, 26.0]);
    assert_eq!(rooms(&tail), [(0.0, 0.0), (0.0, 5.0)]);
    /* 57 pt: a member is fitted with the room that would close the box under
    it (#923), so the second one moves on; the box goes on with it. */
    let (head, tail, first) = split_note_blocks(&body, 57.0, GapRule::Larger);
    assert_eq!((tops(&head), first), (vec![6.0], 1));
    assert_eq!(rooms(&head), [(5.0, 0.0)], "open");
    assert_eq!(tops(&tail), vec![0.0, 26.0, 52.0]);
}

/// Balanced columns: one box over both columns, open between them (#823),
/// with the rule's gap inside; the next section weighs its space-before
/// against the space under them. Both columns hold 47: the first one has no
/// room for a bottom line, which is not drawn there, and stands under the
/// space before the section's first paragraph.
#[test]
fn a_balanced_box_keeps_the_rules_gap_inside() {
    let mut pag = paginator(GapRule::Larger);
    pag.set_columns(2, 12.0);
    for _ in 0..4 {
        pag.push_block(boxed(spaced(1, 0.0, 0.0)), 6.0, 10.0);
    }
    pag.balance_current_section_columns();
    assert_eq!(pag.cursor_y(), 6.0 + 47.0 + 10.0);
    pag.set_columns(1, 0.0);
    pag.push_block(spaced(1, 0.0, 0.0), 20.0, 0.0);
    let pages = pag.finish();
    let blocks = &pages[0].blocks;
    assert_eq!(tops(blocks), vec![6.0, 37.0, 0.0, 26.0, 6.0 + 47.0 + 20.0]);
    assert_eq!(
        rooms(&blocks[..4]),
        [(5.0, 0.0), (0.0, 0.0), (0.0, 0.0), (0.0, 5.0)]
    );
}
