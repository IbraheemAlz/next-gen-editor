//! Issue #887 — lists made with a Word list style: definition 0 holds the
//! levels of style `Outline`, whose num is 1; definition 1 refers to the
//! style, and nums 2 and 3 are lists in it.

use super::*;
use crate::ListItem;
use crate::numbering::{ListSynthesisKind, LvlOverride, NumFmt};

fn level(ilvl: u8, num_fmt: NumFmt, text: &str) -> LvlDef {
    LvlDef {
        ilvl,
        num_fmt,
        lvl_text: text.into(),
        ..LvlDef::default()
    }
}

fn num(num_id: u32, abstract_num_id: u32, overrides: Vec<LvlOverride>) -> (u32, NumInstance) {
    let num = NumInstance {
        num_id,
        abstract_num_id,
        overrides,
    };
    (num_id, num)
}

fn refers_to(id: u32, style: &str) -> (u32, AbstractNum) {
    let definition = AbstractNum {
        num_style_link: Some(style.into()),
        ..AbstractNum::new(id, Vec::new())
    };
    (id, definition)
}

fn defs() -> NumberingDefinitions {
    let levels = vec![
        level(0, NumFmt::UpperLetter, "%1."),
        level(1, NumFmt::Decimal, "%1.%2"),
    ];
    let of_the_style = AbstractNum {
        style_link: Some("Outline".into()),
        ..AbstractNum::new(0, levels)
    };
    NumberingDefinitions {
        abstract_nums: [(0, of_the_style), refers_to(1, "Outline")].into(),
        num_instances: [num(1, 0, vec![]), num(2, 1, vec![]), num(3, 1, vec![])].into(),
        style_nums: [("Outline".to_string(), 1)].into(),
        ..Default::default()
    }
}

/// The markers of `(numId, ilvl)` items in document order.
fn show(defs: &NumberingDefinitions, items: &[(u32, u8)]) -> Vec<String> {
    let items: Vec<_> = items
        .iter()
        .map(|&(num_id, ilvl)| Some(ListItem { num_id, ilvl }))
        .collect();
    crate::list_count::compute_item_markers(&items, defs)
        .into_iter()
        .map(|(marker, _)| marker.unwrap_or_else(|| "-".into()))
        .collect()
}

/// The levels are the style's; the count is the list's own definition's
/// (not measured in Word: #803's rule, and what Open-Xml-PowerTools does).
#[test]
fn a_list_in_a_list_style_shows_the_styles_levels() {
    let defs = defs();
    assert_eq!(
        show(&defs, &[(1, 0), (2, 0), (2, 1), (3, 0), (1, 0), (2, 1)]),
        ["A.", "A.", "A.1", "B.", "B.", "B.1"]
    );
    assert_eq!(defs.level_place(1, 1), Some(LevelPlace::Definition(0)));
    assert_eq!(defs.level_place(1, 2), None);
}

/// The num of the style comes with its overrides: a level it replaces, a
/// start it sets. The list's own num goes before them.
#[test]
fn the_nums_own_overrides_go_before_the_styles() {
    let mut defs = defs();
    let own = |ilvl, start, lvl| LvlOverride {
        ilvl,
        start_override: start,
        lvl,
        lvl_from: None,
    };
    defs.num_instances.extend([
        num(
            1,
            0,
            vec![
                own(0, Some(3), None),
                own(1, None, Some(level(1, NumFmt::LowerRoman, "(%2)"))),
            ],
        ),
        num(
            3,
            1,
            vec![own(0, Some(7), Some(level(0, NumFmt::Decimal, "%1!")))],
        ),
    ]);
    assert_eq!(
        show(&defs, &[(2, 0), (2, 1), (2, 0), (3, 0), (3, 1)]),
        ["C.", "(i)", "D.", "7!", "(i)"]
    );
    assert_eq!(defs.level_place(1, 1), Some(LevelPlace::Num(1)));
}

/// No such style, a style without a list, a style whose list refers to it
/// again: no levels, as before. A definition's own levels, which Word never
/// writes beside a link, count only while the link leads nowhere.
#[test]
fn a_link_that_leads_nowhere_shows_nothing() {
    let mut defs = defs();
    defs.abstract_nums.extend([
        refers_to(4, "Gone"),
        refers_to(5, "Round"),
        refers_to(6, "NoSuchNum"),
    ]);
    defs.num_instances
        .extend([num(4, 4, vec![]), num(5, 5, vec![]), num(6, 6, vec![])]);
    defs.style_nums
        .extend([("Round".to_string(), 5), ("NoSuchNum".to_string(), 99)]);
    assert_eq!(show(&defs, &[(4, 0), (5, 0), (6, 1)]), ["-", "-", "-"]);

    for id in [1, 4] {
        let definition = defs.abstract_nums.get_mut(&id).expect("a definition");
        definition.levels = vec![level(0, NumFmt::Decimal, "own %1")];
    }
    assert_eq!(show(&defs, &[(2, 0), (4, 0)]), ["A.", "own 1"]);
}

/// Restarting and moving a list writes into its own num; the bullet button
/// takes no list style's definition, however stock its levels are.
#[test]
fn an_edit_of_the_list_leaves_the_style_alone() {
    let before = defs();
    let mut defs = before.clone();
    let restarted = defs.restart_list(2, 0).expect("a list");
    assert_eq!(
        show(&defs, &[(2, 0), (2, 0), (restarted, 0), (restarted, 1)]),
        ["A.", "B.", "A.", "A.1"]
    );
    assert!(defs.shift_list_indent(3, 0, 1));
    let start = |num| defs.level_for(num, 0).expect("a level").indent.start_twips;
    assert_eq!((start(1), start(2)), (0, 0));
    assert!(start(3) > 0);
    assert_eq!(defs.abstract_nums, before.abstract_nums);

    let mut defs = before;
    let bullets = defs.start_new_list(ListSynthesisKind::Bullet);
    let stock = defs.num_instances[&bullets].abstract_num_id;
    let definition = defs.abstract_nums.get_mut(&stock).expect("a definition");
    definition.style_link = Some("Dots".into());
    let next = defs.start_new_list(ListSynthesisKind::Bullet);
    assert_ne!(defs.num_instances[&next].abstract_num_id, stock);
}

/// Without a list style to refer to, a definition says the same by itself.
#[test]
fn a_definition_on_its_own_shows_the_same() {
    let mut defs = defs();
    let start = LvlOverride {
        ilvl: 0,
        start_override: Some(3),
        ..LvlOverride::default()
    };
    defs.num_instances.extend([num(1, 0, vec![start])]);
    let items = [(2, 0), (2, 1), (3, 0)];
    let shown = show(&defs, &items);
    assert_eq!(shown, ["C.", "C.1", "D."]);
    let standalone = defs.standalone(&defs.abstract_nums[&1]);
    assert_eq!(standalone.num_style_link, None);
    defs.abstract_nums = [(1, standalone)].into();
    defs.style_nums.clear();
    assert_eq!(show(&defs, &items), shown);
}
