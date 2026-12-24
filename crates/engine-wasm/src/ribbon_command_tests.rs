//! Issue #863 — what the ribbon sends and shows, through the real dispatcher:
//! `SetParagraphIndent` for one side; the list kind, line spacing and indents
//! the selection shares. `fuzz-native`.

use super::*;
use bridge::LogicalRange;

fn engine(paragraphs: &[&str]) -> Engine {
    let doc = DocumentTree::from_paragraphs(paragraphs.iter().map(|t| (*t).to_owned()));
    let mut e = crate::tests::test_engine_with_doc(doc);
    caret(&mut e, 0, 0);
    e
}

fn caret(e: &mut Engine, block: u32, offset: u32) {
    let at = BridgeLogicalPos {
        path: engine_to_bridge_path(EngineBlockPath::top(block)),
        offset,
    };
    e.apply_sync(Command::SetSelection {
        range: LogicalRange {
            start: at.clone(),
            end: at.clone(),
        },
        caret: at,
    });
}

/// Select from the start of paragraph `from` to the start of `to`, and what
/// the ribbon learns with it.
fn select(e: &mut Engine, from: u32, to: u32) -> Shown {
    let at = |block| BridgeLogicalPos {
        path: engine_to_bridge_path(EngineBlockPath::top(block)),
        offset: 0,
    };
    let evt = e.apply_sync(Command::SetSelection {
        range: LogicalRange {
            start: at(from),
            end: at(to),
        },
        caret: at(to),
    });
    let Event::SelectionChanged {
        list_kind,
        paragraph_spacing,
        ..
    } = evt
    else {
        panic!("{evt:?}")
    };
    Shown {
        list: list_kind,
        line: paragraph_spacing.line,
        indents: (paragraph_spacing.start_pt, paragraph_spacing.end_pt),
    }
}

struct Shown {
    list: Option<bridge::ListKind>,
    line: Option<f32>,
    indents: (Option<f32>, Option<f32>),
}

fn format(e: &mut Engine, block: u32, op: bridge::SelectionFormat) {
    select(e, block, block);
    e.apply_sync(Command::FormatSelection { op });
}

#[test]
fn the_selection_says_its_list_and_its_line_spacing() {
    use bridge::{ListKind, SelectionFormat as F};
    let mut e = engine(&["one", "two", "three"]);
    let plain = select(&mut e, 0, 2);
    assert_eq!((plain.list, plain.line), (None, Some(1.0)));
    format(&mut e, 0, F::BulletList);
    format(&mut e, 0, F::SpacingOneAndHalf);
    let one = select(&mut e, 0, 0);
    assert_eq!((one.list, one.line), (Some(ListKind::Bullet), Some(1.5)));
    let mixed = select(&mut e, 0, 1);
    assert_eq!((mixed.list, mixed.line), (None, None));
    format(&mut e, 1, F::NumberedList);
    assert_eq!(select(&mut e, 1, 1).list, Some(ListKind::Number));
    assert_eq!(select(&mut e, 0, 1).list, None);
}

/// One side of the indent changes in every selected paragraph, the others stay
/// what each of them has.
#[test]
fn an_indent_box_changes_its_own_side_only() {
    let mut e = engine(&["one", "two"]);
    let set = |e: &mut Engine, from: u32, to: u32, sides: [Option<f32>; 3]| {
        select(e, from, to);
        let sel = e.selection.clone().unwrap();
        e.apply_sync(Command::SetParagraphIndent {
            range: LogicalRange {
                start: sel.anchor,
                end: sel.caret,
            },
            start_pt: sides[0],
            end_pt: sides[1],
            first_line_pt: sides[2],
        })
    };
    set(&mut e, 0, 0, [Some(18.0), None, Some(-18.0)]);
    set(&mut e, 1, 1, [Some(36.0), Some(9.0), None]);
    assert_eq!(select(&mut e, 0, 1).indents, (None, None));

    set(&mut e, 0, 1, [Some(54.0), None, None]);
    let indent = |e: &Engine, i: u32| {
        let doc = e.undo.current();
        let p = doc.paragraph_at_path(&EngineBlockPath::top(i)).unwrap();
        let i = p.shown_indent();
        [
            i.start_twips,
            i.end_twips,
            i.first_line_twips - i.hanging_twips,
        ]
    };
    assert_eq!(indent(&e, 0), [1080, 0, -360]);
    assert_eq!(indent(&e, 1), [1080, 180, 0]);
    assert_eq!(select(&mut e, 0, 1).indents, (Some(54.0), None));

    let before = e.undo.revision();
    set(&mut e, 0, 1, [Some(54.0), None, None]);
    set(&mut e, 0, 1, [None, None, None]);
    assert_eq!(e.undo.revision(), before, "nothing new is no undo step");
}
