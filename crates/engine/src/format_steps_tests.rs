//! Issue #848 — font-size, alignment, indent and line-spacing steps.

use super::*;
use crate::format_steps::{AlignTo, FontSizeStep};
use crate::numbering::ListSynthesisKind;

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset,
    }
}

fn para(d: &DocumentTree, at: u32) -> &Paragraph {
    d.paragraph_at_path(&BlockPath::top(at)).expect("paragraph")
}

fn doc(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()))
}

fn defaults() -> SpanStyle {
    SpanStyle {
        font_size: Some(12.0),
        font_size_cs: Some(12.0),
        ..SpanStyle::default()
    }
}

#[test]
fn a_size_step_walks_words_list_and_stays_in_range() {
    let up = |pt| FontSizeStep::Larger.from(pt);
    let down = |pt| FontSizeStep::Smaller.from(pt);
    assert_eq!(
        [up(8.0), up(10.5), up(28.0), up(72.0), up(75.0)],
        [9.0, 11.0, 36.0, 80.0, 80.0]
    );
    assert_eq!(
        [down(12.0), down(10.5), down(8.0), down(80.0), down(75.0)],
        [11.0, 10.0, 7.0, 72.0, 72.0]
    );
    assert_eq!([up(1638.0), down(1.0)], [1638.0, 1.0]);
    assert_eq!(FontSizeStep::PointUp.from(10.5), 11.5);
    assert_eq!(FontSizeStep::PointDown.from(1.0), 1.0);
    assert_eq!(FontSizeStep::PointUp.from(1638.0), 1638.0);
}

/// Every run steps from its own size, both scripts' sizes with it.
#[test]
fn every_run_steps_from_its_own_size() {
    let d = DocumentTree::from_text("smallLARGE");
    let d = d.apply_style(
        pos(0, 5),
        pos(0, 10),
        SpanStyle {
            font_size: Some(24.0),
            ..SpanStyle::default()
        },
    );
    let targets = d.range_targets(&pos(0, 0), &pos(0, 10));
    let up = d
        .try_step_font_size(&targets, FontSizeStep::Larger, &defaults(), None)
        .expect("stepped");
    let p = para(&up, 0);
    assert_eq!(p.style_at(0).font_size, Some(14.0));
    assert_eq!(p.style_at(0).font_size_cs, Some(14.0));
    assert_eq!(p.style_at(5).font_size, Some(26.0));
    /* At the end of the range nothing moves: no change at all. */
    let tiny = d.apply_style(
        pos(0, 0),
        pos(0, 10),
        SpanStyle {
            font_size: Some(1.0),
            font_size_cs: Some(1.0),
            ..SpanStyle::default()
        },
    );
    assert!(
        tiny.try_step_font_size(&targets, FontSizeStep::PointDown, &defaults(), None)
            .is_none()
    );
}

/// Left and right are sides of the page: the logical alignment follows each
/// paragraph's direction. What a paragraph already shows is no change.
#[test]
fn a_side_resolves_per_paragraph_direction() {
    let d = doc(&["one", "two"]).set_direction(pos(1, 0), pos(1, 0), TextDirection::Rtl);
    let left = d
        .try_align_to(pos(0, 0), pos(1, 1), AlignTo::Left)
        .expect("aligned");
    assert_eq!(para(&left, 0).props.alignment, None, "already on the left");
    assert_eq!(
        para(&left, 1).direct_overrides.alignment,
        Some(Alignment::End)
    );
    let right = left
        .try_align_to(pos(0, 0), pos(1, 1), AlignTo::Right)
        .expect("aligned");
    assert_eq!(para(&right, 0).props.alignment, Some(Alignment::End));
    /* Its start side again, as if nobody had touched it. */
    assert_eq!(para(&right, 1).props.alignment, None);
    assert_eq!(para(&right, 1).direct_overrides.alignment, None);
    assert!(
        right
            .try_align_to(pos(0, 0), pos(1, 1), AlignTo::Right)
            .is_none()
    );
}

/// Word for the web: a key takes its own alignment back, to the start side;
/// the start side's own key makes it justified. Right to left is the mirror
/// image.
#[test]
fn an_alignment_key_takes_its_alignment_back() {
    use Alignment::{Center, End, Justify, Start};
    let one = |d: &DocumentTree, to| d.align_key_back(&d.range_targets(&pos(0, 0), &pos(0, 0)), to);
    let d = doc(&["one", "two"]);
    assert_eq!(one(&d, AlignTo::Left), Some(Justify), "left by default");
    for (now, to, back) in [
        (Start, AlignTo::Left, Some(Justify)),
        (Justify, AlignTo::Left, None),
        (Center, AlignTo::Left, None),
        (Center, AlignTo::Center, Some(Start)),
        (Justify, AlignTo::Justify, Some(Start)),
        (End, AlignTo::Right, Some(Start)),
        (Start, AlignTo::Right, None),
    ] {
        let d = d.set_alignment(pos(0, 0), pos(0, 0), now);
        assert_eq!(one(&d, to), back, "{to:?} on {now:?}");
    }
    let rtl = d.set_direction(pos(0, 0), pos(0, 0), TextDirection::Rtl);
    assert_eq!(one(&rtl, AlignTo::Right), Some(Justify));
    let left = rtl.set_alignment(pos(0, 0), pos(0, 0), End);
    assert_eq!(one(&left, AlignTo::Left), Some(Start));

    /* Only when every paragraph is aligned so. */
    let both = d.range_targets(&pos(0, 0), &pos(1, 1));
    let first = d.set_alignment(pos(0, 0), pos(0, 0), Center);
    assert_eq!(first.align_key_back(&both, AlignTo::Center), None);
    let all = first.set_alignment(pos(1, 0), pos(1, 0), Center);
    assert_eq!(all.align_key_back(&both, AlignTo::Center), Some(Start));
    assert_eq!(all.align_key_back(&[], AlignTo::Center), None);
}

#[test]
fn line_spacing_that_already_shows_is_no_change() {
    let d = DocumentTree::from_text("one");
    assert!(
        d.try_space_lines(pos(0, 0), pos(0, 0), 1.0).is_none(),
        "single is the default"
    );
    let double = d
        .try_space_lines(pos(0, 0), pos(0, 0), 2.0)
        .expect("spaced");
    assert_eq!(
        para(&double, 0).props.line_height,
        Some(LineHeight::Auto { twips: 480 })
    );
    assert!(double.try_space_lines(pos(0, 0), pos(0, 0), 1.0).is_some());
}

/// Each paragraph steps from its own indent, to the half-inch stops; out
/// stops at the margin.
#[test]
fn an_indent_step_moves_to_the_next_stop() {
    let d = doc(&["one", "two"]).set_paragraph_indent(pos(1, 0), pos(1, 0), 50.0, 10.0, -20.0);
    let more = d
        .try_step_indent(pos(0, 0), pos(1, 1), true)
        .expect("indented");
    assert_eq!(para(&more, 0).props.indent.start_twips, 720);
    let second = para(&more, 1).props.indent;
    assert_eq!(
        (second.start_twips, second.end_twips, second.hanging_twips),
        (1440, 200, 400)
    );
    let back = more
        .try_step_indent(pos(0, 0), pos(1, 1), false)
        .expect("outdented");
    assert_eq!(para(&back, 0).props.indent.start_twips, 0);
    assert_eq!(para(&back, 1).props.indent.start_twips, 720);
    let floor = back
        .try_step_indent(pos(0, 0), pos(1, 1), false)
        .expect("outdented");
    assert_eq!(
        para(&floor, 1).props.indent.start_twips,
        400,
        "the first line is at the margin"
    );
    assert!(floor.try_step_indent(pos(0, 0), pos(1, 1), false).is_none());
}

/// Issue #819 — the step back to the margin says so where the style would
/// push the text in again, and writes no zero over nothing.
#[test]
fn an_indent_step_back_to_the_margin_holds_the_styles_indent_off() {
    let mut style = ParagraphStyle {
        id: "Quote".into(),
        ..ParagraphStyle::default()
    };
    style.para.indent.set_start(720);
    let mut d = doc(&["quoted", "plain"]);
    d.styles.insert("Quote".into(), style);
    let d = d.set_paragraph_style(pos(0, 0), pos(0, 0), Some("Quote".into()));
    assert_eq!(para(&d, 0).props.indent.start_twips, 720);
    let back = d
        .try_step_indent(pos(0, 0), pos(0, 0), false)
        .expect("outdented");
    let own = para(&back, 0).direct_overrides.indent;
    assert_eq!((own.start_twips, own.zero.start), (0, true));
    let mut again = para(&back, 0).clone();
    back.style_cascade()
        .recompute(&mut again, &back.style_defaults);
    assert_eq!(again.props.indent.start_twips, 0);

    let plain = d
        .try_step_indent(pos(1, 0), pos(1, 0), true)
        .and_then(|d| d.try_step_indent(pos(1, 0), pos(1, 0), false))
        .expect("in and out");
    assert_eq!(para(&plain, 1).direct_overrides.indent, Indent::default());
}

/// A list item changes its level; a caret in the first one moves the list.
#[test]
fn an_indent_step_in_a_list_is_a_level() {
    let d =
        doc(&["a", "b", "c"]).toggle_list_on_range(pos(0, 0), pos(1, 1), ListSynthesisKind::Bullet);
    let all = d.range_targets(&pos(0, 0), &pos(1, 1));
    assert!(d.shows_list(&all, ListSynthesisKind::Bullet));
    assert!(!d.shows_list(&all, ListSynthesisKind::Number));
    assert!(!d.shows_list(
        &d.range_targets(&pos(0, 0), &pos(2, 1)),
        ListSynthesisKind::Bullet
    ));

    let demoted = d
        .try_step_indent(pos(1, 1), pos(1, 1), true)
        .expect("demoted");
    assert_eq!(para(&demoted, 1).list_item.map(|i| i.ilvl), Some(1));
    /* The indent is the level's; List Paragraph's own ranks below it. */
    assert_eq!(para(&demoted, 1).direct_overrides.indent, Indent::default());

    let before = para(&d, 0)
        .resolved_list_indent
        .expect("list indent")
        .start_twips;
    let shifted = d
        .try_step_indent(pos(0, 1), pos(0, 1), true)
        .expect("shifted");
    assert_eq!(para(&shifted, 0).list_item.map(|i| i.ilvl), Some(0));
    assert!(
        para(&shifted, 0)
            .resolved_list_indent
            .expect("list indent")
            .start_twips
            > before
    );
    let back = shifted
        .try_step_indent(pos(0, 1), pos(0, 1), false)
        .expect("shifted back");
    assert_eq!(
        para(&back, 0).resolved_list_indent.map(|i| i.start_twips),
        Some(before)
    );

    /* Asked for the item alone, the list stays where it is. */
    let alone = d
        .try_step_items(pos(0, 1), pos(0, 1), true)
        .expect("demoted");
    let levels = [0, 1].map(|i| para(&alone, i).list_item.map(|i| i.ilvl));
    assert_eq!(levels, [Some(1), Some(0)]);
    assert_eq!(alone.numbering, d.numbering);

    /* A plain paragraph in the same range takes the indent. */
    let mixed = d
        .try_step_indent(pos(1, 0), pos(2, 1), true)
        .expect("stepped");
    assert_eq!(para(&mixed, 1).list_item.map(|i| i.ilvl), Some(1));
    assert_eq!(para(&mixed, 2).props.indent.start_twips, 720);
}
