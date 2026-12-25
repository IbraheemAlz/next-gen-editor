//! Issue #630 — the list a paragraph is in is ONE rule: its own
//! `<w:numPr>` (`direct_overrides.list_item`), else its style chain's
//! (`ParaProperties::list_binding` over the cascade). Every engine path
//! that sets a style ([`DocumentTree::set_paragraph_style`], the `w:next`
//! split, [`DocumentTree::modify_style`]) or mints a paragraph
//! ([`StyleCascade::recompute`]) applies it — the marker shows at once,
//! not only after save + reopen — and the list commands bind through the
//! direct formatting ([`StyleCascade::bind_list`]).

use super::*;
use crate::numbering::ListSynthesisKind;

fn style(id: &str, list_item: Option<ListItem>, next: Option<&str>) -> ParagraphStyle {
    ParagraphStyle {
        id: id.into(),
        name: id.into(),
        based_on: Some("Normal".into()),
        next: next.map(String::from),
        para: ParaProperties {
            list_item: list_item.map(NumPr::from),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// Three plain paragraphs; `Normal` (default), `ListNumber` (numbered:
/// `numId` = the synthesized decimal list), `Heading` (numbered too,
/// `next` = `Normal`).
fn doc() -> (DocumentTree, u32) {
    let mut d = DocumentTree::from_paragraphs(["one", "two", "three"].map(String::from));
    let num_id = d.numbering_mut().start_new_list(ListSynthesisKind::Number);
    let numbered = Some(ListItem { num_id, ilvl: 0 });
    let mut normal = style("Normal", None, None);
    normal.based_on = None;
    normal.is_default = true;
    d.styles.insert("Normal".into(), normal);
    d.styles
        .insert("ListNumber".into(), style("ListNumber", numbered, None));
    d.styles
        .insert("Heading".into(), style("Heading", numbered, Some("Normal")));
    (d, num_id)
}

fn para(d: &DocumentTree, i: u32) -> &Paragraph {
    d.nth_paragraph(i).expect("paragraph")
}

fn markers(d: &DocumentTree) -> Vec<Option<String>> {
    (0..d.paragraph_count())
        .map(|i| para(d, i).resolved_marker.clone())
        .collect()
}

#[test]
fn applying_a_list_style_makes_list_items_with_markers() {
    let (d, num_id) = doc();
    let d = d.set_paragraph_style(at(0, 0), at(1, 0), Some("ListNumber".into()));
    for i in 0..2 {
        let p = para(&d, i);
        assert_eq!(p.list_item, Some(ListItem { num_id, ilvl: 0 }), "{i}");
        assert_eq!(p.direct_overrides.list_item, None, "inherited, not direct");
        assert!(p.resolved_list_indent.is_some(), "the level's indent");
    }
    assert_eq!(
        markers(&d),
        vec![Some("1.".into()), Some("2.".into()), None]
    );
    /* Back to `Normal`: out of the list again. */
    let d = d.set_paragraph_style(at(0, 0), at(0, 0), Some("Normal".into()));
    assert_eq!(para(&d, 0).list_item, None);
    assert_eq!(markers(&d), vec![None, Some("1.".into()), None]);
}

#[test]
fn an_own_list_survives_any_restyle() {
    let (d, num_id) = doc();
    let d = d.toggle_list_on_range(at(2, 0), at(2, 0), ListSynthesisKind::Bullet);
    let own = para(&d, 2).list_item.expect("bullet");
    assert_ne!(own.num_id, num_id);
    assert_eq!(para(&d, 2).direct_overrides.list_item, Some(own.into()));
    for style in ["ListNumber", "Normal"] {
        let r = d.set_paragraph_style(at(2, 0), at(2, 0), Some(style.into()));
        assert_eq!(para(&r, 2).list_item, Some(own), "{style}");
    }
}

#[test]
fn leaving_or_relevelling_a_style_list_is_direct_formatting() {
    let (d, num_id) = doc();
    let d = d.set_paragraph_style(at(0, 0), at(2, 0), Some("ListNumber".into()));
    /* Tab on the second item: a direct binding at level 1. */
    let deeper = d.change_list_level_on_range(at(1, 0), at(1, 0), 1);
    let p = para(&deeper, 1);
    assert_eq!(p.list_item, Some(ListItem { num_id, ilvl: 1 }));
    assert_eq!(p.direct_overrides.list_item, p.list_item.map(NumPr::from));
    /* List off on the third: Word's removal over the style's list, kept
    through a restyle into the same style. */
    let off = d.clear_list_item_on_range(at(2, 0), at(2, 0));
    let p = para(&off, 2);
    assert_eq!(p.list_item, None);
    assert_eq!(p.direct_overrides.list_item, Some(NumPr::NO_LIST));
    assert_eq!(
        markers(&off),
        vec![Some("1.".into()), Some("2.".into()), None]
    );
    let again = off.set_paragraph_style(at(2, 0), at(2, 0), Some("ListNumber".into()));
    assert_eq!(para(&again, 2).list_item, None);
    /* List off where nothing is inherited records nothing. */
    let plain = DocumentTree::from_text("x")
        .toggle_list_on_range(at(0, 0), at(0, 0), ListSynthesisKind::Bullet)
        .clear_list_item_on_range(at(0, 0), at(0, 0));
    assert_eq!(para(&plain, 0).direct_overrides.list_item, None);
    assert_eq!(para(&plain, 0).list_item, None);
}

/// Enter at the end of a numbered heading gives the new paragraph
/// `Normal` (`w:next`) — and with it no list: the list was the heading
/// style's.
#[test]
fn the_next_style_leaves_the_heading_list_behind() {
    let (d, num_id) = doc();
    let d = d.set_paragraph_style(at(0, 0), at(0, 0), Some("Heading".into()));
    let d = d.split_paragraph(at(0, 3));
    assert_eq!(para(&d, 0).list_item, Some(ListItem { num_id, ilvl: 0 }));
    assert_eq!(para(&d, 1).style_id.as_deref(), Some("Normal"));
    assert_eq!(para(&d, 1).list_item, None);
    assert_eq!(para(&d, 1).resolved_marker, None);
}

/// `ModifyStyle` re-binds every paragraph of a style whose list changes,
/// and re-stamps the markers.
#[test]
fn modifying_a_style_list_rebinds_its_paragraphs() {
    let (d, _) = doc();
    let d = d.set_paragraph_style(at(0, 0), at(1, 0), Some("ListNumber".into()));
    let mut d = d;
    let bullet = d.numbering_mut().start_new_list(ListSynthesisKind::Bullet);
    let d = d.modify_style(
        "ListNumber",
        Some(ParaProperties {
            list_item: Some(NumPr {
                num_id: Some(bullet),
                ilvl: None,
            }),
            ..Default::default()
        }),
        None,
        None,
        None,
    );
    for i in 0..2 {
        assert_eq!(para(&d, i).list_item.map(|l| l.num_id), Some(bullet), "{i}");
        assert!(para(&d, i).resolved_marker.is_some(), "{i}");
    }
}

/// A paragraph minted in a list style (#560's
/// `DocumentTree::new_paragraph_in_style` -> `StyleCascade::new_paragraph`)
/// takes its list through the cascade, like the reader's.
#[test]
fn a_minted_paragraph_in_a_list_style_is_a_list_item() {
    let (d, num_id) = doc();
    let p = d.new_paragraph_in_style(Some("ListNumber".into()));
    assert_eq!(p.list_item, Some(ListItem { num_id, ilvl: 0 }));
    assert_eq!(p.direct_overrides.list_item, None);
    assert_eq!(p.direct_list_binding(), None, "nothing to write");
}

/// The binding a paragraph spells itself (what the writer emits).
#[test]
fn direct_list_binding_is_the_own_numpr() {
    let (d, num_id) = doc();
    let styled = d.set_paragraph_style(at(0, 0), at(0, 0), Some("ListNumber".into()));
    assert_eq!(para(&styled, 0).direct_list_binding(), None);
    let off = styled.clear_list_item_on_range(at(0, 0), at(0, 0));
    assert_eq!(para(&off, 0).direct_list_binding(), Some(NumPr::NO_LIST));
    /* A hand-built paragraph (no direct record) writes its binding, and a
    re-cascade keeps it as its own. */
    let item = Some(ListItem { num_id, ilvl: 2 });
    let mut legacy = Paragraph {
        list_item: item,
        ..Default::default()
    };
    assert_eq!(legacy.direct_list_binding(), item.map(NumPr::from));
    d.style_cascade().recompute(&mut legacy, &d.style_defaults);
    assert_eq!(legacy.list_item, item);
    assert_eq!(legacy.direct_overrides.list_item, item.map(NumPr::from));
    /* `numId` 0 is no list. */
    let none = ParaProperties {
        list_item: Some(NumPr::NO_LIST),
        ..Default::default()
    };
    assert_eq!(none.list_binding(), None);
}

/// Issue #651 — `<w:ilvl>` and `<w:numId>` cascade apart: a level alone (on
/// the paragraph, or on a style over a list style) moves within the list the
/// level below names; without one it binds nothing, and over a removal it
/// brings nothing back.
#[test]
fn a_level_alone_moves_within_the_inherited_list() {
    let (mut d, num_id) = doc();
    let level = |ilvl| {
        Some(NumPr {
            num_id: None,
            ilvl: Some(ilvl),
        })
    };
    let mut deeper = style("Deeper", None, None);
    deeper.based_on = Some("ListNumber".into());
    deeper.para.list_item = level(1);
    d.styles.insert("Deeper".into(), deeper);
    let mut level_in_no_list = style("Level", None, None);
    level_in_no_list.para.list_item = level(1);
    d.styles.insert("Level".into(), level_in_no_list);
    let in_style = |style: &str, own: Option<NumPr>| {
        let mut p = Paragraph {
            style_id: Some(style.into()),
            ..Default::default()
        };
        p.direct_overrides.list_item = own;
        d.style_cascade().recompute(&mut p, &d.style_defaults);
        p
    };
    let list = |ilvl| Some(ListItem { num_id, ilvl });
    assert_eq!(in_style("Deeper", None).list_item, list(1));
    assert_eq!(in_style("ListNumber", level(2)).list_item, list(2));
    assert_eq!(in_style("Deeper", level(0)).list_item, list(0));
    assert_eq!(in_style("Level", None).list_item, None);
    assert_eq!(in_style("Normal", level(2)).list_item, None);
    let own_list = NumPr {
        num_id: Some(num_id + 1),
        ilvl: None,
    };
    assert_eq!(
        in_style("Deeper", Some(own_list)).list_item,
        Some(ListItem {
            num_id: num_id + 1,
            ilvl: 1
        }),
        "the level is inherited like any other property"
    );

    /* Tab / Shift+Tab keep the paragraph's own spelling; leaving the list is
    the full removal, and joining another list names it. */
    let cascade = d.style_cascade();
    let mut p = in_style("ListNumber", level(2));
    cascade.bind_list(&mut p, &d.style_defaults, list(3));
    assert_eq!(p.direct_overrides.list_item, level(3));
    assert_eq!(p.list_item, list(3));
    assert_eq!(p.props.list_binding(), list(3));
    let other = ListItem {
        num_id: num_id + 1,
        ilvl: 0,
    };
    let mut q = p.clone();
    cascade.bind_list(&mut q, &d.style_defaults, Some(other));
    assert_eq!(q.direct_overrides.list_item, Some(other.into()));
    cascade.bind_list(&mut p, &d.style_defaults, None);
    assert_eq!(p.direct_overrides.list_item, Some(NumPr::NO_LIST));
    assert_eq!(p.list_item, None);
}

/// Every rendered paragraph's marker, in the order list numbering runs
/// (body + cells, `visit_rendered_paragraphs`).
fn deep_markers(d: &DocumentTree) -> Vec<Option<String>> {
    let mut out = Vec::new();
    let mut steps = Vec::new();
    visit_rendered_paragraphs(d.blocks.iter(), &mut steps, 0, &mut |_, p| {
        out.push(p.resolved_marker.clone());
    });
    out
}

/// Issue #1452 — so is the line the reader puts behind a table at the end.
#[test]
fn the_line_behind_a_table_counts_in_a_list_default_style() {
    let (mut d, num_id) = doc();
    let normal = d.styles.get_mut("Normal").expect("Normal");
    normal.para.list_item = Some(ListItem { num_id, ilvl: 0 }.into());
    let d = d.set_paragraph_style(at(0, 0), at(2, 0), None);
    let mut d = d.insert_table(BlockPath::top(1), 1, 2);
    d.blocks.truncate(2);
    d.add_paragraphs_behind_tables();
    let last = d.blocks[2].as_paragraph().expect("the line");
    assert!(last.is_added());
    let numbers = ["1.", "2.", "3.", "4."];
    assert_eq!(deep_markers(&d), numbers.map(|n| Some(n.to_owned())));
}

/// Issue #630 x #560 — when the DEFAULT paragraph style binds a list,
/// every paragraph the engine mints (a table's cells and escape
/// paragraph, a new row / column, the cells a split restores, the first
/// paragraph of an empty body) is a list item AND shows its marker at
/// once, numbered in document order — as after save + reopen. It used
/// to get `list_item` from the cascade but no marker until some later
/// edit re-stamped the document.
#[test]
fn minted_paragraphs_in_a_list_default_style_get_markers_at_once() {
    let (mut d, num_id) = doc();
    let normal = d.styles.get_mut("Normal").expect("Normal");
    normal.para.list_item = Some(ListItem { num_id, ilvl: 0 }.into());
    /* The three body paragraphs re-cascade into the default style's list
    (what the reader builds for them). */
    let d = d.set_paragraph_style(at(0, 0), at(2, 0), None);
    assert_eq!(
        markers(&d),
        [Some("1."), Some("2."), Some("3.")].map(|m| m.map(String::from))
    );

    /* A 1x2 table after the first paragraph: two cells + no escape (a
    paragraph follows). Numbering runs body 1, cells 2-3, body 4-5. */
    let t = d.insert_table(BlockPath::top(1), 1, 2);
    let numbers = |d: &DocumentTree| -> Vec<String> {
        deep_markers(d)
            .into_iter()
            .map(|m| m.unwrap_or_default())
            .collect()
    };
    assert_eq!(numbers(&t), ["1.", "2.", "3.", "4.", "5."]);
    let table = BlockPath::top(1);
    let rows = t.insert_row(table.clone(), 1);
    assert_eq!(numbers(&rows), ["1.", "2.", "3.", "4.", "5.", "6.", "7."]);
    let cols = rows.insert_column(table.clone(), 0);
    assert_eq!(numbers(&cols).len(), 9);
    assert!(
        numbers(&cols)
            .iter()
            .enumerate()
            .all(|(i, m)| *m == format!("{}.", i + 1))
    );
    /* Merge two cells of a row, then split them: the restored cell holds
    a minted paragraph again, numbered in place. */
    let merged = cols.merge_cells(table.clone(), 0, 0, 0, 1);
    let split = merged.split_cell(table, 0, 0);
    let n = numbers(&split);
    assert!(
        n.iter()
            .enumerate()
            .all(|(i, m)| *m == format!("{}.", i + 1)),
        "{n:?}"
    );

    /* Typing into an empty body mints its first paragraph. */
    let mut empty = d.clone();
    empty.blocks = crate::Vector::new();
    let typed = empty.insert_text(LogicalPos::new(BlockPath::top(0), 0), "x");
    assert_eq!(
        para(&typed, 0).list_item,
        Some(ListItem { num_id, ilvl: 0 })
    );
    assert_eq!(para(&typed, 0).resolved_marker.as_deref(), Some("1."));
}
