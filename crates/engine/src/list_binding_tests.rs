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
            list_item,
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
    let num_id = d.numbering.synth_list_definition(ListSynthesisKind::Number);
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
    (0..d.paragraph_count() as u32)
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
    assert_eq!(para(&d, 2).direct_overrides.list_item, Some(own));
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
    assert_eq!(p.direct_overrides.list_item, p.list_item);
    /* List off on the third: Word's removal over the style's list, kept
    through a restyle into the same style. */
    let off = d.clear_list_item_on_range(at(2, 0), at(2, 0));
    let p = para(&off, 2);
    assert_eq!(p.list_item, None);
    assert_eq!(
        p.direct_overrides.list_item,
        Some(ListItem { num_id: 0, ilvl: 0 })
    );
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
    let mut defs = d.numbering.clone();
    let bullet = defs.synth_list_definition(ListSynthesisKind::Bullet);
    let d = DocumentTree {
        numbering: defs,
        ..d
    };
    let d = d.modify_style(
        "ListNumber",
        Some(ParaProperties {
            list_item: Some(ListItem {
                num_id: bullet,
                ilvl: 0,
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

/// A paragraph minted in a list style takes its list through the
/// cascade (`StyleCascade::recompute`), like the reader's.
#[test]
fn a_minted_paragraph_in_a_list_style_is_a_list_item() {
    let (d, num_id) = doc();
    let mut p = Paragraph {
        style_id: Some("ListNumber".into()),
        ..Default::default()
    };
    d.style_cascade().recompute(&mut p, &d.style_defaults);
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
    assert_eq!(
        para(&off, 0).direct_list_binding(),
        Some(ListItem { num_id: 0, ilvl: 0 })
    );
    /* A hand-built paragraph (no direct record) writes its binding, and a
    re-cascade keeps it as its own. */
    let item = Some(ListItem { num_id, ilvl: 2 });
    let mut legacy = Paragraph {
        list_item: item,
        ..Default::default()
    };
    assert_eq!(legacy.direct_list_binding(), item);
    d.style_cascade().recompute(&mut legacy, &d.style_defaults);
    assert_eq!(legacy.list_item, item);
    assert_eq!(legacy.direct_overrides.list_item, item);
    /* `numId` 0 is no list. */
    let none = ParaProperties {
        list_item: Some(ListItem { num_id: 0, ilvl: 0 }),
        ..Default::default()
    };
    assert_eq!(none.list_binding(), None);
}
