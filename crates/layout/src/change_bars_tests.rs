//! Issue #47 — which lines a bar stands beside, and where.

use super::*;
use crate::boxes::{
    ColumnRegion, LineBox, LineHyphen, MarkerBox, Point, ReviewMarks, Size, TableCellBox,
    TableRowBox,
};
use crate::page::Margins;
use crate::paginate::{HeaderRole, split_paragraph_owned};
use engine::VMergeRole;

const STYLE: ChangeBarStyle = ChangeBarStyle {
    color: [1, 2, 3, 255],
    width: 2.0,
    right: false,
};

/// A line without ink, 10 high.
fn blank_line(origin: Point, width: f32, source_start: u32) -> LineBox {
    LineBox {
        origin,
        baseline: 8.0,
        height: 10.0,
        spare: 0.0,
        width,
        runs: Vec::new().into(),
        alignment: text_pipeline::Alignment::Start,
        source_start,
        segments: Vec::new(),
        segment: 0,
        hyphen: LineHyphen::None,
    }
}

/// A paragraph of `lines` lines, 10 high and ten bytes long each, at `y`.
fn para(y: f32, lines: u32, changed: &[(u32, u32)]) -> ParagraphBox {
    let line = |i: u32| {
        let origin = Point {
            x: 0.0,
            y: i as f32 * 10.0,
        };
        blank_line(origin, 100.0, i * 10)
    };
    ParagraphBox {
        origin: Point { x: 0.0, y },
        size: Size {
            width: 500.0,
            height: lines as f32 * 10.0,
        },
        lines: (0..lines).map(line).collect(),
        review_mark: ReviewMarks::new(None, changed.to_vec()),
        source: None,
        ..ParagraphBox::collapsed(500.0, text_pipeline::ShapingDirection::Ltr)
    }
}

fn page(blocks: Vec<LayoutBlock>) -> PageBox {
    PageBox {
        size: Size {
            width: 600.0,
            height: 800.0,
        },
        margins: Margins::uniform(50.0),
        scale: 1.0,
        blocks,
        header: None,
        footer: None,
        header_offset: 20.0,
        footer_offset: 20.0,
        footnotes: Default::default(),
        endnotes: Default::default(),
        hf_role: HeaderRole::Default,
        page_number: 1,
        floats: Vec::new(),
        decor: Default::default(),
    }
}

/// The bars of a page with `paragraphs`: `(top, bottom)` below the margin.
fn bars(paragraphs: Vec<ParagraphBox>) -> Vec<(f32, f32)> {
    let blocks = paragraphs.into_iter().map(LayoutBlock::Paragraph);
    let mut page = page(blocks.collect());
    mark_changed_lines(&mut page, STYLE);
    let bars = page.change_bars().bars.into_iter();
    bars.map(|(_, y, _, h)| (y - 50.0, y + h - 50.0)).collect()
}

#[test]
fn a_bar_stands_beside_each_line_a_change_touches() {
    assert_eq!(bars(vec![para(0.0, 5, &[(12, 15)])]), [(10.0, 20.0)]);
    /* Over a line's end; a place where something went; the whole one. */
    assert_eq!(bars(vec![para(0.0, 5, &[(15, 25)])]), [(10.0, 30.0)]);
    assert_eq!(bars(vec![para(0.0, 5, &[(20, 20)])]), [(20.0, 30.0)]);
    assert_eq!(bars(vec![para(0.0, 5, &[(0, u32::MAX)])]), [(0.0, 50.0)]);
    /* The end of a line belongs to the next; the text's end to the last. */
    assert_eq!(bars(vec![para(0.0, 5, &[(10, 20)])]), [(10.0, 20.0)]);
    assert_eq!(bars(vec![para(0.0, 2, &[(17, 17)])]), [(10.0, 20.0)]);
    assert_eq!(bars(vec![para(0.0, 2, &[])]), []);
}

/// Issue #1389 — two pages are not compared by how their bars look: the first
/// change of a document says it to all pages, also to those that have no bar to
/// show. Whether the bars are the same is a question of its own.
#[test]
fn how_the_bars_look_makes_no_other_page() {
    let wide = ChangeBarStyle {
        width: 3.0,
        ..STYLE
    };
    let red = ChangeBarStyle {
        color: [200, 0, 0, 255],
        ..STYLE
    };
    for (changed, no_bars) in [(&[][..], true), (&[(12, 15)][..], false)] {
        let pages = [None, Some(STYLE), Some(wide), Some(red)].map(|style| {
            let mut page = page(vec![LayoutBlock::Paragraph(para(0.0, 3, changed))]);
            if let Some(style) = style {
                mark_changed_lines(&mut page, style);
            }
            page
        });
        for (i, a) in pages.iter().enumerate() {
            assert_eq!(a.change_bars().bars.is_empty(), no_bars || i == 0);
            for (j, b) in pages.iter().enumerate() {
                assert!(a == b, "{changed:?}: {i} and {j}");
                let same = no_bars || i == j;
                assert_eq!(a.same_change_bars(b), same, "{changed:?}: {i} and {j}");
            }
        }
    }
}

#[test]
fn what_ends_with_the_text_marks_its_last_line() {
    let paragraphs = [para(0.0, 3, &[(1, 2)]), para(30.0, 3, &[])];
    let mut page = page(paragraphs.map(LayoutBlock::Paragraph).into());
    mark_end(&mut page);
    mark_end(&mut page);
    mark_changed_lines(&mut page, STYLE);
    let bars = page.change_bars().bars.into_iter();
    let tops = bars.map(|(_, y, _, h)| (y, h));
    assert_eq!(tops.collect::<Vec<_>>(), [(50.0, 10.0), (100.0, 10.0)]);
}

#[test]
fn changed_lines_in_a_row_share_a_bar_and_an_unchanged_one_parts_it() {
    let all = (0, u32::MAX);
    let two = vec![para(0.0, 2, &[all]), para(60.0, 2, &[all])];
    assert_eq!(bars(two), [(0.0, 80.0)], "over the spacing");
    let apart = vec![
        para(0.0, 2, &[all]),
        para(20.0, 1, &[]),
        para(30.0, 2, &[all]),
    ];
    assert_eq!(bars(apart), [(0.0, 20.0), (30.0, 50.0)]);
}

fn row(y: f32, cells: Vec<ParagraphBox>) -> TableRowBox {
    let cell = |(i, p): (usize, ParagraphBox)| TableCellBox {
        origin: Point {
            x: i as f32 * 100.0,
            y: 0.0,
        },
        size: Size {
            width: 100.0,
            height: 30.0,
        },
        grid_span: 1,
        v_merge: VMergeRole::None,
        borders: Default::default(),
        shading: None,
        content: vec![LayoutBlock::Paragraph(p)],
        padding_left: 5.0,
        padding_top: 4.0,
        padding_right: 5.0,
        padding_bottom: 4.0,
        ..TableCellBox::default()
    };
    TableRowBox {
        origin: Point { x: 0.0, y },
        size: Size {
            width: 200.0,
            height: 30.0,
        },
        cells: cells.into_iter().enumerate().map(cell).collect(),
        header: false,
        cant_split: false,
        source_row: 0,
        exact_height: false,
        border_above: 0.0,
        border_below: 0.0,
        ..TableRowBox::default()
    }
}

fn table_bars(rows: Vec<TableRowBox>) -> Vec<(f32, f32, f32, f32)> {
    let table = TableBox {
        origin: Point { x: 0.0, y: 100.0 },
        size: Size {
            width: 200.0,
            height: 30.0 * rows.len() as f32,
        },
        rows,
        columns: vec![100.0, 100.0],
        outer_borders: Default::default(),
        placement_dx: 0.0,
    };
    let mut page = page(vec![LayoutBlock::Table(table)]);
    mark_changed_lines(&mut page, STYLE);
    page.change_bars().bars
}

#[test]
fn a_cells_change_has_its_bar_in_the_margin_of_the_page() {
    let rows = vec![
        row(0.0, vec![para(0.0, 2, &[]), para(0.0, 2, &[(12, 14)])]),
        row(30.0, vec![para(0.0, 2, &[]), para(0.0, 1, &[])]),
    ];
    /* 50 (margin) + 100 (table) + 4 (padding) + the second line. */
    assert_eq!(table_bars(rows), [(25.0, 164.0, 2.0, 10.0)]);
}

#[test]
fn a_tracked_row_is_changed_from_end_to_end_and_an_exact_one_as_far_as_it_shows() {
    let mut rows = vec![
        row(0.0, vec![para(0.0, 1, &[]), para(0.0, 2, &[])]),
        row(30.0, vec![para(0.0, 9, &[(0, 1), (80, 81)])]),
    ];
    rows[0].changed = true;
    rows[1].exact_height = true;
    assert_eq!(table_bars(rows), [(25.0, 154.0, 2.0, 40.0)]);
}

#[test]
fn a_page_break_gives_each_part_its_own_places() {
    let whole = para(0.0, 5, &[(5, 7), (10, 20), (20, 20), (48, 50), (50, 50)]);
    let (head, tail) = split_paragraph_owned(whole, 2);
    let (head, tail) = (head.expect("two lines"), tail.expect("three lines"));
    assert_eq!(bars(vec![head]), [(0.0, 20.0)]);
    /* The lines of the text's bytes 20..30 and 40..50, from the top again. */
    assert_eq!(bars(vec![tail]), [(0.0, 10.0), (20.0, 30.0)]);
}

#[test]
fn a_bar_stands_beside_its_column_and_on_the_side_asked_for() {
    let mut second = para(0.0, 1, &[(0, 5)]);
    second.origin.x = 260.0;
    let first = para(0.0, 1, &[(0, 5)]);
    let mut page = page(vec![
        LayoutBlock::Paragraph(first),
        LayoutBlock::Paragraph(second),
    ]);
    page.decor.columns = vec![ColumnRegion {
        first_block: 0,
        layout: engine::ColumnLayout::equal(2, 20.0, 500.0, false),
        last_column: 1,
        top: 0.0,
        bottom: 10.0,
    }];
    let at = |page: &mut PageBox, right| {
        mark_changed_lines(page, ChangeBarStyle { right, ..STYLE });
        let bars = page.change_bars().bars.into_iter();
        bars.map(|(x, ..)| x + 1.0).collect::<Vec<f32>>()
    };
    /* 24 from the text, or in the middle of a gap of 20 (290..310). */
    assert_eq!(at(&mut page, false), [26.0, 300.0]);
    assert_eq!(at(&mut page, true), [300.0, 574.0]);
}

#[test]
fn a_bar_stands_outside_of_line_numbers() {
    /* A number whose outer edge is `reach` from the text, which runs from 50
    to 550. */
    let bar_at = |reach: f32, right: bool| {
        let mut page = page(vec![LayoutBlock::Paragraph(para(0.0, 1, &[(0, 5)]))]);
        let width = 12.0;
        let x = if right {
            550.0 + reach - width
        } else {
            50.0 - reach
        };
        page.decor.line_numbers = vec![MarkerBox {
            line: blank_line(Point { x, y: 50.0 }, width, 0),
            text: "10".into(),
        }];
        mark_changed_lines(&mut page, ChangeBarStyle { right, ..STYLE });
        page.change_bars().bars[0].0 + 1.0
    };
    assert_eq!(bar_at(16.0, false), 26.0, "nothing in its way");
    assert_eq!(bar_at(30.0, false), 14.0);
    assert_eq!(bar_at(30.0, true), 586.0);
    assert_eq!(bar_at(48.0, false), 1.0, "still on the page");
}

/// Issue #722 — a note in a column has its bar beside that column, also where
/// the text of the page stands in one.
#[test]
fn a_note_in_a_column_has_its_bar_there() {
    let layout =
        engine::ColumnLayout::resolve(&engine::ColumnSpec::equal(2, 20.0), 500.0, 1.0, false);
    let entry = |id: u32, column: usize| crate::FootnoteEntry {
        id,
        kind: engine::NoteKind::Footnote,
        marker: String::new(),
        origin: Point {
            x: layout.column(column).x,
            y: 0.0,
        },
        width: layout.column(column).width,
        blocks: vec![LayoutBlock::Paragraph(para(0.0, 1, &[(0, 10)]))],
        first_block_index: 0,
        continued_from_previous: false,
        continues_on_next: false,
    };
    let mut page = page(vec![LayoutBlock::Paragraph(para(0.0, 1, &[(0, 10)]))]);
    page.footnotes.y = 700.0;
    page.footnotes.entries = vec![entry(1, 0), entry(2, 1)];
    page.footnotes.columns = vec![ColumnRegion {
        first_block: 0,
        last_column: 1,
        top: 0.0,
        bottom: 10.0,
        layout: layout.clone(),
    }];
    mark_changed_lines(&mut page, STYLE);
    let bars = page.change_bars().bars.into_iter();
    let at: Vec<(f32, f32)> = bars.map(|b| (b.0, b.1)).collect();
    /* 24 from the text; in the middle of the gap of 20. */
    assert_eq!(at, [(25.0, 50.0), (25.0, 700.0), (299.0, 700.0)]);
}
