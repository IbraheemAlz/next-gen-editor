//! Issue #1061 — how the text of a cell runs: what a cell and its table style
//! say, the edit, and the clipboard.

use super::*;
use crate::table_props::{CellPropsEdit, TablePropsEdit};
use crate::table_style::{TableRegion, TableStyle, TableStylePart};
use crate::{
    Block, BlockPath, DocumentTree, GridRect, Paragraph, Table, TableCell, TableProperties,
    TableRow,
};

fn cell(text: &str, flow: CellTextFlow) -> TableCell {
    let mut cell = TableCell {
        blocks: vec![Block::Paragraph(Paragraph {
            text: text.into(),
            ..Paragraph::default()
        })],
        ..TableCell::default()
    };
    cell.props.text = flow;
    cell
}

fn turned(direction: CellTextDirection) -> CellTextFlow {
    CellTextFlow {
        direction: Some(direction),
        ..CellTextFlow::default()
    }
}

fn doc(cells: Vec<TableCell>, style: Option<&str>) -> DocumentTree {
    DocumentTree {
        blocks: vec![Block::Table(Table {
            grid: vec![2000; cells.len()],
            props: TableProperties {
                table_style_id: style.map(str::to_string),
                ..TableProperties::default()
            },
            rows: vec![TableRow {
                cells,
                ..TableRow::default()
            }]
            .into(),
            ..Table::default()
        })]
        .into(),
        ..DocumentTree::default()
    }
}

fn first_table(d: &DocumentTree) -> &Table {
    d.blocks[0].as_table().expect("a table")
}

#[test]
fn a_token_reads_in_both_spellings_and_is_written_in_words() {
    for way in CellTextDirection::ALL {
        for token in way.tokens() {
            assert_eq!(CellTextDirection::from_token(token), Some(way), "{token}");
        }
        assert_eq!(CellTextDirection::from_token(way.token()), Some(way));
    }
    assert_eq!(CellTextDirection::from_token("sideways"), None);
    assert_eq!(CellTextDirection::BtLr.turn(), Some(TextTurn::Up));
    assert_eq!(CellTextDirection::TbRl.turn(), Some(TextTurn::Down));
    assert_eq!(CellTextDirection::LrTb.turn(), None);
}

/// A cell that says nothing runs like its table style says; one that does
/// says it over the style.
#[test]
fn a_table_style_turns_the_cells_that_say_nothing() {
    let mut d = doc(
        vec![
            cell("a", CellTextFlow::default()),
            cell("b", turned(CellTextDirection::LrTb)),
        ],
        Some("T"),
    );
    let part = TableStylePart {
        text: CellTextFlow {
            no_wrap: Some(true),
            ..turned(CellTextDirection::BtLr)
        },
        ..TableStylePart::default()
    };
    d.table_styles.insert(
        "T".into(),
        TableStyle {
            id: "T".into(),
            parts: [(TableRegion::WholeTable, part)].into(),
            ..TableStyle::default()
        },
    );
    let format = d.table_format(first_table(&d));
    let shown = |c: usize| format.cell(0, c).expect("a cell").text;
    assert_eq!(shown(0).turn(), Some(TextTurn::Up));
    assert_eq!(shown(1).turn(), None, "its own direction wins");
    assert!(shown(1).keeps_its_lines(), "the rest is the style's");
    /* The other way round: only what the style does not say is said. */
    let turn = |col: u32, way| {
        let cells = CellPropsEdit {
            rect: GridRect {
                top: 0,
                left: col,
                bottom: 0,
                right: col,
            },
            text_direction: Some(way),
            ..CellPropsEdit::default()
        };
        let edit = TablePropsEdit {
            cells: Some(cells),
            ..TablePropsEdit::default()
        };
        let d = d.try_edit_table_props(&BlockPath::top(0), &edit);
        let d = d.expect("an edit");
        first_table(&d).rows[0].cells[col as usize]
            .props
            .text
            .direction
    };
    let upright = CellTextDirection::LrTb;
    assert_eq!(turn(0, upright), Some(upright));
    assert_eq!(turn(1, CellTextDirection::BtLr), None);
}

/// The edit states a direction only where the cell runs another way; one that
/// changes nothing is none.
#[test]
fn turning_the_text_is_one_edit_and_none_when_it_runs_so_already() {
    let d = doc(
        vec![
            cell("a", CellTextFlow::default()),
            cell("b", CellTextFlow::default()),
        ],
        None,
    );
    let turn = |d: &DocumentTree, way| {
        d.try_edit_table_props(
            &BlockPath::top(0),
            &TablePropsEdit {
                cells: Some(CellPropsEdit {
                    rect: GridRect {
                        top: 0,
                        left: 0,
                        bottom: 0,
                        right: 0,
                    },
                    text_direction: Some(way),
                    ..CellPropsEdit::default()
                }),
                ..TablePropsEdit::default()
            },
        )
    };
    assert!(turn(&d, CellTextDirection::LrTb).is_none(), "as it is");
    let up = turn(&d, CellTextDirection::BtLr).expect("an edit");
    let said = |d: &DocumentTree, c: usize| first_table(d).rows[0].cells[c].props.text.direction;
    assert_eq!(said(&up, 0), Some(CellTextDirection::BtLr));
    assert_eq!(said(&up, 1), None, "the cell beside it is left alone");
    assert!(turn(&up, CellTextDirection::BtLr).is_none());
    let back = turn(&up, CellTextDirection::LrTb).expect("an edit");
    assert_eq!(said(&back, 0), None, "turned back, it says nothing");
    let format = up.table_format(first_table(&up));
    let shared = |right| {
        let rect = GridRect {
            top: 0,
            left: 0,
            bottom: 0,
            right,
        };
        first_table(&up).shared_props(&format, rect).text_turn
    };
    assert_eq!(shared(0), Some(Some(TextTurn::Up)));
    assert_eq!(shared(1), None, "the two do not agree");
}

#[test]
fn a_copied_cell_keeps_how_its_text_runs() {
    let all = CellTextFlow {
        direction: Some(CellTextDirection::TbRl),
        no_wrap: Some(true),
        fit: Some(false),
    };
    assert_eq!(CellTextFlow::from_words(&all.to_words()), all);
    assert_eq!(all.to_words(), "tbRl nowrap nofit");
    let css = |css: &str| {
        CellTextFlow::from_css(
            |name| crate::html_css::value_of(css, name).map(str::to_string),
            false,
        )
    };
    let mut out = String::new();
    turned(CellTextDirection::BtLr).push_css(&mut out);
    assert_eq!(css(&out).turn(), Some(TextTurn::Up), "{out}");
    out.clear();
    turned(CellTextDirection::TbRl).push_css(&mut out);
    assert_eq!(css(&out).turn(), Some(TextTurn::Down), "{out}");
    /* As Word and a page of the web say it. */
    assert_eq!(
        css("layout-flow:vertical;mso-rotate:90").turn(),
        Some(TextTurn::Up)
    );
    assert_eq!(css("writing-mode:tb-rl").turn(), Some(TextTurn::Down));
    assert!(css("white-space:nowrap").keeps_its_lines());
    assert!(css("writing-mode:horizontal-tb").is_silent());
}
