//! Issue #819 — `<w:ind>` per attribute with explicit zeros, as it lays
//! out: a list item set flush at the margin, a list level inside "List
//! Paragraph", and the ruler's command over an indented style.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Indent, ListItem, NumPr};

fn indent(start: Option<i32>, first_line: Option<i32>, hanging: Option<i32>) -> Indent {
    let mut i = Indent::default();
    if let Some(v) = start {
        i.set_start(v);
    }
    if let Some(v) = first_line {
        i.set_first_line(v);
    }
    if let Some(v) = hanging {
        i.set_hanging(v);
    }
    i
}

/// An item of a list whose level sets text at `level` twips with a 0.25 in
/// hanging marker.
fn item(style: Indent, direct: Indent, own_list: bool, level: i32) -> engine::Paragraph {
    let li = ListItem { num_id: 1, ilvl: 1 };
    let mut p = engine::Paragraph {
        text: "item".into(),
        list_item: Some(li),
        resolved_marker: Some("a.".into()),
        resolved_list_indent: Some(indent(Some(level), None, Some(360))),
        ..Default::default()
    };
    p.props.indent = direct.over(style);
    p.direct_overrides.indent = direct;
    p.direct_overrides.list_item = own_list.then_some(li.into());
    p
}

fn effective(p: &engine::Paragraph) -> (i32, i32, i32, i32) {
    let i = p.shown_indent();
    (
        i.start_twips,
        i.end_twips,
        i.first_line_twips,
        i.hanging_twips,
    )
}

/// "List Paragraph" (0.5 in) under a second-level item (1 in): the level
/// the paragraph's own `<w:numPr>` names sets the indent, the paragraph's
/// own `<w:ind>` beats both, part by part, zeros included.
#[test]
fn style_level_and_direct_indents_rank() {
    let list_paragraph = indent(Some(720), None, None);
    let none = Indent::default();
    assert_eq!(
        effective(&item(list_paragraph, none, true, 1440)),
        (1440, 0, 0, 360),
        "the level over the style"
    );
    assert_eq!(
        effective(&item(list_paragraph, none, false, 1440)),
        (720, 0, 0, 360),
        "a list the style binds: the style's own indent"
    );
    let mut level_alone = item(list_paragraph, none, false, 1440);
    level_alone.direct_overrides.list_item = Some(NumPr {
        num_id: None,
        ilvl: Some(1),
    });
    assert_eq!(
        effective(&level_alone),
        (1440, 0, 0, 360),
        "a level of its own within the style's list (issue #651)"
    );
    assert_eq!(
        effective(&item(
            list_paragraph,
            indent(Some(0), None, None),
            true,
            1440
        )),
        (0, 0, 0, 360),
        "flush, the level's hanging kept"
    );
    assert_eq!(
        effective(&item(
            list_paragraph,
            indent(Some(0), Some(0), None),
            true,
            1440
        )),
        (0, 0, 0, 0)
    );
    assert_eq!(
        effective(&item(none, indent(None, Some(200), None), true, 1440)),
        (1440, 0, 200, 0),
        "the first line alone"
    );
}

/// A flush item (`<w:ind w:left="0" w:firstLine="0"/>`) has no room for its
/// marker in front of the text: the marker stands at the margin and the
/// first line clears it, broken in the width that leaves (issue #760); the
/// other lines start at the margin. Left to right and right to left.
#[test]
fn a_flush_list_item_keeps_its_marker_clear_of_the_text() {
    for direction in [engine::TextDirection::Ltr, engine::TextDirection::Rtl] {
        let mut p = item(
            Indent::default(),
            indent(Some(0), Some(0), None),
            true,
            1440,
        );
        p.text = "word ".repeat(60);
        p.props.direction = Some(direction);
        let mut doc = DocumentTree::new();
        doc.blocks = vec![engine::Block::Paragraph(p)].into();
        let e = engine_with(doc);
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        let LayoutBlock::Paragraph(b) = &pages[0].blocks[0] else {
            panic!("paragraph");
        };
        let marker = &b.marker.as_ref().expect("marker").line;
        let (first, second) = (&b.lines[0], &b.lines[1]);
        let (m0, m1) = (marker.origin.x, marker.origin.x + marker.width);
        /* The space the line wraps at hangs past the far margin (#702). */
        let space = {
            let run = first.runs.iter().find(|r| {
                let end = first.runs.iter().map(|r| r.source_range.end).max();
                Some(r.source_range.end) == end
            });
            let glyphs = &run.expect("a run").glyphs;
            glyphs
                .iter()
                .max_by_key(|g| g.cluster)
                .map_or(0.0, |g| g.x_advance)
        };
        if direction == engine::TextDirection::Ltr {
            assert_eq!(m0, 0.0);
            assert!(first.origin.x > m1, "{} vs {m1}", first.origin.x);
            assert!(second.origin.x.abs() < 0.01);
            let ink_end = first.origin.x + first.width - space;
            assert!(ink_end <= b.size.width + 0.01, "{ink_end}");
        } else {
            assert!((m1 - b.size.width).abs() < 0.01, "{m1}");
            let end = first.origin.x + first.width;
            assert!(end < m0, "{end} vs {m0}");
            assert!(first.origin.x + space >= -0.01, "{}", first.origin.x);
        }
    }
}

/// The ruler over a style that indents: 0 is stored as an explicit zero
/// there (it used to snap back to the style's 0.5 in), and stays unsaid
/// where nothing is inherited.
#[test]
fn a_zero_from_the_ruler_holds_the_styles_indent_off() {
    let mut doc = DocumentTree::from_paragraphs(["styled", "plain", "item"].map(String::from));
    doc.styles.insert(
        "Indented".into(),
        engine::ParagraphStyle {
            id: "Indented".into(),
            para: engine::ParaProperties {
                indent: indent(Some(720), Some(360), None),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut e = engine_with(doc);
    let at = |b| BridgeLogicalRange {
        start: bpos_top(b, 0),
        end: bpos_top(b, 0),
    };
    apply(
        &mut e,
        Command::ApplyStyle {
            range: Some(at(0)),
            style_id: Some("Indented".into()),
        },
    );
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(at(2)),
            kind: bridge::ListKind::Bullet,
        },
    );
    let set = |start_pt, first_line_pt| Command::SetParagraphIndent {
        range: Some(BridgeLogicalRange {
            start: bpos_top(0, 0),
            end: bpos_top(2, 1),
        }),
        start_pt: Some(start_pt),
        end_pt: Some(0.0),
        first_line_pt: Some(first_line_pt),
    };
    apply(&mut e, set(0.0, 0.0));
    let para = |i| {
        e.undo
            .current()
            .nth_paragraph(i)
            .expect("paragraph")
            .clone()
    };
    let (styled, plain, listed) = (para(0), para(1), para(2));
    assert!(styled.direct_overrides.indent.zero.start);
    assert!(styled.direct_overrides.indent.zero.first_line);
    assert!(
        !styled.direct_overrides.indent.zero.end,
        "nothing inherited"
    );
    assert_eq!(plain.direct_overrides.indent, Indent::default());
    /* The stock level: text at 0.5 in, the marker hanging 0.25 in. */
    let zero = listed.direct_overrides.indent.zero;
    assert_eq!((zero.start, zero.end, zero.first_line), (true, false, true));
    assert_eq!(effective(&listed), (0, 0, 0, 0), "flush");
    /* A re-cascade (a style edit, save + reopen) keeps it. */
    let doc = e.undo.current();
    let mut again = styled.clone();
    doc.style_cascade()
        .recompute(&mut again, &doc.style_defaults);
    assert_eq!(effective(&again), (0, 0, 0, 0));
}
