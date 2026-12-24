//! Issue #863 — an indent command that names one side: the others stay the
//! paragraph's own, its style's or its list level's.

use crate::numbering::ListSynthesisKind;
use crate::{BlockPath, DocumentTree, Indent, IndentPatch, LogicalPos, ParagraphStyle};

fn pos(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn shown(d: &DocumentTree, block: u32) -> [i32; 3] {
    let p = d.paragraph_at_path(&BlockPath::top(block)).unwrap();
    let i: Indent = p.shown_indent();
    [
        i.start_twips,
        i.end_twips,
        i.first_line_twips - i.hanging_twips,
    ]
}

const START: IndentPatch = IndentPatch {
    start_pt: Some(72.0),
    end_pt: None,
    first_line_pt: None,
};

#[test]
fn a_side_that_is_not_named_stays_the_styles() {
    let mut d = DocumentTree::from_paragraphs(["one".into(), "two".into()]);
    let mut style = ParagraphStyle::default();
    style.para.indent.set_end(400);
    style.para.indent.set_first_line(300);
    d.styles.insert("Quote".into(), style);
    let d = d.set_paragraph_style(pos(0), pos(0), Some("Quote".into()));
    assert_eq!(shown(&d, 0), [0, 400, 300]);

    let d = d.try_set_paragraph_indent(pos(0), pos(1), START).unwrap();
    assert_eq!(shown(&d, 0), [1440, 400, 300]);
    assert_eq!(shown(&d, 1), [1440, 0, 0]);
    let own = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert!(!own.direct_overrides.indent.names_end());

    /* A zero over the style's value is said, and holds. */
    let end = IndentPatch {
        end_pt: Some(0.0),
        ..IndentPatch::default()
    };
    let d = d.try_set_paragraph_indent(pos(0), pos(1), end).unwrap();
    assert_eq!(shown(&d, 0), [1440, 0, 300]);
    assert!(d.try_set_paragraph_indent(pos(0), pos(1), end).is_none());
    let nothing = IndentPatch::default();
    assert!(
        d.try_set_paragraph_indent(pos(0), pos(1), nothing)
            .is_none()
    );
}

#[test]
fn a_list_item_keeps_its_hanging_number() {
    let d = DocumentTree::from_paragraphs(["one".into()]).toggle_list_on_range(
        pos(0),
        pos(0),
        ListSynthesisKind::Number,
    );
    let [_, end, hanging] = shown(&d, 0);
    assert!(hanging < 0);
    let d = d.try_set_paragraph_indent(pos(0), pos(0), START).unwrap();
    assert_eq!(shown(&d, 0), [1440, end, hanging]);
}
