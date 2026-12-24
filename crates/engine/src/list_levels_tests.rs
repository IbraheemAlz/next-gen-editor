//! Issue #1250 — level keys in a list of one level: the mark stays.

use crate::numbering::{AbstractNum, LvlDef, NumFmt, NumInstance};
use crate::*;

/// The lists of a template of Word: every style a list of its own with one
/// level, the first `styles` of the family `name` in the document.
fn template(name: &str, styles: u32, tied: bool) -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs(["apple", "pear", "plum"].map(str::to_owned));
    for n in 1..=styles {
        let name = match n {
            1 => name.to_owned(),
            n => format!("{name} {n}"),
        };
        let id = name.replace(' ', "");
        let num_id = 50 + n;
        let mut level = LvlDef {
            num_fmt: NumFmt::Bullet,
            lvl_text: "\u{2022}".into(),
            style: tied.then(|| id.clone()),
            ..LvlDef::default()
        };
        level.indent.set_start(432 * n as i32);
        level.indent.set_hanging(432);
        let numbering = doc.numbering_mut();
        numbering
            .abstract_nums
            .insert(num_id, AbstractNum::new(num_id, vec![level]));
        numbering.num_instances.insert(
            num_id,
            NumInstance {
                num_id,
                abstract_num_id: num_id,
                overrides: Vec::new(),
            },
        );
        let style = ParagraphStyle {
            id: id.clone(),
            name,
            para: ParaProperties {
                list_item: Some(ListItem { num_id, ilvl: 0 }.into()),
                ..ParaProperties::default()
            },
            ..ParagraphStyle::default()
        };
        doc.styles.insert(id, style);
    }
    let id = name.replace(' ', "");
    doc.set_paragraph_style(at(0), at(2), Some(id))
}

fn at(paragraph: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(paragraph), 0)
}

fn key(doc: &DocumentTree, paragraph: u32, delta: i8) -> DocumentTree {
    let out = doc.change_list_level_on_range(at(paragraph), at(paragraph), delta);
    for i in 0..3 {
        let p = out.nth_paragraph(i).expect("a paragraph");
        assert!(p.resolved_marker.is_some(), "{} has its mark", p.text);
        if i != paragraph {
            let before = doc.nth_paragraph(i).expect("a paragraph");
            assert_eq!(p.style_id, before.style_id);
            assert_eq!(p.list_item, before.list_item);
            assert_eq!(p.direct_overrides, before.direct_overrides);
        }
    }
    out
}

/// Its style and where its text starts.
fn stands(doc: &DocumentTree, paragraph: u32) -> (&str, i32) {
    let p = doc.nth_paragraph(paragraph).expect("a paragraph");
    let style = p.style_id.as_deref().unwrap_or_default();
    (style, p.shown_indent().start_twips)
}

#[test]
fn tab_puts_the_item_into_the_next_style_and_shift_tab_back() {
    for (name, tied) in [
        ("List Bullet", true),
        ("List Bullet", false),
        ("List Number", true),
    ] {
        let doc = template(name, 3, tied);
        let id = name.replace(' ', "");
        let second = format!("{id}2");
        let third = format!("{id}3");
        assert_eq!(stands(&doc, 1), (id.as_str(), 432));
        let once = key(&doc, 1, 1);
        assert_eq!(stands(&once, 1), (second.as_str(), 864));
        let own = once.nth_paragraph(1).unwrap().direct_list_binding();
        assert_eq!(own, None, "in the list of its style");
        let twice = key(&once, 1, 1);
        assert_eq!(stands(&twice, 1), (third.as_str(), 1296));
        assert_eq!(key(&twice, 1, -1).nth_paragraph(1), once.nth_paragraph(1));
        assert_eq!(key(&twice, 1, -2).nth_paragraph(1), doc.nth_paragraph(1));
        /* No fewer than the first. */
        assert!(
            doc.try_change_list_level_on_range(at(1), at(1), -1)
                .is_none()
        );
    }
}

/// Behind the last style of the family, and in a document that has only the
/// first: the item keeps its list and stands further in, a stop a key.
#[test]
fn without_a_next_style_the_item_stands_one_step_further_in() {
    let doc = template("List Bullet", 1, true);
    let once = key(&doc, 1, 1);
    assert_eq!(stands(&once, 1), ("ListBullet", 720));
    let twice = key(&once, 1, 1);
    assert_eq!(stands(&twice, 1), ("ListBullet", 1440));
    let p = twice.nth_paragraph(1).unwrap();
    assert_eq!(
        p.list_item,
        Some(ListItem {
            num_id: 51,
            ilvl: 0
        })
    );
    assert_eq!(p.shown_indent().hanging_twips, 432, "the mark hangs");
    let back = key(&twice, 1, -1);
    assert_eq!(back.nth_paragraph(1), once.nth_paragraph(1));
    assert_eq!(key(&back, 1, -1).nth_paragraph(1), doc.nth_paragraph(1));

    /* From the last style: the step goes first, then the style. */
    let last = key(&template("List Bullet", 2, true), 1, 1);
    let further = key(&last, 1, 1);
    assert_eq!(stands(&further, 1), ("ListBullet2", 1440));
    let back = key(&further, 1, -1);
    assert_eq!(back.nth_paragraph(1), last.nth_paragraph(1));
    assert_eq!(stands(&key(&back, 1, -1), 1), ("ListBullet", 432));
}

/// The style of the document, in whatever language its id is.
#[test]
fn the_name_says_which_style_is_next() {
    let mut doc = template("List Bullet", 1, true);
    let list = ListItem {
        num_id: 51,
        ilvl: 0,
    };
    for (id, name, item) in [
        ("Aufzhlungszeichen2", "list bullet 2", Some(list)),
        /* No mark in it: not the next one. */
        ("ListBullet3", "List Bullet 3", None),
    ] {
        let style = ParagraphStyle {
            id: id.into(),
            name: name.into(),
            para: ParaProperties {
                list_item: item.map(Into::into),
                ..ParaProperties::default()
            },
            ..ParagraphStyle::default()
        };
        doc.styles.insert(id.into(), style);
    }
    let once = key(&doc, 1, 1);
    assert_eq!(stands(&once, 1).0, "Aufzhlungszeichen2");
    assert_eq!(stands(&key(&once, 1, 1), 1).0, "Aufzhlungszeichen2");
}

/// An item that is in a list of one level by itself, not by its style.
#[test]
fn an_item_of_its_own_list_keeps_its_level() {
    let doc = template("List Bullet", 3, true);
    let mut p = doc.nth_paragraph(1).unwrap().clone();
    let own = ListItem {
        num_id: 52,
        ilvl: 0,
    };
    p.style_id = None;
    doc.style_cascade().recompute(&mut p, &doc.style_defaults);
    doc.style_cascade()
        .bind_list(&mut p, &doc.style_defaults, Some(own));
    let mut blocks = doc.blocks.clone();
    blocks.set(1, Block::Paragraph(p));
    let doc = doc.with_blocks(blocks).with_list_markers_refreshed();
    let once = key(&doc, 1, 1);
    assert_eq!(once.nth_paragraph(1).unwrap().list_item, Some(own));
    assert_eq!(stands(&once, 1), ("", 1440));
    assert_eq!(key(&once, 1, -1).nth_paragraph(1), doc.nth_paragraph(1));
}

/// A file that has the damage in it: a level its list does not have.
#[test]
fn an_item_without_a_mark_gets_it_back() {
    let doc = template("List Bullet", 1, true);
    let lost = |doc: &DocumentTree| {
        let mut p = doc.nth_paragraph(1).unwrap().clone();
        let item = ListItem {
            num_id: 51,
            ilvl: 4,
        };
        doc.style_cascade()
            .bind_list(&mut p, &doc.style_defaults, Some(item));
        let mut blocks = doc.blocks.clone();
        blocks.set(1, Block::Paragraph(p));
        let out = doc.with_blocks(blocks).with_list_markers_refreshed();
        assert_eq!(out.nth_paragraph(1).unwrap().resolved_marker, None);
        out
    };
    for delta in [1, -1] {
        let back = key(&lost(&doc), 1, delta);
        assert_eq!(back.nth_paragraph(1), doc.nth_paragraph(1), "{delta}");
    }
    let styled = template("List Bullet", 2, true);
    assert_eq!(stands(&key(&lost(&styled), 1, 1), 1).0, "ListBullet2");
}

/// A list of nine levels goes on as before, to its last one and no further.
#[test]
fn a_list_of_nine_levels_has_all_of_them() {
    let doc = DocumentTree::from_paragraphs(["a", "b", "c"].map(str::to_owned));
    let doc = doc.toggle_list_on_range(at(0), at(2), numbering::ListSynthesisKind::Number);
    let mut deep = doc.clone();
    for level in 1..=8 {
        deep = key(&deep, 1, 1);
        assert_eq!(
            deep.nth_paragraph(1).unwrap().list_item.unwrap().ilvl,
            level
        );
    }
    assert!(
        deep.try_change_list_level_on_range(at(1), at(1), 1)
            .is_none()
    );
    for _ in 0..8 {
        deep = key(&deep, 1, -1);
    }
    assert_eq!(deep.nth_paragraph(1), doc.nth_paragraph(1));
}
