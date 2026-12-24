//! Issue #689 — which list a `ToggleList { Bullet | Number }` binds its
//! paragraphs to. Word's rule: the toggle CONTINUES the list of the
//! adjacent paragraph (the one just before the range, else the one just
//! after it) when that list has the same kind, and otherwise starts a NEW
//! list — a fresh `<w:num>`, so the new items count from the start instead
//! of continuing whichever numbered list the document already had. The
//! choice never depends on `HashMap` iteration order.

use crate::numbering::{AbstractNum, ListSynthesisKind, LvlOverride, NumInstance};
use crate::{BlockPath, DocumentTree, LogicalPos};

fn top(idx: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(idx), 0)
}

fn doc(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()))
}

fn toggle(d: &DocumentTree, from: u32, to: u32, kind: ListSynthesisKind) -> DocumentTree {
    d.toggle_list_on_range(top(from), top(to), kind)
}

/// The resolved marker of every body paragraph (`""` for a non-item).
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

fn num_of(d: &DocumentTree, idx: usize) -> Option<u32> {
    d.blocks[idx]
        .as_paragraph()
        .and_then(|p| p.list_item)
        .map(|i| i.num_id)
}

#[test]
fn a_second_numbered_list_further_down_starts_at_one() {
    let d = doc(&["a", "b", "c", "plain", "d", "e"]);
    let d = toggle(&d, 0, 2, ListSynthesisKind::Number);
    let d = toggle(&d, 4, 5, ListSynthesisKind::Number);
    assert_eq!(markers(&d), ["1.", "2.", "3.", "", "1.", "2."]);
    assert_ne!(
        num_of(&d, 0),
        num_of(&d, 4),
        "an unrelated list must not share the first list's numId"
    );
}

#[test]
fn a_toggle_right_after_a_list_of_the_same_kind_continues_it() {
    let d = toggle(&doc(&["a", "b", "c"]), 0, 1, ListSynthesisKind::Number);
    let d = toggle(&d, 2, 2, ListSynthesisKind::Number);
    assert_eq!(markers(&d), ["1.", "2.", "3."]);
    assert_eq!(num_of(&d, 2), num_of(&d, 0));
}

#[test]
fn a_toggle_right_before_a_list_of_the_same_kind_joins_it() {
    let d = toggle(&doc(&["a", "b", "c"]), 1, 2, ListSynthesisKind::Number);
    let d = toggle(&d, 0, 0, ListSynthesisKind::Number);
    assert_eq!(markers(&d), ["1.", "2.", "3."]);
    assert_eq!(num_of(&d, 0), num_of(&d, 1));
}

#[test]
fn a_numbered_toggle_next_to_a_bullet_list_starts_its_own_list() {
    let d = toggle(&doc(&["a", "b", "c", "d"]), 0, 1, ListSynthesisKind::Bullet);
    let d = toggle(&d, 2, 3, ListSynthesisKind::Number);
    assert_eq!(markers(&d), ["•", "•", "1.", "2."]);
    /* And a bullet toggle after the numbered list does not join it. */
    let d = doc(&["a", "b", "c"]);
    let d = toggle(&d, 0, 1, ListSynthesisKind::Number);
    let d = toggle(&d, 2, 2, ListSynthesisKind::Bullet);
    assert_eq!(markers(&d), ["1.", "2.", "•"]);
}

/// An opened document's numbered list carrying a `<w:startOverride>` (5)
/// is not adjacent to the toggled paragraph: the new list neither takes
/// that list's numId (it would continue at 6) nor its start override.
#[test]
fn a_distant_toggle_never_joins_an_opened_documents_list() {
    let d = doc(&["opened", "plain", "new"]);
    let d = toggle(&d, 0, 0, ListSynthesisKind::Number);
    let mut d = d;
    let opened = num_of(&d, 0).expect("item");
    d.numbering_mut()
        .num_instances
        .get_mut(&opened)
        .expect("num")
        .overrides
        .push(LvlOverride {
            start_override: Some(5),
            ..LvlOverride::default()
        });
    let d = toggle(&d, 2, 2, ListSynthesisKind::Number);
    assert_eq!(markers(&d), ["5.", "", "1."]);
    assert_ne!(num_of(&d, 2), Some(opened));
}

/// Issue #689 item 3 — two candidate lists in the numbering store: the
/// old pick took the first `HashMap` entry, so documents built the same
/// way could bind the same toggle to different numIds (a recovery replay
/// could show other markers than the live session). Every build must make
/// the same choice.
#[test]
fn the_list_a_toggle_binds_to_does_not_depend_on_hash_order() {
    let mut picks = std::collections::BTreeSet::new();
    for _ in 0..32 {
        let mut d = doc(&["x"]);
        /* Fresh maps each round: a new `RandomState` per document. */
        d.numbering = Default::default();
        let stock = toggle(&doc(&["s"]), 0, 0, ListSynthesisKind::Number).numbering;
        let levels = stock
            .abstract_nums
            .values()
            .next()
            .expect("abs")
            .levels
            .clone();
        for (abs, num) in [(4u32, 9u32), (2, 3)] {
            d.numbering_mut().abstract_nums.insert(
                abs,
                AbstractNum {
                    id: abs,
                    levels: levels.clone(),
                },
            );
            d.numbering_mut().num_instances.insert(
                num,
                NumInstance {
                    num_id: num,
                    abstract_num_id: abs,
                    overrides: Vec::new(),
                },
            );
        }
        let d = toggle(&d, 0, 0, ListSynthesisKind::Number);
        let num = num_of(&d, 0).expect("item");
        picks.insert((num, d.numbering.num_instances[&num].abstract_num_id));
    }
    assert_eq!(picks.len(), 1, "same document, different picks: {picks:?}");
}

/// Re-toggling a list's own items keeps them in their list (no new num,
/// the numbering store untouched).
#[test]
fn re_toggling_a_lists_own_items_keeps_their_list() {
    let d = toggle(&doc(&["a", "b", "c"]), 0, 2, ListSynthesisKind::Bullet);
    let nums = d.numbering.num_instances.len();
    let again = toggle(&d, 1, 2, ListSynthesisKind::Bullet);
    assert_eq!(num_of(&again, 1), num_of(&d, 1));
    assert_eq!(again.numbering.num_instances.len(), nums);
}

/// "Adjacent" is the order list numbering counts in: through tables. A
/// paragraph below a table continues a list ending in the table's last
/// cell; one below a table whose last cell is plain text starts its own;
/// the second paragraph of a cell continues the first.
#[test]
fn adjacency_runs_in_numbering_order_through_tables() {
    let cell = |inner: u32| BlockPath {
        steps: vec![
            crate::PathStep::Block(1),
            crate::PathStep::Cell { row: 0, col: 0 },
            crate::PathStep::Block(inner),
        ],
    };
    let d = doc(&["a", "after"]).insert_table(BlockPath::top(1), 1, 1);
    let after = d
        .blocks
        .iter()
        .position(|b| b.as_paragraph().is_some_and(|p| p.text == "after"))
        .expect("the paragraph after the table") as u32;
    assert_eq!(after, 2, "[a, table, after]");

    /* The table's (plain) cell sits between the list and `after`. */
    let plain = toggle(&d, 0, 0, ListSynthesisKind::Number);
    let plain = toggle(&plain, after, after, ListSynthesisKind::Number);
    assert_ne!(num_of(&plain, 2), num_of(&plain, 0));
    assert_eq!(markers(&plain)[2], "1.");

    /* A numbered cell right before `after`: `after` continues it. */
    let d = d.insert_text(LogicalPos::new(cell(0), 0), "c1");
    let d = d.toggle_list_on_range(
        LogicalPos::new(cell(0), 0),
        LogicalPos::new(cell(0), 0),
        ListSynthesisKind::Number,
    );
    let d = toggle(&d, after, after, ListSynthesisKind::Number);
    let item = |d: &DocumentTree, p: BlockPath| d.paragraph_at_path(&p).and_then(|p| p.list_item);
    assert_eq!(num_of(&d, 2), item(&d, cell(0)).map(|i| i.num_id));
    assert_eq!(markers(&d)[2], "2.");

    /* Two paragraphs of one cell: the second continues the first. */
    let d = d.split_paragraph(LogicalPos::new(cell(0), 2));
    let d = d.toggle_list_on_range(
        LogicalPos::new(cell(1), 0),
        LogicalPos::new(cell(1), 0),
        ListSynthesisKind::Number,
    );
    assert_eq!(
        item(&d, cell(0)).map(|i| i.num_id),
        item(&d, cell(1)).map(|i| i.num_id)
    );
}

/// Issues #689 x #630 — a list a paragraph's STYLE binds is a list like
/// any other: a toggle right after it continues it (through the toggled
/// paragraph's own `<w:numPr>`, so a restyle keeps it), and a toggle on
/// the style's own item changes nothing (no direct binding written, no
/// undo step) — the toggle never fights `StyleCascade::recompute`.
#[test]
fn a_toggle_next_to_a_style_bound_list_continues_it() {
    use crate::{NumPr, ParaProperties, ParagraphStyle};
    let mut d = doc(&["one", "two"]);
    let num = d.numbering_mut().start_new_list(ListSynthesisKind::Number);
    d.styles.insert(
        "Normal".into(),
        ParagraphStyle {
            id: "Normal".into(),
            name: "Normal".into(),
            is_default: true,
            ..Default::default()
        },
    );
    d.styles.insert(
        "ListNumber".into(),
        ParagraphStyle {
            id: "ListNumber".into(),
            name: "ListNumber".into(),
            based_on: Some("Normal".into()),
            para: ParaProperties {
                list_item: Some(NumPr {
                    num_id: Some(num),
                    ilvl: None,
                }),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let d = d.set_paragraph_style(top(0), top(0), Some("ListNumber".into()));
    assert_eq!(markers(&d), ["1.", ""]);

    /* The style's own item: already in that list, nothing to do. */
    let (same, list) =
        d.toggle_list_on_range_joining(top(0), top(0), ListSynthesisKind::Number, None);
    assert!(
        same.is_none(),
        "a toggle on the style's own item changes nothing"
    );
    assert_eq!(list, Some(num));

    /* The plain paragraph right after it continues the style's list. */
    let d = toggle(&d, 1, 1, ListSynthesisKind::Number);
    assert_eq!(markers(&d), ["1.", "2."]);
    let two = d.blocks[1].as_paragraph().expect("two");
    assert_eq!(
        two.direct_overrides.list_item,
        Some(NumPr {
            num_id: Some(num),
            ilvl: Some(0)
        })
    );
    /* A restyle keeps the toggled binding. */
    let d = d.set_paragraph_style(top(1), top(1), Some("Normal".into()));
    assert_eq!(num_of(&d, 1), Some(num));
    assert_eq!(markers(&d), ["1.", "2."]);
}

/// `Heading1` numbered through its style on the paragraphs `heads` of
/// `lines`.
fn report(lines: &[&str], heads: &[u32]) -> DocumentTree {
    use crate::{NumPr, ParaProperties, ParagraphStyle};
    let mut d = doc(lines);
    let num = d.numbering_mut().start_new_list(ListSynthesisKind::Number);
    d.styles.insert(
        "Heading1".into(),
        ParagraphStyle {
            id: "Heading1".into(),
            name: "heading 1".into(),
            para: ParaProperties {
                list_item: Some(NumPr {
                    num_id: Some(num),
                    ilvl: Some(0),
                }),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    heads.iter().fold(d, |d, &i| {
        d.set_paragraph_style(top(i), top(i), Some("Heading1".into()))
    })
}

/// Issue #972 — Number beside a numbered heading starts a list; it used to
/// make the text the next heading and renumber the headings after it.
#[test]
fn a_toggle_beside_a_numbered_heading_starts_a_list_of_its_own() {
    let d = report(&["Intro", "a", "b", "Methods"], &[0, 3]);
    assert_eq!(markers(&d), ["1.", "", "", "2."]);
    /* Right after a heading, and right before one. */
    for at in [1, 2] {
        let t = toggle(&d, at, at, ListSynthesisKind::Number);
        assert_ne!(num_of(&t, at as usize), num_of(&t, 0), "paragraph {at}");
        let shown = markers(&t);
        assert_eq!(
            (&*shown[at as usize], &*shown[3]),
            ("1.", "2."),
            "{shown:?}"
        );
    }
    /* A heading outside the headings' list still joins it. */
    let d = report(&["Intro", "Methods"], &[0, 1]).clear_list_item_on_range(top(1), top(1));
    assert_eq!(markers(&d), ["1.", ""]);
    let t = toggle(&d, 1, 1, ListSynthesisKind::Number);
    assert_eq!(markers(&t), ["1.", "2."]);
}

/// Issue #972 — "Continue numbering" looks for the previous LIST, over the
/// heading in between.
#[test]
fn continue_numbering_skips_the_headings() {
    let d = report(&["Intro", "a", "b", "Methods", "c"], &[0, 3]);
    let d = toggle(&d, 1, 2, ListSynthesisKind::Number);
    let d = toggle(&d, 4, 4, ListSynthesisKind::Number);
    assert_eq!(markers(&d), ["1.", "1.", "2.", "2.", "1."]);
    let d = d
        .continue_numbering_at(&top(4).path)
        .expect("a list to continue");
    assert_eq!(markers(&d), ["1.", "1.", "2.", "2.", "3."]);
    assert_eq!(num_of(&d, 4), num_of(&d, 1));
}

/// Issue #1004 — Bullet to Number and back keeps the nesting.
#[test]
fn a_nested_list_keeps_its_levels_when_its_kind_changes() {
    let levels = |d: &DocumentTree| -> Vec<u8> {
        d.blocks
            .iter()
            .filter_map(|b| b.as_paragraph()?.list_item.map(|li| li.ilvl))
            .collect()
    };
    let d = toggle(&doc(&["a", "b", "c", "d"]), 0, 3, ListSynthesisKind::Bullet);
    let d = d.change_list_level_on_range(top(1), top(2), 1);
    let d = d.change_list_level_on_range(top(2), top(2), 1);
    assert_eq!(levels(&d), [0, 1, 2, 0]);
    let n = toggle(&d, 0, 3, ListSynthesisKind::Number);
    assert_eq!(levels(&n), [0, 1, 2, 0]);
    assert_eq!(markers(&n), ["1.", "a.", "i.", "2."]);
    /* Number again on the nested item: nothing to do. */
    let (same, _) = n.toggle_list_on_range_joining(top(1), top(1), ListSynthesisKind::Number, None);
    assert!(same.is_none());
    assert_eq!(
        levels(&toggle(&n, 0, 3, ListSynthesisKind::Bullet)),
        [0, 1, 2, 0]
    );
}

/// Issue #982 — the last item of the only list gives its number back when a
/// style change takes it out of the list.
#[test]
fn the_last_item_shows_no_number_after_a_style_change() {
    let d = report(&["Intro", "text"], &[0]);
    assert_eq!(markers(&d), ["1.", ""]);
    let d = d.set_paragraph_style(top(0), top(0), Some("Normal".into()));
    assert_eq!(markers(&d), ["", ""]);
    let p = d.blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(
        (p.resolved_marker.clone(), p.resolved_list_indent),
        (None, None)
    );
}
