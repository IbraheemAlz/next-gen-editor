//! Issue #815 — `SetParagraphSpacing`: the body, a cell rectangle and a
//! header story; what the selection reads back (blank for a mixed one); no
//! undo step for a no-op; the style edit twin.

use super::story_tab_tests::{apply, engine_with};
use super::*;

fn set(range: BridgeLogicalRange, before_pt: Option<f32>, after_pt: Option<f32>) -> Command {
    Command::SetParagraphSpacing {
        range: Some(range),
        before_pt,
        after_pt,
    }
}

fn blocks(from: u32, to: u32) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(from, 0),
        end: bpos_top(to, 1),
    }
}

/// `(before, after)` of the reply.
fn shown(evt: &Event) -> (Option<f32>, Option<f32>) {
    let Event::SelectionChanged {
        paragraph_spacing: s,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    (s.before_pt, s.after_pt)
}

fn select(e: &mut Engine, range: BridgeLogicalRange) -> Event {
    let caret = range.end.clone();
    apply(e, Command::SetSelection { range, caret })
}

/// The origin y of the first page's blocks, in pt.
fn tops(e: &Engine) -> Vec<f32> {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    pages[0].blocks.iter().map(|b| b.origin().y).collect()
}

#[test]
fn the_body_range_takes_the_gaps_and_reads_them_back() {
    let _strict = StrictLayoutNotes::on();
    let mut e = engine_with(DocumentTree::from_paragraphs(
        ["one", "two", "three"].map(String::from),
    ));
    let flat = tops(&e);
    let line = flat[1] - flat[0];
    let evt = select(&mut e, blocks(0, 1));
    assert_eq!(shown(&evt), (Some(0.0), Some(0.0)));
    let evt = apply(&mut e, set(blocks(0, 1), Some(12.0), Some(6.0)));
    assert_eq!(shown(&evt), (Some(12.0), Some(6.0)));
    /* 12 | one | max(6, 12) | two | 6 | three — warm, with no cache
    cleared, as cold. */
    let want = [12.0, 24.0 + line, 30.0 + 2.0 * line];
    for (got, want) in tops(&e).iter().zip(want) {
        assert!((got - want).abs() < 0.01, "{got} vs {want}");
    }
    let warm = tops(&e);
    e.layout_cache.borrow_mut().clear();
    assert_eq!(tops(&e), warm);
    /* The third paragraph differs: blank on both sides; one side set alone
    leaves the other as it was, paragraph by paragraph. */
    let evt = select(&mut e, blocks(0, 2));
    assert_eq!(shown(&evt), (None, None));
    let evt = apply(&mut e, set(blocks(0, 2), None, Some(10.0)));
    assert_eq!(shown(&evt), (None, Some(10.0)));
    let evt = apply(&mut e, Command::Undo);
    assert_eq!(shown(&evt), (None, None));
}

#[test]
fn a_no_op_takes_no_undo_step() {
    let mut e = engine_with(DocumentTree::from_text("one"));
    apply(&mut e, set(blocks(0, 0), Some(6.0), None));
    let step = e.undo.current_step();
    for cmd in [
        set(blocks(0, 0), Some(6.0), None),
        set(blocks(0, 0), Some(6.0), Some(0.0)),
        set(blocks(0, 0), None, None),
    ] {
        let evt = apply(&mut e, cmd);
        assert_eq!(shown(&evt), (Some(6.0), Some(0.0)));
        assert_eq!(e.undo.current_step(), step);
    }
}

/// A cell rectangle: exactly its cells, every paragraph of each.
#[test]
fn a_cell_rectangle_takes_the_gaps() {
    let mut e = engine_with(DocumentTree::from_text("intro"));
    apply(
        &mut e,
        Command::InsertTable {
            at: BridgeBlockPath::top(1),
            rows: 2,
            cols: 2,
        },
    );
    let cell = |row, col| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    };
    let column = BridgeLogicalRange {
        start: cell(0, 1),
        end: cell(1, 1),
    };
    select(&mut e, column.clone());
    let evt = apply(&mut e, set(column, None, Some(8.0)));
    assert_eq!(shown(&evt), (Some(0.0), Some(8.0)));
    let after = |row, col| {
        let paths = [bridge_to_engine_path(cell(row, col).path)];
        let doc = e.undo.current();
        let shown = doc.paragraph_settings(&paths).next();
        shown.expect("cell").gaps.after_twips
    };
    assert_eq!(
        [after(0, 0), after(0, 1), after(1, 0), after(1, 1)],
        [0, 160, 0, 160]
    );
}

/// The header story: set, read back, no step for a no-op.
#[test]
fn a_header_paragraph_takes_the_gaps() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    let at = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(0, 0),
    };
    let evt = apply(&mut e, set(at.clone(), Some(24.0), None));
    assert_eq!(shown(&evt), (Some(24.0), Some(0.0)));
    let step = e.undo.current_step();
    apply(&mut e, set(at, Some(24.0), None));
    assert_eq!(e.undo.current_step(), step);
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let band = pages[0].header.as_ref().expect("header");
    assert!((band.blocks[0].origin().y - 24.0).abs() < 0.01);
}

/// `ModifyStyle`: the style's gaps, zero included; an automatic gap of the
/// style goes off with the number.
#[test]
fn a_style_edit_sets_the_gaps() {
    let mut doc = DocumentTree::from_text("one");
    doc.style_defaults.set_space_after(160);
    doc.styles.insert(
        "Web".into(),
        engine::ParagraphStyle {
            id: "Web".into(),
            para: engine::ParaProperties {
                auto_spacing: engine::AutoSpacing {
                    before: Some(true),
                    after: None,
                },
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut e = engine_with(doc);
    let evt = apply(
        &mut e,
        Command::ApplyStyle {
            range: Some(blocks(0, 0)),
            style_id: Some("Web".into()),
        },
    );
    assert_eq!(shown(&evt), (Some(14.0), Some(8.0)));
    let evt = apply(
        &mut e,
        Command::ModifyStyle {
            style_id: "Web".into(),
            properties: BridgeStyleProperties {
                para_props: Some(bridge::BridgeParaPropertiesPatch {
                    space_before_pt: Some(18.0),
                    space_after_pt: Some(0.0),
                    ..Default::default()
                }),
                ..Default::default()
            },
        },
    );
    assert_eq!(shown(&evt), (Some(18.0), Some(0.0)));
    let para = &e.undo.current().styles["Web"].para;
    assert_eq!(para.auto_spacing.before, Some(false));
    assert_eq!(para.auto_spacing.after, None, "nothing to switch off");
    assert!(para.spacing_zero.after);
}
