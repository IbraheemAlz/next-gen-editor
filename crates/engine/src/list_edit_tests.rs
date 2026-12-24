//! Issues #752 / #768 / #744 — list edits (`list_edit.rs`): Backspace at
//! the start of an item (number, then indent, then join — Word / Google
//! Docs), Tab on a list's first item (the whole list moves), Restart /
//! Continue numbering.

use std::sync::Arc;

use crate::numbering::{ListSynthesisKind, NumInstance};
use crate::{
    Block, BlockPath, DocumentTree, ListItem, LogicalPos, NumPr, ParaProperties, ParagraphStyle,
};

fn top(idx: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(idx), 0)
}

fn doc(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()))
}

fn toggle(d: &DocumentTree, from: u32, to: u32, kind: ListSynthesisKind) -> DocumentTree {
    d.toggle_list_on_range(top(from), top(to), kind)
}

fn markers(d: &DocumentTree) -> Vec<String> {
    d.blocks
        .iter()
        .map(|b| {
            b.as_paragraph()
                .and_then(|p| p.resolved_marker.clone())
                .unwrap_or_default()
        })
        .collect()
}

fn item(d: &DocumentTree, idx: usize) -> Option<ListItem> {
    d.blocks[idx].as_paragraph().and_then(|p| p.list_item)
}

/// `(start, hanging)` of the paragraph's resolved `props.indent`.
fn indent(d: &DocumentTree, idx: usize) -> (i32, i32) {
    let p = d.blocks[idx].as_paragraph().unwrap();
    (p.props.indent.start_twips, p.props.indent.hanging_twips)
}

/// `a1`, `a2` at level 0 and `a3` at level 1 of one bullet list.
fn c4_list() -> DocumentTree {
    let d = toggle(&doc(&["a1", "a2", "a3"]), 0, 2, ListSynthesisKind::Bullet);
    d.change_list_level_on_range(top(2), top(2), 1)
}

/// Oracle C4 — Backspace at the start of a level-0 item: #1 removes the
/// bullet (the text keeps its 720-twip indent), #2 the indent, and only
/// then does the caller join (`None`).
#[test]
fn backspace_at_a_level_0_item_removes_the_bullet_then_the_indent() {
    let d = c4_list();
    assert_eq!(item(&d, 1).map(|i| i.ilvl), Some(0));
    let d = d.backspace_outdent_at(&BlockPath::top(1)).expect("press 1");
    assert_eq!(item(&d, 1), None, "the bullet goes first");
    assert_eq!(markers(&d), ["•", "", "◦"]);
    assert_eq!(indent(&d, 1), (720, 0), "the text keeps its list indent");
    let p = d.blocks[1].as_paragraph().unwrap();
    assert_eq!(
        p.direct_overrides.indent.start_twips, 720,
        "as direct w:ind"
    );
    assert!(p.dirty, "the paragraph is regenerated on save");
    let d = d.backspace_outdent_at(&BlockPath::top(1)).expect("press 2");
    assert_eq!(indent(&d, 1), (0, 0), "then the indent");
    assert!(
        d.backspace_outdent_at(&BlockPath::top(1)).is_none(),
        "press 3 joins (the caller's merge)"
    );
    assert!(!d.backspace_outdents_at(&BlockPath::top(1)));
}

/// Oracle C5 — a level-2 item (`ilvl` 1, text at 1080 twips): the bullet
/// goes with the text kept at 1080, then the indent steps to the
/// level-1 text position (720), then to the margin.
#[test]
fn backspace_at_a_level_2_item_keeps_its_indent_then_steps_it_back() {
    let d = c4_list();
    let d = d.backspace_outdent_at(&BlockPath::top(2)).expect("press 1");
    assert_eq!(item(&d, 2), None);
    assert_eq!(indent(&d, 2), (1080, 0));
    let d = d.backspace_outdent_at(&BlockPath::top(2)).expect("press 2");
    assert_eq!(indent(&d, 2), (720, 0));
    let d = d.backspace_outdent_at(&BlockPath::top(2)).expect("press 3");
    assert_eq!(indent(&d, 2), (0, 0));
    assert!(d.backspace_outdent_at(&BlockPath::top(2)).is_none());
}

/// Issue #819 x #752 - Word's own list items stand in "List Paragraph",
/// which indents by 0.5 in itself: leaving the list keeps the text where the
/// LEVEL put it, and the last step reaches the margin (an explicit zero
/// holds the style's indent off; it used to snap back to 0.5 in, a press
/// that moved nothing). The style's own hanging does not come back either.
#[test]
fn backspace_steps_an_item_of_an_indented_style_to_the_margin() {
    let mut style = crate::Indent::default();
    style.set_start(720);
    style.set_hanging(240);
    let mut d = c4_list();
    d.styles.insert(
        "ListParagraph".into(),
        crate::ParagraphStyle {
            id: "ListParagraph".into(),
            para: crate::ParaProperties {
                indent: style,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let d = d.set_paragraph_style(top(2), top(2), Some("ListParagraph".into()));
    let shown = |d: &DocumentTree| {
        let i = d.blocks[2].as_paragraph().unwrap().shown_indent();
        (
            i.start_twips,
            i.end_twips,
            i.first_line_twips,
            i.hanging_twips,
        )
    };
    assert_eq!(shown(&d), (1080, 0, 0, 360), "the level's indent");
    let d = d.backspace_outdent_at(&BlockPath::top(2)).expect("press 1");
    assert_eq!(item(&d, 2), None);
    assert_eq!(shown(&d), (1080, 0, 0, 0), "the text stays");
    let d = d.backspace_outdent_at(&BlockPath::top(2)).expect("press 2");
    assert_eq!(shown(&d), (720, 0, 0, 0));
    let d = d.backspace_outdent_at(&BlockPath::top(2)).expect("press 3");
    assert_eq!(shown(&d), (0, 0, 0, 0), "the margin, not the style's");
    assert!(d.backspace_outdent_at(&BlockPath::top(2)).is_none());
}

/// Tab on the first item of a list that stands at 0.5 in, taken back to the
/// margin by Shift+Tab: the level says zero, so "List Paragraph" does not
/// push the items in again.
#[test]
fn a_list_shifted_to_the_margin_stays_there_in_an_indented_style() {
    let mut style = crate::Indent::default();
    style.set_start(720);
    let mut d = toggle(&doc(&["a"]), 0, 0, ListSynthesisKind::Bullet);
    d.styles.insert(
        "ListParagraph".into(),
        crate::ParagraphStyle {
            id: "ListParagraph".into(),
            para: crate::ParaProperties {
                indent: style,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut d = d.set_paragraph_style(top(0), top(0), Some("ListParagraph".into()));
    /* A level with no gutter, so the whole indent can go. */
    let num = item(&d, 0).unwrap().num_id;
    let abs = d.numbering.num_instances[&num].abstract_num_id;
    let levels = &mut std::sync::Arc::make_mut(&mut d.numbering)
        .abstract_nums
        .get_mut(&abs)
        .unwrap()
        .levels;
    levels.truncate(1);
    levels[0].indent = crate::Indent::default();
    levels[0].indent.set_start(360);
    let d = d.with_list_markers_refreshed();
    let shown = |d: &DocumentTree| {
        d.blocks[0]
            .as_paragraph()
            .unwrap()
            .shown_indent()
            .start_twips
    };
    assert_eq!(shown(&d), 360);
    let d = d
        .shift_list_indent_at(&BlockPath::top(0), -1)
        .expect("moves");
    assert_eq!(shown(&d), 0);
}

/// A plain paragraph with no indent joins at once (unchanged), and the
/// numbers after a removed item renumber.
#[test]
fn backspace_renumbers_the_rest_and_leaves_plain_paragraphs_alone() {
    let d = toggle(&doc(&["a", "b", "c"]), 0, 2, ListSynthesisKind::Number);
    let d = d.backspace_outdent_at(&BlockPath::top(1)).unwrap();
    assert_eq!(markers(&d), ["1.", "", "2."]);
    assert!(
        doc(&["x", "y"])
            .backspace_outdent_at(&BlockPath::top(1))
            .is_none()
    );
}

/// Issue #768 — only the first paragraph of a numId is its first item.
#[test]
fn the_first_item_of_a_list_is_the_first_paragraph_of_its_num() {
    let d = toggle(
        &doc(&["a", "b", "plain", "c"]),
        0,
        1,
        ListSynthesisKind::Number,
    );
    let d = toggle(&d, 3, 3, ListSynthesisKind::Number);
    assert!(d.is_first_list_item(&BlockPath::top(0)));
    assert!(!d.is_first_list_item(&BlockPath::top(1)));
    assert!(!d.is_first_list_item(&BlockPath::top(2)), "not a list item");
    assert!(d.is_first_list_item(&BlockPath::top(3)), "a second list");
}

/// Oracle E3 — Tab on a list's first item moves the WHOLE list one step
/// (every level, levels kept); another list over the same stock
/// definition does not move.
#[test]
fn shifting_a_list_moves_every_level_of_that_list_only() {
    let d = toggle(
        &doc(&["e1", "e2", "plain", "f1"]),
        0,
        1,
        ListSynthesisKind::Bullet,
    );
    let d = toggle(&d, 3, 3, ListSynthesisKind::Bullet);
    let (first, other) = (item(&d, 0).unwrap().num_id, item(&d, 3).unwrap().num_id);
    assert_ne!(first, other);
    let stamp = |d: &DocumentTree, i: usize| {
        d.blocks[i]
            .as_paragraph()
            .and_then(|p| p.resolved_list_indent)
            .map(|ind| ind.start_twips)
    };
    assert_eq!(stamp(&d, 0), Some(720));
    let shifted = d
        .shift_list_indent_at(&BlockPath::top(0), 1)
        .expect("shifted");
    assert_eq!(item(&shifted, 0).map(|i| i.ilvl), Some(0), "levels kept");
    assert_eq!(item(&shifted, 1).map(|i| i.ilvl), Some(0));
    assert_eq!(stamp(&shifted, 0), Some(1080), "one level step (360 twips)");
    assert_eq!(stamp(&shifted, 1), Some(1080));
    assert_eq!(stamp(&shifted, 3), Some(720), "the other list stays");
    for ilvl in 0..9u8 {
        let before = d
            .numbering
            .level_for(first, ilvl)
            .unwrap()
            .indent
            .start_twips;
        let after = shifted
            .numbering
            .level_for(first, ilvl)
            .unwrap()
            .indent
            .start_twips;
        assert_eq!(after, before + 360, "level {ilvl}");
    }
    assert!(shifted.numbering.dirty);
    /* Back left: stops where the first line would leave the margin. */
    let back = shifted
        .shift_list_indent_at(&BlockPath::top(0), -1)
        .unwrap();
    assert_eq!(stamp(&back, 0), Some(720));
    let edge = back.shift_list_indent_at(&BlockPath::top(0), -1).unwrap();
    assert_eq!(stamp(&edge, 0), Some(360), "level 0's bullet at the margin");
    assert!(edge.shift_list_indent_at(&BlockPath::top(0), -1).is_none());
    assert!(
        doc(&["x"])
            .shift_list_indent_at(&BlockPath::top(0), 1)
            .is_none()
    );
}

/// Issue #744 — Restart at 1 on the third item: it and the rest of its
/// list count from 1 on a fresh num whose every level carries a start
/// override (Word restarts a num's level only through one).
#[test]
fn restart_numbering_counts_the_rest_of_the_list_from_one() {
    let d = toggle(
        &doc(&["a", "b", "c", "plain", "d"]),
        0,
        2,
        ListSynthesisKind::Number,
    );
    let num = item(&d, 0).unwrap().num_id;
    /* `d`, after a plain paragraph, starts a list of its own (#689);
    Continue numbering joins it to the first one. */
    let d = toggle(&d, 4, 4, ListSynthesisKind::Number);
    assert_eq!(markers(&d), ["1.", "2.", "3.", "", "1."]);
    let d = d
        .continue_numbering_at(&BlockPath::top(4))
        .expect("continued");
    assert_eq!(item(&d, 4).unwrap().num_id, num);
    assert_eq!(markers(&d), ["1.", "2.", "3.", "", "4."]);
    let r = d
        .restart_numbering_at(&BlockPath::top(2))
        .expect("restarted");
    assert_eq!(markers(&r), ["1.", "2.", "1.", "", "2."]);
    let fresh = item(&r, 2).unwrap().num_id;
    assert_ne!(fresh, num);
    assert_eq!(
        item(&r, 4).unwrap().num_id,
        fresh,
        "the rest of the list follows"
    );
    let inst = &r.numbering.num_instances[&fresh];
    assert_eq!(
        inst.abstract_num_id,
        r.numbering.num_instances[&num].abstract_num_id
    );
    assert_eq!(inst.overrides.len(), 9);
    assert!(inst.overrides.iter().all(|o| o.start_override == Some(1)));
    assert!(r.numbering.dirty);
    assert!(
        r.restart_numbering_at(&BlockPath::top(2)).is_none(),
        "the first item of a list already starts it"
    );
    assert!(
        d.restart_numbering_at(&BlockPath::top(3)).is_none(),
        "not an item"
    );
}

/// Issue #744 — Continue numbering joins the closest previous list of the
/// same kind, skipping a list of another kind, levels kept.
#[test]
fn continue_numbering_joins_the_previous_list_of_the_same_kind() {
    let d = toggle(
        &doc(&["a", "b", "plain", "•", "c", "d"]),
        0,
        1,
        ListSynthesisKind::Number,
    );
    let d = toggle(&d, 3, 3, ListSynthesisKind::Bullet);
    let d = toggle(&d, 4, 5, ListSynthesisKind::Number);
    let d = d.change_list_level_on_range(top(5), top(5), 1);
    assert_eq!(markers(&d), ["1.", "2.", "", "•", "1.", "a."]);
    let c = d
        .continue_numbering_at(&BlockPath::top(4))
        .expect("continued");
    assert_eq!(markers(&c), ["1.", "2.", "", "•", "3.", "a."]);
    assert_eq!(item(&c, 4).unwrap().num_id, item(&c, 0).unwrap().num_id);
    assert_eq!(
        item(&c, 5).map(|i| (i.num_id, i.ilvl)),
        Some((item(&c, 0).unwrap().num_id, 1))
    );
    assert!(
        c.continue_numbering_at(&BlockPath::top(4)).is_none(),
        "nothing before it is another numbered list"
    );
    assert!(
        d.continue_numbering_at(&BlockPath::top(0)).is_none(),
        "no list before the first one"
    );
}

/// `texts` as items of the nums `nums` (0 = a plain paragraph) at the given
/// levels, every num over ONE stock numbered abstract and without a start
/// override — how a `.docx` may define the lists of one outline.
fn shared(items: &[(u32, u8)]) -> DocumentTree {
    let mut d = doc(&vec!["x"; items.len()]);
    let first = d.numbering_mut().start_new_list(ListSynthesisKind::Number);
    assert_eq!(first, 1);
    let abstract_num_id = d.numbering.num_instances[&first].abstract_num_id;
    for &(num_id, _) in items.iter().filter(|(n, _)| *n != 0) {
        d.numbering_mut().num_instances.insert(
            num_id,
            NumInstance {
                num_id,
                abstract_num_id,
                overrides: Vec::new(),
            },
        );
    }
    for (i, &(num_id, ilvl)) in items.iter().enumerate() {
        if let Some(Block::Paragraph(p)) = d.blocks.get_mut(i)
            && num_id != 0
        {
            p.list_item = Some(ListItem { num_id, ilvl });
            p.direct_overrides.list_item = p.list_item.map(NumPr::from);
        }
    }
    Arc::make_mut(&mut d.numbering).dirty = false;
    d.with_list_markers_refreshed()
}

/// Issue #803 — two nums over one abstract definition are one count, so
/// the second num's first item reads `3.`: it is no list's first item (Tab
/// demotes it), "Continue" has nothing to do, and "Restart at 1" — which
/// the old "first paragraph of its num" refusal blocked — starts a list
/// there; from then on it is one.
#[test]
fn a_num_that_goes_on_counting_can_restart_but_not_continue() {
    let d = shared(&[(1, 0), (1, 0), (0, 0), (2, 0), (2, 0)]);
    assert_eq!(markers(&d), ["1.", "2.", "", "3.", "4."]);
    let at = BlockPath::top(3);
    assert!(d.is_first_list_item(&BlockPath::top(0)));
    assert!(!d.is_first_list_item(&at), "it goes on from the first num");
    assert!(
        d.continue_numbering_at(&at).is_none(),
        "it continues already"
    );
    let r = d.restart_numbering_at(&at).expect("restarted");
    assert_eq!(markers(&r), ["1.", "2.", "", "1.", "2."]);
    assert!(r.is_first_list_item(&at));
    assert!(r.restart_numbering_at(&at).is_none(), "it starts at 1");
    let c = r.continue_numbering_at(&at).expect("continued");
    assert_eq!(markers(&c), ["1.", "2.", "", "3.", "4."]);

    /* The first num again: it goes on from the second one's count, and a
    restart there takes its later items along. */
    let back = shared(&[(1, 0), (2, 0), (1, 0), (1, 0)]);
    assert_eq!(markers(&back), ["1.", "2.", "3.", "4."]);
    let r = back
        .restart_numbering_at(&BlockPath::top(2))
        .expect("restarted");
    assert_eq!(markers(&r), ["1.", "2.", "1.", "2."]);
    assert_eq!(item(&r, 0).unwrap().num_id, 1, "earlier items stay");
}

/// Issues #744 x #803 — "Restart" on a nested item restarts that level;
/// the outer list goes on. The restarted item starts no list of its own
/// (Tab demotes it, the outer list does not move).
#[test]
fn restarting_a_nested_item_leaves_the_outer_list_alone() {
    let d = shared(&[(1, 0), (1, 1), (1, 1), (1, 0), (1, 1)]);
    assert_eq!(markers(&d), ["1.", "a.", "b.", "2.", "a."]);
    let at = BlockPath::top(2);
    let r = d.restart_numbering_at(&at).expect("restarted");
    assert_eq!(markers(&r), ["1.", "a.", "a.", "2.", "a."]);
    assert!(!r.is_first_list_item(&at));
    assert!(
        d.restart_numbering_at(&BlockPath::top(4)).is_none(),
        "the first item under 2. already starts its level"
    );
}

/// Bullets count nothing: neither command has anything to show, so neither
/// is an edit; every bullet num still is a list of its own for Tab.
#[test]
fn bullets_neither_restart_nor_continue() {
    let d = toggle(
        &doc(&["a", "b", "plain", "c"]),
        0,
        1,
        ListSynthesisKind::Bullet,
    );
    let d = toggle(&d, 3, 3, ListSynthesisKind::Bullet);
    assert!(d.restart_numbering_at(&BlockPath::top(1)).is_none());
    assert!(d.continue_numbering_at(&BlockPath::top(3)).is_none());
    assert!(d.is_first_list_item(&BlockPath::top(3)));
}

/// Issue #746 — every place a document names a list: paragraphs of every
/// story, cells and text boxes included, the binding a tracked change
/// recorded, paragraph and table styles, the document defaults.
#[test]
fn every_named_list_is_found() {
    use crate::{
        InlineKind, InlineObject, NoteStory, ParaPropsChange, Paragraph, Revision, RevisionKind,
        Table, TableCell, TableRegion, TableRow, TableStyle, TextBoxStory,
    };
    fn item_of(num_id: u32) -> Block {
        Block::Paragraph(Paragraph {
            list_item: Some(ListItem { num_id, ilvl: 0 }),
            ..Default::default()
        })
    }
    let props = |num_id: u32| ParaProperties {
        list_item: Some(NumPr {
            num_id: Some(num_id),
            ilvl: None,
        }),
        ..Default::default()
    };
    let cell = |blocks: Vec<Block>| {
        Block::Table(Table {
            rows: vec![TableRow {
                cells: vec![TableCell {
                    blocks,
                    ..Default::default()
                }],
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    };
    let boxed = Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![InlineObject {
            at: 0,
            kind: InlineKind::TextBox {
                width_emu: 1,
                height_emu: 1,
                story: Box::new(TextBoxStory {
                    body: vec![cell(vec![item_of(3)])],
                    ..Default::default()
                }),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        }],
        ..Default::default()
    });
    let mut changed = Paragraph {
        direct_overrides: props(4),
        ..Default::default()
    };
    changed.direct_overrides.change = Some(Box::new(ParaPropsChange {
        revision: Revision {
            start: 0,
            end: 0,
            kind: RevisionKind::FormatChange,
            author: String::new(),
            date: String::new(),
            id: None,
            prev_attrs: None,
            move_name: None,
        },
        style_id: None,
        props: props(5),
        list_item: Some(ListItem { num_id: 6, ilvl: 0 }),
    }));
    let mut d = DocumentTree::from_blocks([
        item_of(1),
        cell(vec![cell(vec![item_of(2)]), boxed]),
        Block::Paragraph(changed),
        Block::Paragraph(Paragraph {
            direct_overrides: ParaProperties {
                list_item: Some(NumPr::NO_LIST),
                ..Default::default()
            },
            ..Default::default()
        }),
    ]);
    d.headers.insert("h".into(), vec![item_of(7)]);
    d.footers.insert("f".into(), vec![item_of(8)]);
    let note = |num_id| NoteStory {
        body: vec![item_of(num_id)],
        ..Default::default()
    };
    d.footnote_stories.insert(2, note(9));
    d.endnote_stories.insert(2, note(10));
    d.styles.insert(
        "S".into(),
        ParagraphStyle {
            para: props(11),
            ..Default::default()
        },
    );
    let mut table_style = TableStyle::default();
    table_style
        .parts
        .entry(TableRegion::FirstRow)
        .or_default()
        .para = props(12);
    d.table_styles.insert("T".into(), table_style);
    d.style_defaults = props(13);
    assert_eq!(d.referenced_num_ids(), (1..=13).collect());
}
