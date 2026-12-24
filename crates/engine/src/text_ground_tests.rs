//! What stands behind text and the colour of text that names none (issues
//! #1026 / #1019), against the table measured in Word for the web.

use std::collections::HashMap;

use super::*;
use crate::table_style::TableStylePart;
use crate::{Block, CellProperties, Paragraph, Table, TableCell, TableRow, TableStyle};

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const DARK: [u8; 4] = [0x1F, 0x38, 0x64, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
const PEACH: [u8; 4] = [251, 212, 180, 255];

#[test]
fn every_highlight_has_one_name() {
    for (name, [r, g, b]) in HIGHLIGHT_COLORS {
        assert_eq!(highlight_color(name), Some([r, g, b, 255]));
        assert_eq!(highlight_name([r, g, b, 255]), Some(name));
    }
    assert_eq!(highlight_color("NONE"), Some(NO_COLOR));
    assert_eq!(highlight_color("orange"), None);
    assert_eq!(highlight_name(PEACH), None);
    assert_eq!(highlight_name(NO_COLOR), None, "transparent is not black");
}

#[test]
fn text_is_white_on_the_colours_word_makes_it_white_on() {
    let on = |hex: u32| {
        let [_, r, g, b] = hex.to_be_bytes();
        automatic_text_color(Some([r, g, b, 255]))
    };
    for dark in [0x000000, 0x3B3B3B, 0xC00000, 0x1F3864, 0x800080] {
        assert_eq!(on(dark), WHITE, "{dark:06X}");
    }
    for light in [0x3C3C3C, 0x404040, 0xE00000, 0x008000, 0x4472C4, 0xFFFFFF] {
        assert_eq!(on(light), BLACK, "{light:06X}");
    }
    assert_eq!(automatic_text_color(None), BLACK);
    assert_eq!(automatic_text_color(Some(NO_COLOR)), BLACK);
}

#[test]
fn the_highlight_lies_on_the_shading_and_each_says_none_for_itself() {
    let style = |highlight, bg_color| SpanStyle {
        highlight,
        bg_color,
        ..Default::default()
    };
    let green = [0, 255, 0, 255];
    let both = style(Some(green), Some(YELLOW));
    assert_eq!(
        (both.shading(None), both.fill(None)),
        (Some(green), Some(YELLOW))
    );
    /* A run's "none" over what its style gives. */
    let over = |run: SpanStyle| both.clone().merged_with(run).shading(None);
    assert_eq!(over(style(Some(NO_COLOR), None)), Some(YELLOW));
    assert_eq!(over(style(None, Some(NO_COLOR))), Some(green));
    assert_eq!(over(style(Some(NO_COLOR), Some(NO_COLOR))), None);
}

#[test]
fn the_highlight_tool_writes_a_highlight_when_word_has_the_colour() {
    let with = |color| SpanStyle::default().with_color_behind(color);
    assert_eq!(with(None), SpanStyle::default());
    assert_eq!(
        (with(Some(YELLOW)).highlight, with(Some(YELLOW)).bg_color),
        (Some(YELLOW), None)
    );
    let peach = with(Some(PEACH));
    assert_eq!(
        (peach.highlight, peach.bg_color),
        (Some(NO_COLOR), Some(PEACH))
    );
    let none = with(Some([1, 2, 3, 0]));
    assert_eq!(
        (none.highlight, none.bg_color),
        (Some(NO_COLOR), Some(NO_COLOR))
    );
    /* Yellow, then peach, then nothing: each replaces the one before. */
    let steps = with(Some(YELLOW)).merged_with(peach);
    assert_eq!(steps.shading(None), Some(PEACH));
    assert_eq!(steps.merged_with(none).shading(None), None);
}

fn cell(blocks: Vec<Block>, shading: Option<[u8; 4]>) -> TableCell {
    TableCell {
        blocks,
        props: CellProperties {
            shading,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn table(cells: Vec<TableCell>) -> Table {
    Table {
        rows: vec![TableRow {
            cells,
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    }
}

fn at(steps: &[(u32, Option<(u32, u32)>)]) -> BlockPath {
    BlockPath {
        steps: steps
            .iter()
            .flat_map(|&(block, cell)| {
                std::iter::once(PathStep::Block(block))
                    .chain(cell.map(|(row, col)| PathStep::Cell { row, col }))
            })
            .collect(),
    }
}

#[test]
fn text_stands_on_the_nearest_shading() {
    let plain = || Block::Paragraph(Paragraph::default());
    let mut shaded = Paragraph::default();
    shaded.props.shading = Some(YELLOW);
    let inner = table(vec![
        cell(vec![plain()], None),
        cell(vec![plain()], Some(PEACH)),
    ]);
    let outer = table(vec![
        cell(
            vec![plain(), Block::Paragraph(shaded), Block::Table(inner)],
            Some(DARK),
        ),
        cell(vec![plain()], None),
    ]);
    let doc = DocumentTree::from_blocks(vec![Block::Table(outer), plain()]);
    let ground = |steps: &[(u32, Option<(u32, u32)>)]| doc.text_ground_at(&at(steps));
    let first = Some((0, 0));
    assert_eq!(ground(&[(0, first), (0, None)]), Some(DARK));
    assert_eq!(
        ground(&[(0, first), (1, None)]),
        Some(YELLOW),
        "the paragraph's own"
    );
    assert_eq!(
        ground(&[(0, first), (2, first), (0, None)]),
        Some(DARK),
        "through a clear cell"
    );
    assert_eq!(
        ground(&[(0, first), (2, Some((0, 1))), (0, None)]),
        Some(PEACH)
    );
    assert_eq!(ground(&[(0, Some((0, 1))), (0, None)]), None);
    assert_eq!(ground(&[(1, None)]), None);
    assert_eq!(ground(&[(7, None)]), None, "no such paragraph");
}

#[test]
fn a_cell_s_shading_comes_from_its_table_style_too() {
    let mut t = table(vec![cell(vec![], None), cell(vec![], Some(YELLOW))]);
    t.props.table_style_id = Some("Dark".to_owned());
    let mut styles = HashMap::new();
    let mut style = TableStyle::default();
    style.parts.insert(
        crate::TableRegion::WholeTable,
        TableStylePart {
            shading: Some(DARK),
            ..Default::default()
        },
    );
    styles.insert("Dark".to_owned(), style);
    assert_eq!(crate::resolve_cell_shading(&t, 0, 0, &styles), Some(DARK));
    assert_eq!(crate::resolve_cell_shading(&t, 0, 1, &styles), Some(YELLOW));
    assert_eq!(crate::resolve_cell_shading(&t, 3, 0, &styles), None);
    /* The one the painters use. */
    let format = crate::resolve_table_format(&t, &styles);
    for col in 0..2 {
        assert_eq!(
            format.cell(0, col).and_then(|c| c.shading),
            crate::resolve_cell_shading(&t, 0, col, &styles)
        );
    }
}
