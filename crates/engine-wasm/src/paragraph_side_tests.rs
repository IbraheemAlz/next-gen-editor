//! Issue #1200 — "Align left" and "Align right" are sides of the page: in a
//! selection that holds Arabic and English, each paragraph's own direction
//! decides what it gets, and the buttons learn at which side all of them
//! stand.

use super::*;
use crate::review_record_tests::open;
use crate::story_tab_tests::apply;
use bridge::{Alignment as Side, LogicalRange};
use engine::{Alignment, PathStep, TextDirection};
use format_docx::test_fixtures::docx_with_styles;

const ARABIC: &str = "\u{0641}\u{0642}\u{0631}\u{0629}";

/// `Kasim` reads from right to left.
const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
     <w:name w:val=\"Normal\"/></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Kasim\"><w:name w:val=\"Kasim\"/>\
     <w:basedOn w:val=\"Normal\"/><w:pPr><w:bidi/></w:pPr></w:style>";

fn p(ppr: &str, text: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn engine(body: &str) -> Engine {
    open(&docx_with_styles(body, STYLES))
}

fn at(path: EngineBlockPath, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: engine_to_bridge_path(path),
        offset,
    }
}

/// Select from one place to another, and what the buttons learn with it.
fn select(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) -> Option<Side> {
    let range = LogicalRange {
        start: from,
        end: to.clone(),
    };
    shown(&apply(e, Command::SetSelection { range, caret: to }))
}

fn shown(evt: &Event) -> Option<Side> {
    let Event::SelectionChanged {
        paragraph_spacing, ..
    } = evt
    else {
        panic!("{evt:?}")
    };
    paragraph_spacing.align
}

fn align(e: &mut Engine, side: Side) -> Option<Side> {
    let command = Command::SetParagraphAlign {
        range: None,
        align: side,
    };
    shown(&apply(e, command))
}

fn alignments(e: &Engine) -> Vec<Option<Alignment>> {
    let blocks = &e.undo.current().blocks;
    let own = |b: &engine::Block| match b {
        engine::Block::Paragraph(p) => p.direct_overrides.alignment,
        engine::Block::Table(_) => None,
    };
    blocks.iter().map(own).collect()
}

#[test]
fn one_click_puts_arabic_and_english_on_the_same_side() {
    use Alignment::{End, Start};
    let mut e = engine(&(p("", "English") + &p("<w:bidi/>", ARABIC) + &p("", "more English")));
    let all = |e: &mut Engine| {
        let end = at(EngineBlockPath::top(2), 3);
        select(e, at(EngineBlockPath::top(0), 0), end)
    };
    assert_eq!(all(&mut e), None, "they stand at both sides: no button on");

    assert_eq!(align(&mut e, Side::Right), Some(Side::Right));
    assert_eq!(
        alignments(&e),
        [Some(End), None, Some(End)],
        "the Arabic one stood there already"
    );
    let steps = e.undo.depth();
    align(&mut e, Side::Right);
    assert_eq!(e.undo.depth(), steps, "nothing left to do");

    assert_eq!(align(&mut e, Side::Left), Some(Side::Left));
    assert_eq!(alignments(&e), [Some(Start), Some(End), Some(Start)]);
    assert_eq!(e.undo.depth(), steps + 1);

    for side in [Side::Center, Side::Justify] {
        assert_eq!(align(&mut e, side), Some(side));
    }
}

/// The direction a paragraph lays out in decides: its style's, its table
/// style's, not only its own mark.
#[test]
fn the_direction_may_come_from_the_style() {
    let mut e = engine(&(p("", "English") + &p(r#"<w:pStyle w:val="Kasim"/>"#, ARABIC)));
    let first = at(EngineBlockPath::top(0), 0);
    assert_eq!(
        select(&mut e, first.clone(), first.clone()),
        Some(Side::Left)
    );
    let styled = at(EngineBlockPath::top(1), 0);
    assert_eq!(
        select(&mut e, styled.clone(), styled.clone()),
        Some(Side::Right)
    );
    assert_eq!(select(&mut e, first, at(EngineBlockPath::top(1), 2)), None);
    assert_eq!(align(&mut e, Side::Left), Some(Side::Left));
    assert_eq!(alignments(&e), [None, Some(Alignment::End)]);
}

/// Cells hold both directions as often as the body.
#[test]
fn a_cell_selection_goes_to_one_side_too() {
    let cell = |inner: String| format!("<w:tc><w:tcPr/>{inner}</w:tc>");
    let table = format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>",
        cell(p("", "English")),
        cell(p("<w:bidi/>", ARABIC))
    );
    let mut e = engine(&(table + &p("", "after")));
    let inside = |col| {
        let mut path = EngineBlockPath::top(0);
        path.steps.push(PathStep::Cell { row: 0, col });
        path.steps.push(PathStep::Block(0));
        path
    };
    assert_eq!(select(&mut e, at(inside(0), 0), at(inside(1), 1)), None);
    assert_eq!(align(&mut e, Side::Right), Some(Side::Right));
    let own = |e: &Engine, col| {
        let para = e.undo.current().paragraph_at_path(&inside(col)).unwrap();
        para.direct_overrides.alignment
    };
    assert_eq!((own(&e, 0), own(&e, 1)), (Some(Alignment::End), None));

    /* The table's own alignment patch takes a side as well. */
    let cells = bridge::TableCellsPatch {
        to_col: 1,
        horizontal: Some(Side::Left),
        ..Default::default()
    };
    let command = Command::SetTableProperties {
        table_path: engine_to_bridge_path(EngineBlockPath::top(0)),
        patch: bridge::TablePropertiesPatch {
            cells: Some(cells),
            ..Default::default()
        },
    };
    apply(&mut e, command);
    assert_eq!(
        (own(&e, 0), own(&e, 1)),
        (Some(Alignment::Start), Some(Alignment::End))
    );
}

/// A style is aligned to a side by the direction it says itself.
#[test]
fn a_style_is_aligned_by_its_own_direction() {
    let mut e = engine(&p(r#"<w:pStyle w:val="Kasim"/>"#, ARABIC));
    let modify = |e: &mut Engine, direction| {
        let properties = bridge::BridgeStyleProperties {
            para_props: Some(bridge::BridgeParaPropertiesPatch {
                alignment: Some(Side::Left),
                direction,
                ..Default::default()
            }),
            ..Default::default()
        };
        let style_id = "Kasim".into();
        let command = Command::ModifyStyle {
            style_id,
            properties,
        };
        apply(e, command);
        let para = &e.undo.current().styles["Kasim"].para;
        (para.alignment, para.direction)
    };
    assert_eq!(
        modify(&mut e, None),
        (Some(Alignment::End), Some(TextDirection::Rtl))
    );
    assert_eq!(
        modify(&mut e, Some(Direction::Ltr)),
        (Some(Alignment::Start), Some(TextDirection::Ltr))
    );
}
