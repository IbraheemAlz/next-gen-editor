//! Issue #617 — a selection as standalone blocks (`range_slice.rs`), a
//! table's own formatting across the HTML clipboard (`html_table.rs`), and
//! where a pasted table goes (`DocumentTree::paste_goes_above`). The
//! command-level twin is `engine-wasm`'s `clipboard_range_tests.rs`.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::table_style::{TableRegion, TableStyle, TableStylePart};
use crate::{
    Alignment, Block, BlockPath, BorderStroke, BorderStyle, CellBorders, CellMargins,
    CellProperties, CellWidth, DocumentTree, LogicalPos, Paragraph, PathStep, RevisionKind,
    RowHeight, RowProperties, SpanStyle, Table, TableCell, TableLayout, TableLook, TableProperties,
    TableRow, VMergeRole,
};

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn cell(text: &str, span: u8, v_merge: VMergeRole) -> TableCell {
    TableCell {
        props: CellProperties {
            grid_span: span,
            v_merge,
            ..Default::default()
        },
        blocks: vec![para(text)],
        ..Default::default()
    }
}

fn table(rows: Vec<Vec<TableCell>>, grid: &[i32]) -> Table {
    Table {
        grid: grid.to_vec(),
        rows: rows
            .into_iter()
            .map(|cells| TableRow {
                cells,
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    }
}

/// `| a (2 rows) | b | c |`, `| (a) | d (2 columns) |`, `| e | f | g |`.
fn merged() -> Table {
    use VMergeRole::{Continue, None as Plain, Restart};
    table(
        vec![
            vec![
                cell("a", 1, Restart),
                cell("b", 1, Plain),
                cell("c", 1, Plain),
            ],
            vec![cell("hidden", 1, Continue), cell("d", 2, Plain)],
            vec![
                cell("e", 1, Plain),
                cell("f", 1, Plain),
                cell("g", 1, Plain),
            ],
        ],
        &[1000, 2000, 3000],
    )
}

fn doc_of(blocks: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks = blocks.into_iter().collect();
    d
}

fn at(steps: &[PathStep], offset: u32) -> LogicalPos {
    LogicalPos::new(
        BlockPath {
            steps: steps.to_vec(),
        },
        offset,
    )
}

fn b(i: u32) -> PathStep {
    PathStep::Block(i)
}

fn c(row: u32, col: u32) -> PathStep {
    PathStep::Cell { row, col }
}

/// Cells as `span/role:text` (`r` a merge's first cell, `^` a covered one).
fn shape(blocks: &[Block]) -> String {
    let one = |cl: &TableCell| {
        let role = match cl.props.v_merge {
            VMergeRole::None => "",
            VMergeRole::Restart => "r",
            VMergeRole::Continue => "^",
        };
        format!(
            "{}{role}:{}",
            cl.props.grid_span.max(1),
            shape(&cl.blocks).trim_matches('"')
        )
    };
    blocks
        .iter()
        .map(|blk| match blk {
            Block::Paragraph(p) => format!("{:?}", p.text),
            Block::Table(t) => format!(
                "[{}]",
                t.rows
                    .iter()
                    .map(|r| r.cells.iter().map(one).collect::<Vec<_>>().join(" "))
                    .collect::<Vec<_>>()
                    .join(" / ")
            ),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn only_table(blocks: &[Block]) -> &Table {
    match blocks {
        [Block::Table(t)] => t,
        other => panic!("one table, got {}", shape(other)),
    }
}

#[test]
fn whole_rows_keep_every_column_and_settle_the_merges_they_cut() {
    let d = doc_of(vec![para("x"), Block::Table(merged()), para("y")]);
    let slice = |from: LogicalPos, to: LogicalPos| shape(&d.slice_blocks(from, to));
    let whole = "1r:a 1:b 1:c / 1^: 2:d / 1:e 1:f 1:g";
    assert_eq!(
        slice(at(&[b(0)], 0), at(&[b(2)], 1)),
        format!("\"x\", [{whole}], \"y\""),
        "a covered cell's own text is never shown, so never copied"
    );
    /* Row 0 alone: `a` is one row tall there. */
    assert_eq!(
        slice(at(&[b(0)], 1), at(&[b(1), c(0, 2), b(0)], 1)),
        "\"\", [1:a 1:b 1:c]"
    );
    /* From row 1 down: the cell under `a` is an empty one of its own. */
    assert_eq!(
        slice(at(&[b(1), c(1, 1), b(0)], 0), at(&[b(2)], 0)),
        "[1: 2:d / 1:e 1:f 1:g], \"\""
    );
    /* `a` ends in a row that holds only its continuation. */
    use VMergeRole::{Continue, None as Plain, Restart};
    let tall = table(
        vec![
            vec![cell("p", 1, Plain)],
            vec![cell("q", 1, Restart)],
            vec![cell("", 1, Continue)],
            vec![cell("r", 1, Plain)],
        ],
        &[1000],
    );
    let d = doc_of(vec![para("x"), Block::Table(tall)]);
    assert_eq!(
        shape(&d.slice_blocks(at(&[b(0)], 0), at(&[b(1), c(1, 0), b(0)], 1))),
        "\"x\", [1:p / 1r:q / 1^:]"
    );
}

#[test]
fn a_rectangle_is_cropped_to_its_grid_columns() {
    let mut t = merged();
    t.props.width = Some(CellWidth::Dxa(6000));
    let d = doc_of(vec![Block::Table(t)]);
    let rect = |rows, cols| d.slice_targets(&d.cell_rect_targets(&BlockPath::top(0), rows, cols));
    let right = rect((0, 2), (1, 2));
    assert_eq!(shape(&right), "[1:b 1:c / 2:d / 1:f 1:g]");
    assert_eq!(only_table(&right).grid, vec![2000, 3000]);
    assert_eq!(
        only_table(&right).props.width,
        Some(CellWidth::Dxa(5000)),
        "the width of its own columns"
    );
    let left = rect((0, 2), (0, 0));
    assert_eq!(shape(&left), "[1r:a / 1^: / 1:e]");
    let all = rect((0, 2), (0, 2));
    assert_eq!(only_table(&all).props.width, Some(CellWidth::Dxa(6000)));
}

/// Inside one cell the fragment is the cell's content; nothing of the
/// source's identity, envelope or row revisions travels.
#[test]
fn a_slice_is_new_content() {
    let mut t = merged();
    t.rows[0].props.revisions = vec![crate::tracked::mark_change(
        RevisionKind::Insert,
        "A",
        "2026-12-24T00:00:00Z",
    )];
    t.source_xml = Some(b"<w:tbl/>".to_vec());
    t.dirty = false;
    let d = doc_of(vec![para("x"), Block::Table(t), para("y")]);
    let inner = [b(1), c(0, 1), b(0)];
    assert_eq!(
        shape(&d.slice_blocks(at(&inner, 0), at(&inner, 1))),
        "\"b\""
    );
    let blocks = d.slice_blocks(at(&[b(0)], 0), at(&[b(2)], 1));
    let copied = only_table(&blocks[1..2]);
    assert!(copied.dirty && copied.source_xml.is_none());
    assert!(copied.rows.iter().all(|r| r.props.revisions.is_empty()));
    /* A hostile range costs what the document holds. */
    assert_eq!(
        d.slice_blocks(at(&[b(0)], 0), at(&[b(u32::MAX)], 7)).len(),
        3
    );
    assert!(DocumentTree::default().slice_targets(&[]).is_empty());
}

fn stroke(style: BorderStyle, size: u16, rgb: [u8; 3]) -> Option<BorderStroke> {
    Some(BorderStroke {
        style,
        size_eighth_pt: size,
        color: Some([rgb[0], rgb[1], rgb[2], 255]),
        ..Default::default()
    })
}

/// A right-to-left table with everything `html_table.rs` carries: a style
/// (grey first row, blue lines) with its look, its own bottom border,
/// width, alignment, indent, fixed layout, cell margins; a header row of
/// exact height; a cell with its own triple border, an edge switched off,
/// its own margins and a percentage width.
fn formatted() -> (DocumentTree, Table) {
    let blue = || stroke(BorderStyle::Single, 4, [0, 0, 255]);
    let mut style = TableStyle {
        id: "Fancy;&\"".into(),
        table_borders: Some(CellBorders {
            top: blue(),
            left: blue(),
            bottom: blue(),
            right: blue(),
            inside_h: blue(),
            inside_v: blue(),
            ..CellBorders::default()
        }),
        ..Default::default()
    };
    style.parts.insert(
        TableRegion::FirstRow,
        TableStylePart {
            shading: Some([200, 200, 200, 255]),
            run: SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut t = merged();
    t.props = TableProperties {
        width: Some(CellWidth::Pct(2500)),
        alignment: Some(Alignment::Center),
        indent_twips: 240,
        borders: Some(CellBorders {
            bottom: stroke(BorderStyle::Double, 12, [255, 0, 0]),
            ..Default::default()
        }),
        cell_margins: CellMargins {
            left_twips: Some(60),
            right_twips: Some(70),
            ..Default::default()
        },
        table_style_id: Some(style.id.clone()),
        layout: TableLayout::Fixed,
        bidi_visual: true,
        look: Some(TableLook::from_bits(0x0420)),
        ..Default::default()
    };
    t.rows[0].props = RowProperties {
        height: Some(RowHeight::Exact { twips: 567 }),
        header: true,
        cant_split: true,
        ..Default::default()
    };
    let own = &mut t.rows[2].cells[1].props;
    own.borders = Some(CellBorders {
        top: stroke(BorderStyle::Other("triple".into()), 6, [0, 128, 0]),
        left: Some(BorderStroke {
            style: BorderStyle::None,
            ..Default::default()
        }),
        ..Default::default()
    });
    own.shading = Some([255, 255, 0, 255]);
    own.width = Some(CellWidth::Pct(1000));
    own.cell_margins = Some(CellMargins {
        top_twips: Some(30),
        ..Default::default()
    });
    let mut d = doc_of(vec![para("x"), Block::Table(t.clone()), para("y")]);
    d.table_styles.insert(style.id.clone(), style);
    (d, t)
}

fn pasted(html: &str, into: &DocumentTree) -> Table {
    let mut target = HtmlTarget::new(into);
    let blocks = from_html_blocks_into(html, &mut target);
    only_table(&blocks).clone()
}

/// Everything the model says about a table but its text and source bytes.
fn formatting(t: &Table) -> (TableProperties, Vec<(RowProperties, Vec<CellProperties>)>) {
    let mut props = t.props.clone();
    props.grab_bag = None;
    let rows = t
        .rows
        .iter()
        .map(|r| {
            let cells = r
                .cells
                .iter()
                .filter(|c| c.props.v_merge != VMergeRole::Continue);
            let cells = cells.map(|c| CellProperties {
                grid_span: c.props.grid_span.max(1),
                ..c.props.clone()
            });
            (r.props.clone(), cells.collect())
        })
        .collect();
    (props, rows)
}

#[test]
fn a_table_pasted_back_keeps_its_own_formatting_and_only_that() {
    let (d, t) = formatted();
    let html = to_clipboard_html(&[Block::Table(t.clone())], &d).html;
    let back = pasted(&html, &d);
    assert_eq!(formatting(&back), formatting(&t), "{html}");
    assert_eq!(back.grid, t.grid);
    assert_eq!(d.table_format(&back), d.table_format(&t), "it paints alike");
    let bag = back.props.grab_bag.expect("its look, for the save");
    let look = String::from_utf8(bag.fragments[0].clone()).expect("utf-8");
    assert!(
        look.starts_with("<w:tblLook w:val=\"0420\" w:firstRow=\"1\""),
        "{look}"
    );
    /* What other applications read: the painted borders and shading. */
    assert!(html.contains("dir=\"rtl\""), "{html}");
    assert!(html.contains("width:50%;"), "{html}");
    assert!(html.contains("background-color:#c8c8c8;"), "{html}");
    assert!(html.contains("solid #0000ff;"), "{html}");
}

/// A document without the table's style: the cells keep what they painted
/// as their own formatting, and the table names no style.
#[test]
fn a_table_pasted_where_its_style_is_unknown_keeps_its_look() {
    let (d, t) = formatted();
    let html = to_clipboard_html(&[Block::Table(t.clone())], &d).html;
    let other = DocumentTree::from_text("");
    let back = pasted(&html, &other);
    assert_eq!(back.props.table_style_id, None);
    let (was, now) = (d.table_format(&t), other.table_format(&back));
    for (r, row) in was.rows.iter().enumerate() {
        for (i, cell) in row.iter().enumerate() {
            if t.rows[r].cells[i].props.v_merge == VMergeRole::Continue {
                continue;
            }
            let got = now.cell(r, i).expect("the same cells");
            assert_eq!(got.shading, cell.shading, "shading of ({r}, {i})");
            let lines = |b: &CellBorders| {
                [&b.top, &b.left, &b.bottom, &b.right].map(|s| {
                    s.clone()
                        .filter(|s| s.style != BorderStyle::None)
                        .map(|s| (s.style, s.size_eighth_pt, s.color))
                })
            };
            assert_eq!(lines(&got.borders), lines(&cell.borders), "({r}, {i})");
        }
    }
}

/// Issue #786 — a table may be right-to-left through its STYLE, and may
/// override that. The paste brings the style back, so both must come back
/// as they were, with the style known to the target or not.
#[test]
fn a_pasted_table_has_the_direction_it_had_its_styles_included() {
    let mut doc = doc_of(vec![para("")]);
    doc.table_styles.insert(
        "Rtl".into(),
        TableStyle {
            id: "Rtl".into(),
            bidi_visual: Some(true),
            ..Default::default()
        },
    );
    let elsewhere = doc_of(vec![para("")]);
    for (off, rtl) in [(false, true), (true, false)] {
        let mut t = merged();
        t.props.table_style_id = Some("Rtl".into());
        t.props.bidi_visual_off = off;
        assert_eq!(doc.table_is_bidi_visual(&t), rtl);
        let html = to_clipboard_html(&[Block::Table(t)], &doc).html;
        assert_eq!(html.contains("<table dir=\"rtl\""), rtl, "{html}");
        for target in [&doc, &elsewhere] {
            let back = pasted(&html, target);
            assert_eq!(target.table_is_bidi_visual(&back), rtl, "{html}");
        }
    }
}

/// The lists are clipboard text: measures are clamped, nonsense ignored.
#[test]
fn hostile_table_lists_stay_inside_the_models_bounds() {
    let html = "<table data-nge-table-style=\"nope\" data-nge-table=\"look:zz;width:dxa 999999999;\
         indent:-999999999;margins:1 x 99999999;align:left;border-top:1e30px solid #000;\
         border-inside-h:none;border-nope:1px solid red;line-left:wave;;:;x\">\
         <tr data-nge-row=\"height:exact 99999999;header:2\">\
         <td data-nge-cell=\"inherited:top nope shading;off:left zz;width:pct -3;margins:\">a</td>\
         </tr></table>";
    let d = doc_of(vec![Block::Table(pasted(
        html,
        &DocumentTree::from_text(""),
    ))]);
    assert_eq!(crate::first_point_field_beyond_bound(&d), None);
    let t = only_table(&d.blocks.iter().cloned().collect::<Vec<_>>()).clone();
    assert_eq!(t.props.table_style_id, None);
    assert_eq!(t.props.look, None);
    assert_eq!(t.props.alignment, None);
    assert_eq!(t.props.cell_margins.top_twips, Some(1));
    /* Nobody names one: a table made here has Word's (issue #925). */
    assert_eq!(t.props.cell_margins.left_twips, Some(108));
    let borders = t.props.borders.expect("two edges");
    assert_eq!(borders.top.map(|s| s.size_eighth_pt), Some(48));
    assert_eq!(borders.inside_h.map(|s| s.style), Some(BorderStyle::None));
    assert_eq!(borders.left, None);
    assert!(!t.rows[0].props.header);
}

/// The document's table styles name no DEFAULT-style look as inherited: a
/// table that names no style keeps, as its own, what only the source's
/// default style painted.
#[test]
fn a_default_table_styles_look_is_copied_not_assumed() {
    let (mut d, mut t) = formatted();
    let id = t.props.table_style_id.take().expect("styled");
    d.table_styles.get_mut(&id).expect("the style").is_default = true;
    t.rows[2].cells[1].props = CellProperties::default();
    let html = to_clipboard_html(&[Block::Table(t.clone())], &d).html;
    let other = DocumentTree::from_text("");
    let back = pasted(&html, &other);
    let format = other.table_format(&back);
    let first = format.cell(0, 0).expect("a cell");
    assert_eq!(first.shading, Some([200, 200, 200, 255]));
    assert_eq!(
        first.borders.top.as_ref().and_then(|s| s.color),
        Some([0, 0, 255, 255])
    );
    /* The table's own bottom border IS inherited everywhere. */
    assert_eq!(
        back.rows[2].cells[0]
            .props
            .borders
            .as_ref()
            .and_then(|b| b.bottom.clone()),
        None
    );
    assert_eq!(
        format
            .cell(2, 0)
            .and_then(|c| c.borders.bottom.clone())
            .map(|s| s.style),
        Some(BorderStyle::Double)
    );
}

fn lone_table() -> Block {
    Block::Table(table(vec![vec![cell("t", 1, VMergeRole::None)]], &[1000]))
}

/// A table pasted at the start of a paragraph takes its place; the
/// paragraph — its comment, its text — moves down whole. Never right
/// behind another table, and a caret inside the text splits it as before.
#[test]
fn a_table_pasted_at_a_paragraphs_start_goes_above_it() {
    let d = doc_of(vec![para("one"), para("two")]);
    let (d, id) = d.insert_comment(
        at(&[b(1)], 0),
        at(&[b(1)], 3),
        "c".into(),
        "a".into(),
        "2026-12-24T00:00:00Z".into(),
    );
    let paste = |blocks: &[Block], block: u32, offset: u32| {
        let (out, caret) = d.insert_rich_blocks(at(&[b(block)], offset), blocks);
        let range = out
            .comment_ranges
            .iter()
            .find(|r| r.id == id)
            .expect("the comment stays");
        assert_eq!(
            out.text_range(range.start.clone(), range.end.clone()),
            "two",
            "on its text"
        );
        let all: Vec<Block> = out.blocks.iter().cloned().collect();
        (shape(&all), caret)
    };
    assert_eq!(
        paste(&[lone_table()], 1, 0),
        ("\"one\", [1:t], \"two\"".into(), at(&[b(2)], 0))
    );
    assert_eq!(
        paste(&[lone_table(), para("mid"), para("end ")], 1, 0),
        (
            "\"one\", [1:t], \"mid\", \"end two\"".into(),
            at(&[b(3)], 4)
        )
    );
    assert_eq!(
        paste(&[lone_table(), para("x"), lone_table()], 1, 0),
        (
            "\"one\", [1:t], \"x\", [1:t], \"two\"".into(),
            at(&[b(4)], 0)
        )
    );
    assert_eq!(
        paste(&[lone_table()], 0, 3),
        ("\"one\", [1:t], \"\", \"two\"".into(), at(&[b(2)], 0))
    );

    let behind = doc_of(vec![lone_table(), para("two")]);
    let (out, _) = behind.insert_rich_blocks(at(&[b(1)], 0), &[lone_table()]);
    assert_eq!(
        shape(&out.blocks.iter().cloned().collect::<Vec<_>>()),
        "[1:t], \"\", [1:t], \"two\""
    );

    /* Review mode: no head, so no inserted head mark to reject. */
    let plain = doc_of(vec![para("one"), para("two")]);
    let (tracked, _) = plain.tracked_insert_rich_blocks(
        at(&[b(1)], 0),
        &[lone_table(), para("mid"), lone_table()],
        "R",
        "2026-12-24T00:00:00Z",
    );
    let text = |d: &DocumentTree| shape(&d.blocks.iter().cloned().collect::<Vec<_>>());
    assert_eq!(text(&tracked), "\"one\", [1:t], \"mid\", [1:t], \"two\"");
    assert_eq!(
        text(&tracked.resolve_all_revisions(false)),
        "\"one\", \"two\""
    );
    assert_eq!(text(&tracked.resolve_all_revisions(true)), text(&tracked));
}

/// Tables nested to the model's bound copy — slice and HTML — inside a
/// third of the 1 MiB stack the wasm worker has: the walk's recursing frame
/// holds no block, cell or table by value (a first version did, and needed
/// more than the whole stack in a debug build).
#[test]
fn a_table_nested_to_the_bound_copies_on_the_workers_stack() {
    let mut inner = para("deep");
    for _ in 0..crate::MAX_TABLE_NESTING {
        let mut host = cell("side", 1, VMergeRole::None);
        host.blocks.push(inner);
        host.blocks.push(para("tail"));
        let row = vec![cell("x", 1, VMergeRole::None), host];
        inner = Block::Table(table(vec![row], &[1000, 2000]));
    }
    let d = doc_of(vec![para("a"), inner, para("b")]);
    std::thread::Builder::new()
        .stack_size(384 * 1024)
        .spawn(move || {
            let blocks = d.slice_blocks(at(&[b(0)], 0), at(&[b(2)], 1));
            assert_eq!(shape(&blocks).matches("tail").count(), 64);
            let html = to_clipboard_html(&blocks, &d).html;
            assert_eq!(html.matches("<table").count(), 64);
            assert!(html.contains("deep"));
        })
        .expect("spawn")
        .join()
        .expect("no overflow");
}
