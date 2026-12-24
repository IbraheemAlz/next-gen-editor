//! Issue #432 — `SetParagraphBorders` stores the paragraph's DIRECT
//! borders (`direct_overrides.borders`), so `ApplyStyle` / `ModifyStyle`
//! keep them, undo / redo and a snapshot carry them, and the shown
//! borders stay the cascade's answer ([`StyleCascade::set_direct_borders`]).

use super::*;
use crate::direct_borders::{is_drawn, removal};

fn stroke(style: BorderStyle, size: u16) -> BorderStroke {
    BorderStroke {
        style,
        size_eighth_pt: size,
        color: Some([0, 0, 0, 255]),
        ..Default::default()
    }
}

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

/// Two paragraphs; `Boxed` draws a single top edge and a `<w:between>`,
/// `Heading` draws nothing (and is what a later restyle applies).
fn doc() -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(["first", "second"].map(String::from));
    let boxed = ParagraphStyle {
        id: "Boxed".into(),
        name: "Boxed".into(),
        para: ParaProperties {
            borders: Some(CellBorders {
                top: Some(stroke(BorderStyle::Single, 4)),
                inside_h: Some(stroke(BorderStyle::Single, 4)),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    d.styles.insert("Boxed".into(), boxed);
    d.styles.insert(
        "Heading".into(),
        ParagraphStyle {
            id: "Heading".into(),
            name: "Heading".into(),
            para: ParaProperties {
                keep_next: Some(true),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    d
}

fn para(d: &DocumentTree, i: u32) -> &Paragraph {
    d.nth_paragraph(i).expect("paragraph")
}

/// A bottom rule 1 pt off the text (what the command gives a new one).
fn bottom(size: u16) -> CellBorders {
    CellBorders {
        bottom: Some(BorderStroke {
            space_pt: Some(1),
            ..stroke(BorderStyle::Double, size)
        }),
        ..Default::default()
    }
}

/// Issue #648 — the border command carries no `w:space`: a new edge gets
/// what Word's dialog writes (1 pt above / below, 4 pt beside), an edge
/// that only changes its look keeps the space it had, written or not.
#[test]
fn a_new_edge_takes_words_space_and_a_restyled_one_keeps_its_own() {
    let wire = |style: BorderStyle, sz: u16| {
        let s = || Some(stroke(style.clone(), sz));
        Some(CellBorders {
            top: s(),
            left: s(),
            bottom: s(),
            right: s(),
            ..Default::default()
        })
    };
    let spaces = |d: &DocumentTree| {
        let b = para(d, 0).props.borders.clone().expect("borders");
        [b.top, b.left, b.bottom, b.right].map(|e| e.expect("edge").space_pt)
    };
    let mut d = doc().set_paragraph_borders(at(0), at(0), wire(BorderStyle::Single, 8));
    assert_eq!(spaces(&d), [Some(1), Some(4), Some(1), Some(4)]);
    if let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) {
        let b = p.direct_overrides.borders.as_mut().expect("direct");
        b.top.as_mut().expect("top").space_pt = Some(12);
        b.left.as_mut().expect("left").space_pt = None;
        recompute_paragraph_props(p, &d.styles, &d.style_defaults);
    }
    let d = d.set_paragraph_borders(at(0), at(0), wire(BorderStyle::Double, 12));
    assert_eq!(spaces(&d), [Some(12), None, Some(1), Some(4)]);
}

#[test]
fn command_borders_are_direct_and_survive_restyles() {
    let d = doc().set_paragraph_borders(at(0), at(1), Some(bottom(12)));
    for i in 0..2 {
        let p = para(&d, i);
        assert_eq!(p.direct_overrides.borders, Some(bottom(12)), "{i}");
        assert_eq!(p.props.borders, Some(bottom(12)), "{i}");
        assert!(p.dirty);
    }
    let restyled = d.set_paragraph_style(at(0), at(0), Some("Heading".into()));
    assert_eq!(para(&restyled, 0).props.keep_next, Some(true));
    assert_eq!(para(&restyled, 0).props.borders, Some(bottom(12)));
    let modified = d.modify_style(
        "Heading",
        Some(ParaProperties {
            alignment: Some(Alignment::Center),
            ..Default::default()
        }),
        None,
        None,
        None,
    );
    assert_eq!(para(&modified, 1).props.borders, Some(bottom(12)));
}

/// Over a style's borders: an edge left as shown inherits (nothing
/// direct), a new edge is direct, a cleared style edge is Word's explicit
/// `none`, and the style's `<w:between>` is not the command's to touch.
#[test]
fn over_a_style_only_what_changed_is_direct() {
    let d = doc().set_paragraph_style(at(0), at(0), Some("Boxed".into()));
    let shown = para(&d, 0).props.borders.clone().expect("style borders");
    let top = shown.top.clone();
    /* The dialog: pre-filled with the shown edges, a bottom added. */
    let with_bottom = d.set_paragraph_borders(
        at(0),
        at(0),
        Some(CellBorders {
            top: top.clone(),
            bottom: bottom(12).bottom,
            ..Default::default()
        }),
    );
    let p = para(&with_bottom, 0);
    assert_eq!(p.direct_overrides.borders, Some(bottom(12)), "top inherits");
    let b = p.props.borders.clone().expect("borders");
    assert_eq!((b.top.clone(), b.bottom.clone()), (top, bottom(12).bottom));
    assert_eq!(b.inside_h, shown.inside_h, "between kept");
    /* Every edge cleared: the style's top is removed explicitly. */
    let cleared = with_bottom.set_paragraph_borders(at(0), at(0), None);
    let p = para(&cleared, 0);
    let direct = p.direct_overrides.borders.clone().expect("removal");
    assert_eq!(direct.top.map(|s| s.style), Some(BorderStyle::None));
    assert_eq!(direct.bottom, None);
    assert_eq!(direct.inside_h, None, "the between is the style's");
    let b = p.props.borders.clone().expect("borders");
    assert_eq!(b.top.map(|s| s.style), Some(BorderStyle::None));
    assert_eq!(b.bottom, None);
    /* Restyled into Heading: nothing of Boxed's left, the removal stays
    harmless (it paints nothing). */
    let restyled = cleared.set_paragraph_style(at(0), at(0), Some("Heading".into()));
    let b = para(&restyled, 0).props.borders.clone().expect("removal");
    assert_eq!(b.top.map(|s| s.style), Some(BorderStyle::None));
    assert_eq!(b.inside_h, None);
}

/// An edge the user did not touch keeps exactly what the paragraph had —
/// `w:space` / `w:shadow` / `w:frame` the wire does not carry included —
/// and its logical `<w:start>` spelling.
#[test]
fn an_untouched_edge_keeps_its_stroke_and_spelling() {
    let mut d = doc();
    let left = BorderStroke {
        space_pt: Some(4),
        shadow: true,
        ..stroke(BorderStyle::Single, 8)
    };
    if let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) {
        p.direct_overrides.borders = Some(CellBorders {
            left: Some(left.clone()),
            ..Default::default()
        });
        p.direct_overrides.border_spelling = BorderSpelling {
            start: true,
            end: false,
        };
        recompute_paragraph_props(p, &d.styles, &d.style_defaults);
    }
    /* The dialog sends the edge as the wire carries it (no space / shadow). */
    let wire_left = stroke(BorderStyle::Single, 8);
    let d = d.set_paragraph_borders(
        at(0),
        at(0),
        Some(CellBorders {
            left: Some(wire_left),
            bottom: bottom(12).bottom,
            ..Default::default()
        }),
    );
    let p = para(&d, 0);
    let direct = p.direct_overrides.borders.clone().expect("direct");
    assert_eq!(direct.left, Some(left));
    assert_eq!(direct.bottom, bottom(12).bottom);
    assert!(p.direct_overrides.border_spelling.start, "still <w:start>");
}

#[test]
fn undo_redo_and_a_snapshot_carry_the_direct_borders() {
    let base = doc();
    let mut undo = UndoStack::new(base.clone(), 10);
    undo.push(base.set_paragraph_borders(at(1), at(1), Some(bottom(12))));
    undo.push(
        undo.current()
            .set_paragraph_style(at(1), at(1), Some("Heading".into())),
    );
    assert_eq!(para(undo.current(), 1).props.borders, Some(bottom(12)));
    assert!(undo.undo());
    assert!(undo.undo());
    assert_eq!(para(undo.current(), 1).props.borders, None);
    assert_eq!(para(undo.current(), 1).direct_overrides.borders, None);
    assert!(undo.redo());
    assert!(undo.redo());
    let p = para(undo.current(), 1);
    assert_eq!(p.direct_overrides.borders, Some(bottom(12)));
    let bytes = snapshot::encode(undo.current()).expect("encode");
    let back: DocumentTree = snapshot::decode(&bytes).expect("decode").payload;
    let q = para(&back, 1);
    assert_eq!(q.direct_overrides.borders, p.direct_overrides.borders);
    assert_eq!(q.props.borders, p.props.borders);
    /* A restyle after the restore still keeps them. */
    let restyled = back.set_paragraph_style(at(1), at(1), Some("Boxed".into()));
    let b = para(&restyled, 1).props.borders.clone().expect("borders");
    assert_eq!(b.bottom, bottom(12).bottom);
    assert_eq!(b.top, Some(stroke(BorderStyle::Single, 4)), "Boxed's top");
}

/// Issue #1375 — "Edit style": the lines of a style follow the rule of a
/// paragraph's own. One like that of the style beneath is left to it, one taken
/// away is said to be none, an edge nobody spoke of stays.
#[test]
fn the_lines_of_a_style_change_like_those_of_a_paragraph() {
    let mut d = doc();
    let note = ParagraphStyle {
        id: "Note".into(),
        name: "Note".into(),
        based_on: Some("Boxed".into()),
        ..Default::default()
    };
    d.styles.insert("Note".into(), note);
    let d = d.set_paragraph_style(at(0), at(0), Some("Note".into()));
    let ask = |d: &DocumentTree, lines: &CellBorders, edges: BorderEdges| {
        let patch = BordersPatch {
            lines: lines.clone(),
            edges,
            ..Default::default()
        };
        let change = StyleChange {
            borders: Some(patch),
            ..Default::default()
        };
        d.try_change_style("Note", change).expect("no refusal")
    };
    let boxed = d.styles["Boxed"].para.borders.clone().expect("lines");
    let all = BorderEdges {
        between: true,
        ..BorderEdges::SIDES
    };
    let shown_already = ask(&d, &boxed, all);
    assert!(shown_already.is_none(), "nothing to write");

    let next = ask(&d, &bottom(12), BorderEdges::SIDES).expect("a change");
    let said = next.styles["Note"].para.borders.clone().expect("lines");
    assert_eq!(said.top, Some(removal()));
    assert_eq!(said.bottom, bottom(12).bottom);
    assert_eq!(said.inside_h, None, "nobody spoke of it");
    assert_eq!(next.styles["Boxed"], d.styles["Boxed"]);
    let look = next.style_paragraph_look("Note").expect("a style");
    assert_eq!(para(&next, 0).props.borders, look.borders);
    let seen = look.borders.expect("lines");
    assert!(!is_drawn(&seen.top) && is_drawn(&seen.bottom));
    assert_eq!(seen.inside_h, boxed.inside_h);

    let back = ask(&next, &boxed, BorderEdges::SIDES).expect("a change");
    let own = &back.styles["Note"].para.borders;
    assert_eq!(*own, None, "the lines beneath show again");
}

/// The sides are those of the page: a line at the start of the text stands at
/// the right in a right-to-left style, and is taken away there.
#[test]
fn the_side_of_a_line_is_the_pages_in_a_right_to_left_style() {
    let mut d = doc();
    let start = stroke(BorderStyle::Single, 8);
    let boxed = d.styles.get_mut("Boxed").expect("the style");
    boxed.para.borders = Some(CellBorders {
        left: Some(start.clone()),
        ..Default::default()
    });
    boxed.para.border_spelling.start = true;
    let mut note = ParagraphStyle {
        id: "Note".into(),
        name: "Note".into(),
        based_on: Some("Boxed".into()),
        ..Default::default()
    };
    note.para.direction = Some(TextDirection::Rtl);
    d.styles.insert("Note".into(), note);
    let lines = |d: &DocumentTree| {
        let look = d.style_paragraph_look("Note").expect("a style");
        look.borders.unwrap_or_default()
    };
    assert_eq!((lines(&d).left, lines(&d).right), (None, Some(start)));
    let right = BorderEdges {
        right: true,
        ..Default::default()
    };
    let change = StyleChange {
        borders: Some(BordersPatch {
            edges: right,
            ..Default::default()
        }),
        ..Default::default()
    };
    let bare = d.try_change_style("Note", change).expect("no refusal");
    let bare = lines(&bare.expect("a change"));
    assert!(!is_drawn(&bare.left) && !is_drawn(&bare.right), "{bare:?}");
}
