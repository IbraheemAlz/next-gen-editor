//! Issue #1478 — the Bullets or the Numbering button below the first level of a
//! list changes that level of that list: no item goes anywhere else, and one
//! level out is the list as it was.

use crate::numbering::ListSynthesisKind::{Bullet, Number};
use crate::numbering::{ListSynthesisKind, LvlDef, NumFmt};
use crate::{
    BlockPath, DocumentTree, ListFormat, ListItem, ListMarker, ListReach, LogicalPos, NumPr,
};

fn top(at: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(at), 0)
}

/// One paragraph for each level: a list of `kind`, `|` for text.
fn list(kind: ListSynthesisKind, levels: &[u8]) -> DocumentTree {
    let doc = DocumentTree::from_paragraphs(levels.iter().map(|l| format!("on {l}")));
    let last = levels.len() as u32 - 1;
    let doc = doc.toggle_list_on_range(top(0), top(last), kind);
    levels.iter().enumerate().fold(doc, |doc, (at, level)| {
        let at = top(at as u32);
        doc.change_list_level_on_range(at.clone(), at, *level as i8)
    })
}

/// The button pressed with the paragraphs `range` in the selection, or with a
/// bare caret in one: `None` where it makes a list instead.
fn pressed(
    d: &DocumentTree,
    range: std::ops::RangeInclusive<u32>,
    kind: ListSynthesisKind,
) -> Option<DocumentTree> {
    let reach = match range.start() == range.end() {
        true => ListReach::List,
        false => ListReach::Items,
    };
    let paths: Vec<BlockPath> = range.map(BlockPath::top).collect();
    let format = ListFormat::Marker(d.button_marker(&paths, kind));
    let changes = d.list_button_changes_list(&paths, kind);
    changes.then(|| {
        d.try_set_list_format(&paths, &format, reach)
            .expect("a change")
    })
}

fn markers(d: &DocumentTree) -> String {
    let shown = d.blocks.iter().map(|b| {
        let p = b.as_paragraph().expect("a paragraph");
        p.resolved_marker.clone().unwrap_or_else(|| "|".into())
    });
    shown.collect::<Vec<_>>().join(" ")
}

fn item(d: &DocumentTree, at: usize) -> ListItem {
    let p = d.blocks[at].as_paragraph().expect("a paragraph");
    p.list_item.expect("a list item")
}

fn levels(d: &DocumentTree, at: usize) -> Vec<LvlDef> {
    let num = item(d, at).num_id;
    (0..9)
        .map(|l| d.numbering.level_for(num, l).expect("a level").clone())
        .collect()
}

#[test]
fn only_the_level_of_the_caret_changes() {
    let d = list(Bullet, &[0, 1, 1, 0, 1]);
    assert_eq!(markers(&d), "• ◦ ◦ • ◦");
    let numbered = pressed(&d, 1..=1, Number).expect("in the list");
    assert_eq!(markers(&numbered), "• 1. 2. • 1.", "each point counts anew");
    let nums: Vec<u32> = (0..5).map(|at| item(&numbered, at).num_id).collect();
    assert!(nums.iter().all(|n| *n == nums[0]), "one list: {nums:?}");
    /* As Word for the web writes it: `decimal`, `%2.`, and the rest as it was. */
    let (was, now) = (levels(&d, 0), levels(&numbered, 0));
    assert_eq!(
        (&now[1].num_fmt, now[1].lvl_text.as_str()),
        (&NumFmt::Decimal, "%2.")
    );
    assert_eq!(now[1].indent, was[1].indent);
    let others = |l: &[LvlDef]| [&l[..1], &l[2..]].concat();
    assert_eq!(others(&now), others(&was));
    /* One level out it is the point above again, and in again. */
    let out = numbered.change_list_level_on_range(top(2), top(2), -1);
    assert_eq!(markers(&out), "• 1. • • 1.");
    assert_eq!(
        markers(&out.change_list_level_on_range(top(2), top(2), 1)),
        markers(&numbered)
    );
    /* And back. */
    let back = pressed(&numbered, 4..=4, Bullet).expect("in the list");
    assert_eq!(markers(&back), "• • • • •");
}

#[test]
fn numbers_go_on_around_bullets() {
    let d = list(Number, &[0, 1, 1, 0, 2, 0]);
    assert_eq!(markers(&d), "1. a. b. 2. i. 3.");
    let dotted = pressed(&d, 1..=1, Bullet).expect("in the list");
    assert_eq!(markers(&dotted), "1. • • 2. i. 3.");
    let out = dotted.change_list_level_on_range(top(2), top(2), -1);
    assert_eq!(markers(&out), "1. • 2. 3. i. 4.");
}

/// Bullets share one definition (#803), and counts belong to it: the first
/// number of one list is no next number of another.
#[test]
fn another_list_stays_as_it_is_and_counts_for_itself() {
    let two = |kind| {
        let d = list(kind, &[0, 1, 0, 0, 1]);
        let d = d.clear_list_item_on_range(top(2), top(2));
        let d = d.clear_list_item_on_range(top(3), top(4));
        let d = d.toggle_list_on_range(top(3), top(4), kind);
        /* The second begins on the second level. */
        d.change_list_level_on_range(top(3), top(4), 1)
    };
    let d = two(Bullet);
    assert_eq!(markers(&d), "• ◦ | ◦ ◦");
    let first = pressed(&d, 1..=1, Number).expect("in the list");
    assert_eq!(markers(&first), "• 1. | ◦ ◦");
    let both = pressed(&first, 3..=3, Number).expect("in the list");
    assert_eq!(markers(&both), "• 1. | 1. 2.");
    assert_eq!(item(&both, 0), item(&first, 0));
    /* The menu beside the button makes numbers of bullets by the same rule. */
    let format = ListFormat::Marker(ListMarker::number(NumFmt::Decimal, ")"));
    let one = |d: &DocumentTree, at| {
        let paths = [BlockPath::top(at)];
        let changed = d.try_set_list_format(&paths, &format, ListReach::List);
        changed.expect("a change")
    };
    let d = d.change_list_level_on_range(top(3), top(4), -1);
    assert_eq!(markers(&one(&one(&d, 0), 3)), "1) ◦ | 1) 2)");
}

/// As from the menu: a selection takes its items out, with the levels of their
/// list, and its outermost level gets the button's marker.
#[test]
fn a_selection_changes_its_items_alone() {
    let d = list(Bullet, &[0, 1, 1, 0, 1, 2]);
    let some = pressed(&d, 1..=2, Number).expect("in the list");
    assert_eq!(markers(&some), "• 1. 2. • ◦ ▪");
    let out = some.change_list_level_on_range(top(2), top(2), -1);
    assert_eq!(markers(&out), "• 1. • • ◦ ▪");
    let deeper = pressed(&d, 4..=5, Number).expect("in the list");
    assert_eq!(markers(&deeper), "• ◦ ◦ • 1. i.");
}

#[test]
fn elsewhere_the_button_makes_a_list() {
    let nested = list(Bullet, &[0, 1, 0]);
    assert!(pressed(&nested, 0..=0, Number).is_none(), "the first level");
    assert!(
        pressed(&nested, 0..=1, Number).is_none(),
        "it is among them"
    );
    let text = list(Bullet, &[1, 1]).clear_list_item_on_range(top(1), top(1));
    assert!(pressed(&text, 1..=1, Number).is_none(), "no list");
    assert!(pressed(&text, 0..=1, Number).is_none(), "text among them");
    let mut gone = nested.clone();
    gone.numbering_mut().num_instances.clear();
    assert!(
        pressed(&gone, 1..=1, Number).is_none(),
        "nothing defines it"
    );
}

/// An item behind one of a numbered list goes on with that one (#689).
#[test]
fn behind_an_item_of_another_list_it_goes_on_with_that() {
    let d = list(Bullet, &[0, 1, 1]);
    let own = d.clear_list_item_on_range(top(1), top(1));
    let own = own.toggle_list_on_range(top(1), top(1), Number);
    let own = own.change_list_level_on_range(top(1), top(1), 1);
    assert_eq!(markers(&own), "• a. ◦");
    assert!(pressed(&own, 2..=2, Number).is_none());
    let on = own.toggle_list_on_range(top(2), top(2), Number);
    assert_eq!(markers(&on), "• a. b.");
}

/// One heading that gets a bullet takes no other along.
#[test]
fn the_levels_of_styles_are_left_alone() {
    let mut d = list(Number, &[0, 1, 1]);
    let num = item(&d, 0).num_id;
    let style = d.styles.entry("Sub".into()).or_default();
    style.para.list_item = Some(NumPr {
        num_id: Some(num),
        ilvl: Some(1),
    });
    for level in d.numbering_mut().levels_mut().filter(|l| l.ilvl == 1) {
        level.style = Some("Sub".into());
    }
    assert!(pressed(&d, 1..=1, Bullet).is_none());
}
