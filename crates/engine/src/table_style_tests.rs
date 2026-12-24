//! Issue #356 — the table-style resolver ([`resolve_table_format`]) and
//! the table level of the style cascade ([`StyleCascade::in_table_cell`]):
//! ECMA-376 §17.7.6 precedence (whole table < bands < first / last
//! column < first / last row < corner cells < the cell's own
//! formatting), the `<w:tblLook>` switches, band sizes, the Word-compat
//! band offsets, border mapping and the paragraph / run layer.

use crate::*;
use std::collections::{BTreeMap, HashMap};

fn rgb(r: u8, g: u8, b: u8) -> Option<[u8; 4]> {
    Some([r, g, b, 255])
}

fn stroke(size: u16, color: [u8; 4]) -> BorderStroke {
    BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: size,
        color: Some(color),
        ..Default::default()
    }
}

/// A part tinting its runs `color` and its cells `fill`.
fn part(color: [u8; 4], fill: Option<[u8; 4]>) -> TableStylePart {
    TableStylePart {
        run: SpanStyle {
            color: Some(color),
            ..Default::default()
        },
        shading: fill,
        ..Default::default()
    }
}

/// One colour per region, so a cell's run colour names the region that
/// won it.
fn color_of(region: TableRegion) -> [u8; 4] {
    [region as u8 * 10, 0, 0, 255]
}

/// A style with every region, each colouring runs + cells by its own
/// colour; bands one row / column wide.
fn every_region_style() -> TableStyle {
    let mut parts = BTreeMap::new();
    for region in TableRegion::PRECEDENCE {
        parts.insert(region, part(color_of(region), Some(color_of(region))));
    }
    TableStyle {
        id: "All".into(),
        row_band_size: Some(1),
        col_band_size: Some(1),
        parts,
        ..Default::default()
    }
}

fn styles(list: Vec<TableStyle>) -> HashMap<String, TableStyle> {
    list.into_iter().map(|s| (s.id.clone(), s)).collect()
}

fn grid_table(rows: usize, cols: usize, style: Option<&str>, look: TableLook) -> Table {
    Table {
        grid: vec![1440; cols],
        props: TableProperties {
            table_style_id: style.map(String::from),
            look: Some(look),
            ..Default::default()
        },
        rows: (0..rows)
            .map(|_| TableRow {
                cells: (0..cols).map(|_| TableCell::default()).collect(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn all_on() -> TableLook {
    TableLook {
        first_row: true,
        last_row: true,
        first_column: true,
        last_column: true,
        no_h_band: false,
        no_v_band: false,
    }
}

/// The region whose colour won cell `(r, c)`'s run formatting.
fn winner(f: &TableFormat, r: usize, c: usize) -> Option<TableRegion> {
    let color = f.layer(r, c)?.run.color?;
    TableRegion::PRECEDENCE
        .into_iter()
        .find(|reg| color_of(*reg) == color)
}

#[test]
fn precedence_is_whole_table_bands_columns_rows_corners() {
    let s = styles(vec![every_region_style()]);
    let t = grid_table(4, 4, Some("All"), all_on());
    let f = resolve_table_format(&t, &s);
    use TableRegion::*;
    /* Corners beat the first / last row and column. */
    assert_eq!(winner(&f, 0, 0), Some(NwCell));
    assert_eq!(winner(&f, 0, 3), Some(NeCell));
    assert_eq!(winner(&f, 3, 0), Some(SwCell));
    assert_eq!(winner(&f, 3, 3), Some(SeCell));
    /* First / last row beat the columns and bands. */
    assert_eq!(winner(&f, 0, 1), Some(FirstRow));
    assert_eq!(winner(&f, 3, 2), Some(LastRow));
    /* First / last column beat the bands. */
    assert_eq!(winner(&f, 1, 0), Some(FirstCol));
    assert_eq!(winner(&f, 2, 3), Some(LastCol));
    /* Row bands beat column bands; counting after the header row. */
    assert_eq!(winner(&f, 1, 1), Some(Band1Horz));
    assert_eq!(winner(&f, 2, 1), Some(Band2Horz));
    /* The cell paint reads the same precedence. */
    assert_eq!(f.cell(1, 1).unwrap().shading, Some(color_of(Band1Horz)));
    assert_eq!(f.cell(0, 0).unwrap().shading, Some(color_of(NwCell)));
    let regions = f.cell(1, 1).unwrap().regions;
    assert!(regions.contains(WholeTable) && regions.contains(Band1Horz));
    assert!(
        regions.contains(Band1Vert),
        "column 1 is the first band after the (styled) first column"
    );
    /* The iterator walks lowest precedence first. */
    let order: Vec<TableRegion> = f.cell(0, 0).unwrap().regions.iter().collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted);
}

#[test]
fn column_bands_lose_to_row_bands_and_win_over_the_whole_table() {
    let mut style = every_region_style();
    style.parts.remove(&TableRegion::Band1Horz);
    style.parts.remove(&TableRegion::Band2Horz);
    let s = styles(vec![style]);
    let f = resolve_table_format(&grid_table(4, 4, Some("All"), all_on()), &s);
    assert_eq!(winner(&f, 1, 1), Some(TableRegion::Band1Vert));
    assert_eq!(winner(&f, 1, 2), Some(TableRegion::Band2Vert));
    let mut whole_only = every_region_style();
    whole_only
        .parts
        .retain(|r, _| *r == TableRegion::WholeTable);
    let f = resolve_table_format(
        &grid_table(2, 2, Some("All"), all_on()),
        &styles(vec![whole_only]),
    );
    for r in 0..2 {
        for c in 0..2 {
            assert_eq!(winner(&f, r, c), Some(TableRegion::WholeTable));
        }
    }
}

#[test]
fn tbl_look_switches_each_condition_off() {
    let s = styles(vec![every_region_style()]);
    let none = TableLook {
        no_h_band: true,
        no_v_band: true,
        ..Default::default()
    };
    let f = resolve_table_format(&grid_table(3, 3, Some("All"), none), &s);
    for r in 0..3 {
        for c in 0..3 {
            assert_eq!(
                winner(&f, r, c),
                Some(TableRegion::WholeTable),
                "({r}, {c})"
            );
        }
    }
    /* Issue #864 — no `<w:tblLook>` at all: Word shows such a table with
    its header row and first column on, and no bands. */
    let mut t = grid_table(3, 3, Some("All"), TableLook::default());
    t.props.look = None;
    let f = resolve_table_format(&t, &s);
    assert_eq!(winner(&f, 0, 0), Some(TableRegion::NwCell));
    assert_eq!(winner(&f, 0, 1), Some(TableRegion::FirstRow));
    assert_eq!(winner(&f, 1, 0), Some(TableRegion::FirstCol));
    assert_eq!(winner(&f, 1, 1), Some(TableRegion::WholeTable));
    /* The hex mask: 04A0 = first row, first column, no vertical bands. */
    let look = TableLook::from_bits(0x04A0);
    assert!(look.first_row && look.first_column && look.no_v_band);
    assert!(!look.last_row && !look.last_column && !look.no_h_band);
}

#[test]
fn band_sizes_group_rows_and_an_absent_size_turns_bands_off() {
    let mut style = every_region_style();
    style.row_band_size = Some(2);
    let look = TableLook {
        first_row: true,
        no_v_band: true,
        ..Default::default()
    };
    let f = resolve_table_format(&grid_table(6, 2, Some("All"), look), &styles(vec![style]));
    let bands: Vec<Option<TableRegion>> = (0..6).map(|r| winner(&f, r, 1)).collect();
    use TableRegion::*;
    assert_eq!(
        bands,
        vec![
            Some(FirstRow),
            Some(Band1Horz),
            Some(Band1Horz),
            Some(Band2Horz),
            Some(Band2Horz),
            Some(Band1Horz)
        ]
    );
    /* The table's own `<w:tblStyleRowBandSize>` wins over the style's. */
    let mut t = grid_table(4, 1, Some("All"), look);
    t.props.row_band_size = Some(1);
    let mut style = every_region_style();
    style.row_band_size = Some(3);
    let f = resolve_table_format(&t, &styles(vec![style]));
    assert_eq!(winner(&f, 2, 0), Some(Band2Horz));
    /* Absent in the whole chain: Word reads zero, no bands. */
    let mut style = every_region_style();
    style.row_band_size = None;
    let f = resolve_table_format(&grid_table(3, 1, Some("All"), look), &styles(vec![style]));
    assert_eq!(winner(&f, 1, 0), Some(WholeTable));
    assert_eq!(winner(&f, 2, 0), Some(WholeTable));
}

#[test]
fn row_bands_count_after_the_header_only_with_the_first_row_flag() {
    let s = styles(vec![every_region_style()]);
    let look = TableLook {
        no_v_band: true,
        ..Default::default()
    };
    let f = resolve_table_format(&grid_table(3, 1, Some("All"), look), &s);
    assert_eq!(winner(&f, 0, 0), Some(TableRegion::Band1Horz));
    assert_eq!(winner(&f, 1, 0), Some(TableRegion::Band2Horz));
}

#[test]
fn column_bands_shift_past_the_first_column_only_when_it_is_styled() {
    let look = TableLook {
        first_column: true,
        no_h_band: true,
        ..Default::default()
    };
    let f = resolve_table_format(
        &grid_table(1, 3, Some("All"), look),
        &styles(vec![every_region_style()]),
    );
    assert_eq!(winner(&f, 0, 1), Some(TableRegion::Band1Vert), "shifted");
    let mut style = every_region_style();
    style.parts.remove(&TableRegion::FirstCol);
    let f = resolve_table_format(&grid_table(1, 3, Some("All"), look), &styles(vec![style]));
    assert_eq!(winner(&f, 0, 0), Some(TableRegion::Band1Vert), "no shift");
    assert_eq!(winner(&f, 0, 1), Some(TableRegion::Band2Vert));
}

#[test]
fn leading_header_rows_take_the_first_row_formatting() {
    let mut t = grid_table(4, 1, Some("All"), all_on());
    t.rows[0].props.header = true;
    t.rows[1].props.header = true;
    t.rows[3].props.header = true;
    let f = resolve_table_format(&t, &styles(vec![every_region_style()]));
    /* One column: the first column, never a last one (a single column
    is no last column), so the corner of a first row is `nwCell`. */
    assert_eq!(winner(&f, 0, 0), Some(TableRegion::NwCell));
    assert_eq!(
        winner(&f, 1, 0),
        Some(TableRegion::NwCell),
        "a leading header row"
    );
    assert_eq!(winner(&f, 2, 0), Some(TableRegion::FirstCol));
    assert!(
        !f.cell(2, 0)
            .unwrap()
            .regions
            .contains(TableRegion::FirstRow)
    );
    assert_eq!(
        winner(&f, 3, 0),
        Some(TableRegion::SwCell),
        "a header flag past the leading run makes no first row"
    );
    /* Bands count from the first non-header row. */
    assert!(
        f.cell(2, 0)
            .unwrap()
            .regions
            .contains(TableRegion::Band1Horz)
    );
}

#[test]
fn cnf_style_is_never_consumed() {
    /* A `<w:cnfStyle>` claiming "first row" on the third row (stale after
    an edit, or written by another producer) changes nothing: the
    conditions come from the live position. */
    let mut t = grid_table(3, 1, Some("All"), all_on());
    let mut bag = None;
    GrabBag::push_into(&mut bag, b"<w:cnfStyle w:val=\"100000000000\"/>".to_vec());
    t.rows[2].props.grab_bag = bag.clone();
    t.rows[2].cells[0].props.grab_bag = bag;
    let f = resolve_table_format(&t, &styles(vec![every_region_style()]));
    assert!(
        !f.cell(2, 0)
            .unwrap()
            .regions
            .contains(TableRegion::FirstRow)
    );
    assert!(f.cell(2, 0).unwrap().regions.contains(TableRegion::LastRow));
}

#[test]
fn the_cells_own_shading_and_borders_win() {
    let mut style = every_region_style();
    style.parts.get_mut(&TableRegion::FirstRow).unwrap().borders = Some(CellBorders {
        top: Some(stroke(8, [1, 1, 1, 255])),
        bottom: Some(stroke(8, [1, 1, 1, 255])),
        ..Default::default()
    });
    let mut t = grid_table(2, 2, Some("All"), all_on());
    t.rows[0].cells[1].props.shading = rgb(9, 9, 9);
    t.rows[0].cells[1].props.borders = Some(CellBorders {
        top: Some(stroke(16, [2, 2, 2, 255])),
        ..Default::default()
    });
    let f = resolve_table_format(&t, &styles(vec![style]));
    let own = f.cell(0, 1).unwrap();
    assert_eq!(own.shading, rgb(9, 9, 9));
    assert_eq!(
        own.borders.top.as_ref().unwrap().color,
        Some([2, 2, 2, 255])
    );
    assert_eq!(
        own.borders.bottom.as_ref().unwrap().color,
        Some([1, 1, 1, 255]),
        "an edge the cell does not set keeps the region's"
    );
}

#[test]
fn table_borders_map_to_perimeter_and_inside_edges() {
    let outer = stroke(4, [10, 0, 0, 255]);
    let inner = stroke(2, [0, 10, 0, 255]);
    let mut t = grid_table(2, 3, None, TableLook::default());
    t.props.borders = Some(CellBorders {
        top: Some(outer.clone()),
        left: Some(outer.clone()),
        bottom: Some(outer.clone()),
        right: Some(outer.clone()),
        inside_h: Some(inner.clone()),
        inside_v: Some(inner.clone()),
        ..CellBorders::default()
    });
    let f = resolve_table_format(&t, &HashMap::new());
    let b = &f.cell(0, 1).unwrap().borders;
    assert_eq!(b.top.as_ref(), Some(&outer));
    assert_eq!(b.bottom.as_ref(), Some(&inner));
    assert_eq!(b.left.as_ref(), Some(&inner));
    assert_eq!(b.right.as_ref(), Some(&inner));
    let corner = &f.cell(1, 2).unwrap().borders;
    assert_eq!(corner.bottom.as_ref(), Some(&outer));
    assert_eq!(corner.right.as_ref(), Some(&outer));
    assert!(corner.inside_h.is_none() && corner.inside_v.is_none());
    /* The style's table borders sit under the table's own, per edge. */
    let mut style = TableStyle {
        id: "Grid".into(),
        table_borders: Some(CellBorders {
            top: Some(inner.clone()),
            inside_v: Some(outer.clone()),
            ..Default::default()
        }),
        ..Default::default()
    };
    style.parts.clear();
    let mut t = grid_table(1, 2, Some("Grid"), TableLook::default());
    t.props.borders = Some(CellBorders {
        top: Some(outer.clone()),
        ..Default::default()
    });
    let f = resolve_table_format(&t, &styles(vec![style]));
    let b = &f.cell(0, 0).unwrap().borders;
    assert_eq!(b.top.as_ref(), Some(&outer), "the table's own edge wins");
    assert_eq!(b.right.as_ref(), Some(&outer), "the style's insideV");
}

/// A region's `<w:tcBorders>`: its outer edges on the region boundary,
/// `insideV` between its cells; on a shared edge a painted CELL border
/// beats the TABLE border of the cell across it.
#[test]
fn region_borders_map_to_the_region_and_beat_table_borders_across_an_edge() {
    let light = stroke(4, [200, 200, 255, 255]);
    let dark = stroke(4, [0, 0, 128, 255]);
    let nil = BorderStroke {
        style: BorderStyle::None,
        ..Default::default()
    };
    let mut parts = BTreeMap::new();
    parts.insert(
        TableRegion::FirstRow,
        TableStylePart {
            borders: Some(CellBorders {
                top: Some(dark.clone()),
                left: Some(dark.clone()),
                bottom: Some(dark.clone()),
                right: Some(dark.clone()),
                inside_h: Some(nil.clone()),
                inside_v: Some(nil.clone()),
                ..CellBorders::default()
            }),
            ..Default::default()
        },
    );
    let style = TableStyle {
        id: "Grid4".into(),
        table_borders: Some(CellBorders {
            top: Some(light.clone()),
            left: Some(light.clone()),
            bottom: Some(light.clone()),
            right: Some(light.clone()),
            inside_h: Some(light.clone()),
            inside_v: Some(light.clone()),
            ..CellBorders::default()
        }),
        parts,
        ..Default::default()
    };
    let f = resolve_table_format(
        &grid_table(2, 3, Some("Grid4"), all_on()),
        &styles(vec![style]),
    );
    let head = &f.cell(0, 1).unwrap().borders;
    assert_eq!(head.top.as_ref(), Some(&dark));
    assert_eq!(head.bottom.as_ref(), Some(&dark));
    assert_eq!(
        head.left.as_ref(),
        Some(&nil),
        "insideV between header cells"
    );
    assert_eq!(f.cell(0, 0).unwrap().borders.left.as_ref(), Some(&dark));
    let body = &f.cell(1, 1).unwrap().borders;
    assert_eq!(
        body.top, None,
        "the body row's table insideH yields to the header's cell border"
    );
    assert_eq!(body.left.as_ref(), Some(&light));
    assert_eq!(body.bottom.as_ref(), Some(&light), "the table perimeter");
}

#[test]
fn vertical_merges_take_their_bottom_edge_from_the_last_row_they_cover() {
    let outer = stroke(4, [10, 0, 0, 255]);
    let inner = stroke(2, [0, 10, 0, 255]);
    let mut t = grid_table(3, 2, None, TableLook::default());
    t.props.borders = Some(CellBorders {
        bottom: Some(outer.clone()),
        inside_h: Some(inner.clone()),
        ..Default::default()
    });
    t.rows[1].cells[0].props.v_merge = VMergeRole::Restart;
    t.rows[2].cells[0].props.v_merge = VMergeRole::Continue;
    let f = resolve_table_format(&t, &HashMap::new());
    assert_eq!(f.cell(1, 0).unwrap().borders.bottom.as_ref(), Some(&outer));
    assert_eq!(f.cell(1, 1).unwrap().borders.bottom.as_ref(), Some(&inner));
}

#[test]
fn based_on_chains_fold_and_the_default_table_style_formats_unstyled_tables() {
    let mut base_parts = BTreeMap::new();
    base_parts.insert(
        TableRegion::FirstRow,
        TableStylePart {
            run: SpanStyle {
                bold: Some(true),
                color: Some([1, 2, 3, 255]),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let base = TableStyle {
        id: "Base".into(),
        is_default: true,
        row_band_size: Some(1),
        parts: base_parts,
        ..Default::default()
    };
    let mut child_parts = BTreeMap::new();
    child_parts.insert(
        TableRegion::FirstRow,
        TableStylePart {
            run: SpanStyle {
                color: Some([9, 9, 9, 255]),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let child = TableStyle {
        id: "Child".into(),
        based_on: Some("Base".into()),
        parts: child_parts,
        ..Default::default()
    };
    /* A cycle back to the child stops the walk. */
    let mut looped = base.clone();
    looped.based_on = Some("Child".into());
    let s = styles(vec![looped, child]);
    let folded = fold_table_style(&s, Some("Child")).expect("folded");
    let first = &folded.parts[&TableRegion::FirstRow].run;
    assert_eq!(first.bold, Some(true), "inherited from the parent");
    assert_eq!(first.color, Some([9, 9, 9, 255]), "the child wins");
    assert_eq!(folded.row_band_size, Some(1));
    /* No `<w:tblStyle>` (or an undefined one): the default table style. */
    let f = resolve_table_format(&grid_table(2, 1, None, all_on()), &s);
    assert_eq!(f.layer(0, 0).unwrap().run.bold, Some(true));
    let f = resolve_table_format(&grid_table(2, 1, Some("Missing"), all_on()), &s);
    assert_eq!(f.layer(0, 0).unwrap().run.bold, Some(true));
    assert!(f.layer(1, 0).is_none(), "the second row gets nothing");
}

/// The table level of the cascade: `defaults → table style → paragraph
/// style chain → direct` (§17.7.2) for runs and paragraphs; the model's
/// `recompute` never includes it.
#[test]
fn the_cascade_puts_the_table_layer_between_defaults_and_the_paragraph_style() {
    let mut pstyles = HashMap::new();
    pstyles.insert(
        "Normal".to_string(),
        ParagraphStyle {
            id: "Normal".into(),
            is_default: true,
            run: SpanStyle {
                italic: Some(true),
                color: Some([0, 0, 0, 255]),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let layer = TableCellLayer {
        para: ParaProperties {
            alignment: Some(Alignment::Center),
            line_height: Some(LineHeight::Auto { twips: 240 }),
            ..Default::default()
        },
        run: SpanStyle {
            bold: Some(true),
            color: Some([255, 255, 255, 255]),
            font_size: Some(9.0),
            ..Default::default()
        },
    };
    let defaults = SpanStyle {
        font_size: Some(11.0),
        bold: Some(false),
        ..Default::default()
    };
    let plain = StyleCascade::new(&pstyles);
    let cell = plain.in_table_cell(Some(&layer));
    let run = cell.run(&defaults, None);
    assert_eq!(run.bold, Some(true), "the layer over the defaults");
    assert_eq!(run.font_size, Some(9.0));
    assert_eq!(run.italic, Some(true), "the paragraph style on top");
    assert_eq!(
        run.color,
        Some([0, 0, 0, 255]),
        "a paragraph style value beats the table style's (ECMA order)"
    );
    assert_eq!(plain.run(&defaults, None).bold, Some(false));
    assert!(
        plain
            .in_table_cell(Some(&TableCellLayer::default()))
            .table_layer()
            .is_none()
    );

    let para_defaults = ParaProperties {
        line_height: Some(LineHeight::Auto { twips: 259 }),
        ..Default::default()
    };
    let mut para = Paragraph {
        direct_overrides: ParaProperties {
            alignment: Some(Alignment::End),
            ..Default::default()
        },
        ..Default::default()
    };
    plain.recompute(&mut para, &para_defaults);
    let model = para.props.clone();
    cell.recompute(&mut para, &para_defaults);
    assert_eq!(para.props, model, "recompute never bakes the table layer");
    assert_eq!(model.line_height, Some(LineHeight::Auto { twips: 259 }));
    /* An engine command that set a field on `props` alone (no shadow in
    `direct_overrides`) keeps it where the layer does not reach. */
    para.props.page_break_before = Some(true);
    let laid = cell
        .cell_props(&para, &para_defaults)
        .expect("the layer changes it");
    assert_eq!(laid.line_height, Some(LineHeight::Auto { twips: 240 }));
    assert_eq!(
        laid.alignment,
        Some(Alignment::End),
        "direct beats the layer"
    );
    assert_eq!(laid.page_break_before, Some(true));
    assert!(plain.cell_props(&para, &para_defaults).is_none());
    /* `para` = defaults → layer → chain. */
    assert_eq!(
        cell.para(&para_defaults, None).alignment,
        Some(Alignment::Center)
    );
}

#[test]
fn a_table_without_rows_or_styles_resolves_to_nothing() {
    let t = Table::default();
    let f = resolve_table_format(&t, &HashMap::new());
    assert!(f.rows.is_empty() && f.cell(0, 0).is_none() && f.layer(0, 0).is_none());
    let f = resolve_table_format(&grid_table(1, 1, None, all_on()), &HashMap::new());
    assert!(f.layer(0, 0).is_none());
    assert_eq!(f.cell(0, 0).unwrap().shading, None);
}

#[test]
fn table_region_names_parse() {
    for (name, region) in [
        ("wholeTable", TableRegion::WholeTable),
        ("firstRow", TableRegion::FirstRow),
        ("lastRow", TableRegion::LastRow),
        ("firstCol", TableRegion::FirstCol),
        ("lastCol", TableRegion::LastCol),
        ("band1Vert", TableRegion::Band1Vert),
        ("band2Vert", TableRegion::Band2Vert),
        ("band1Horz", TableRegion::Band1Horz),
        ("band2Horz", TableRegion::Band2Horz),
        ("neCell", TableRegion::NeCell),
        ("nwCell", TableRegion::NwCell),
        ("seCell", TableRegion::SeCell),
        ("swCell", TableRegion::SwCell),
    ] {
        assert_eq!(TableRegion::from_ooxml(name), Some(region));
    }
    assert_eq!(TableRegion::from_ooxml("diagonal"), None);
}

/* ---- Issue #725: cells minted into an existing table ------------------ */

/// A body document holding `table` at block 0.
fn doc_with(table: Table) -> DocumentTree {
    DocumentTree::from_blocks([Block::Table(table)])
}

fn table_at(doc: &DocumentTree) -> &Table {
    doc.blocks[0].as_table().expect("the table")
}

/// Issue #725 — a row, a column inserted into a table formatted by a
/// table STYLE (its cells carry no `<w:tcBorders>`) take no direct
/// borders: the style formats them like their neighbours. Before, every
/// new cell got `default_word_borders` (black, direct), which beat the
/// style's edges and was written on save.
#[test]
fn new_cells_in_a_styled_table_take_no_direct_borders() {
    let mut style = every_region_style();
    style.table_borders = Some(CellBorders {
        top: Some(stroke(4, [0x8E, 0xAA, 0xDB, 255])),
        left: Some(stroke(4, [0x8E, 0xAA, 0xDB, 255])),
        bottom: Some(stroke(4, [0x8E, 0xAA, 0xDB, 255])),
        right: Some(stroke(4, [0x8E, 0xAA, 0xDB, 255])),
        inside_h: Some(stroke(4, [0x8E, 0xAA, 0xDB, 255])),
        inside_v: Some(stroke(4, [0x8E, 0xAA, 0xDB, 255])),
        ..CellBorders::default()
    });
    let mut doc = doc_with(grid_table(3, 2, Some("All"), all_on()));
    doc.table_styles = styles(vec![style]).into();
    let path = BlockPath::top(0);

    let rows = doc.insert_row(path.clone(), 2);
    let t = table_at(&rows);
    assert_eq!(t.rows.len(), 4);
    for cell in &t.rows[2].cells {
        assert_eq!(cell.props.borders, None, "no direct borders");
        assert_eq!(cell.props.shading, None);
    }
    /* The resolver gives the new row the style's edges. */
    let f = rows.table_format(t);
    for c in 0..2 {
        let edge = f.cell(2, c).unwrap().borders.left.as_ref().unwrap();
        assert_eq!(edge.color, Some([0x8E, 0xAA, 0xDB, 255]), "cell (2,{c})");
    }

    let cols = doc.insert_column_beside(path, 0, true);
    let t = table_at(&cols);
    for row in &t.rows {
        assert_eq!(row.cells.len(), 3);
        assert_eq!(row.cells[1].props.borders, None, "no direct borders");
    }
}

/// Issue #725 — where the neighbour DOES carry direct cell formatting,
/// the new cell copies it (Word copies the row / column it inserts
/// beside): borders, shading, vertical alignment and margins — never its
/// span, merge role or width. A split restores cells formatted like the
/// cell it split. A table the editor inserts still gets Word's default
/// grid on every cell.
#[test]
fn new_cells_copy_their_neighbours_direct_cell_formatting() {
    let red = CellBorders {
        top: Some(stroke(8, [255, 0, 0, 255])),
        left: Some(stroke(8, [255, 0, 0, 255])),
        bottom: Some(stroke(8, [255, 0, 0, 255])),
        right: Some(stroke(8, [255, 0, 0, 255])),
        inside_h: None,
        inside_v: None,
        ..CellBorders::default()
    };
    let mut table = grid_table(2, 2, None, TableLook::default());
    for row in &mut table.rows {
        for cell in &mut row.cells {
            cell.props.borders = Some(red.clone());
            cell.props.shading = Some([0xEE, 0xEE, 0xEE, 255]);
            cell.props.v_align = VerticalAlign::Center;
            cell.props.width = Some(CellWidth::Dxa(1440));
        }
    }
    let doc = doc_with(table);
    let path = BlockPath::top(0);

    let rows = doc.insert_row(path.clone(), 2);
    let new = &table_at(&rows).rows[2].cells[0];
    assert_eq!(new.props.borders.as_ref(), Some(&red));
    assert_eq!(new.props.shading, Some([0xEE, 0xEE, 0xEE, 255]));
    assert_eq!(new.props.v_align, VerticalAlign::Center);
    /* Issue #864 — its own column's width, where the table's cells state
    theirs. */
    assert_eq!(
        new.props.width,
        Some(CellWidth::Dxa(table_at(&rows).grid[0])),
        "its own width"
    );

    let cols = doc.insert_column_beside(path.clone(), 1, true);
    let new = &table_at(&cols).rows[0].cells[2];
    assert_eq!(new.props.borders.as_ref(), Some(&red));
    assert_eq!(new.props.grid_span.max(1), 1, "one grid column");

    let merged = doc.merge_cells(path.clone(), 0, 0, 0, 1);
    let split = merged.split_cell(path.clone(), 0, 0);
    let row = &table_at(&split).rows[0];
    assert_eq!(row.cells.len(), 2);
    assert_eq!(
        row.cells[1].props.borders.as_ref(),
        Some(&red),
        "like the split cell"
    );
    assert_eq!(row.cells[1].props.v_merge, VMergeRole::None);

    let fresh = DocumentTree::from_blocks([Block::Paragraph(Paragraph::default())]).insert_table(
        BlockPath::top(0),
        2,
        2,
    );
    let at = fresh
        .blocks
        .iter()
        .position(|b| b.as_table().is_some())
        .expect("the inserted table");
    let grown = fresh.insert_row(BlockPath::top(at as u32), 2);
    let t = grown.blocks[at].as_table().unwrap();
    let format = grown.table_format(t);
    let (new, old) = (format.cell(2, 0).unwrap(), format.cell(1, 0).unwrap());
    assert!(new.borders.bottom.is_some());
    assert_eq!(
        new.borders, old.borders,
        "a new row of an editor-made table keeps its grid"
    );
}

/// Issues #356 × #679 — a restored snapshot's table styles are held to
/// the same bounds as every other style: a hostile part (a 1e9 pt run, a
/// 22 in+ indent, a 999-eighth border) and a hostile `<w:tblBorders>`
/// are each reported by the matching `first_*_beyond_bound` scan and
/// pulled back by `repair_bounds`, after which every scan holds and a
/// second repair moves nothing.
#[test]
fn a_restored_table_style_is_held_to_the_bounds() {
    let hostile = BorderStroke {
        size_eighth_pt: 999,
        ..stroke(4, [0, 0, 0, 255])
    };
    let mut part = TableStylePart::default();
    part.run.font_size = Some(1.0e9);
    part.para.indent.start_twips = 10_000_000;
    part.borders = Some(CellBorders {
        top: Some(hostile.clone()),
        ..Default::default()
    });
    let mut style = TableStyle {
        id: "Hostile".into(),
        table_borders: Some(CellBorders {
            left: Some(hostile),
            ..Default::default()
        }),
        ..Default::default()
    };
    style.parts.insert(TableRegion::FirstRow, part);
    let mut doc = doc_with(grid_table(2, 2, Some("Hostile"), all_on()));
    doc.table_styles = styles(vec![style]).into();

    assert!(first_font_size_beyond_bound(&doc).is_some());
    assert!(first_point_field_beyond_bound(&doc).is_some());
    assert!(first_border_beyond_bound(&doc).is_some());
    assert!(doc.repair_bounds() >= 4);
    assert_eq!(first_font_size_beyond_bound(&doc), None);
    assert_eq!(first_point_field_beyond_bound(&doc), None);
    assert_eq!(first_border_beyond_bound(&doc), None);
    assert_eq!(doc.repair_bounds(), 0, "idempotent");
}

/// Issues #356 × #731 — a table style's `<w:bidi>` feeds the cascade's
/// paragraph direction between the paragraph style chain (which wins)
/// and the paragraph defaults (which it beats), §17.7.2.
#[test]
fn the_table_layer_feeds_the_paragraph_direction() {
    let layer = TableCellLayer {
        para: ParaProperties {
            direction: Some(TextDirection::Rtl),
            ..Default::default()
        },
        ..Default::default()
    };
    let none = HashMap::new();
    assert_eq!(StyleCascade::new(&none).direction(None), None);
    assert_eq!(
        StyleCascade::new(&none)
            .in_table_cell(Some(&layer))
            .direction(None),
        Some(TextDirection::Rtl)
    );
    let ltr_defaults = ParaProperties {
        direction: Some(TextDirection::Ltr),
        ..Default::default()
    };
    assert_eq!(
        StyleCascade::new(&none)
            .with_paragraph_defaults(&ltr_defaults)
            .in_table_cell(Some(&layer))
            .direction(None),
        Some(TextDirection::Rtl),
        "the layer beats the paragraph defaults"
    );
    let mut ltr_style = HashMap::new();
    ltr_style.insert(
        "L".to_string(),
        ParagraphStyle {
            id: "L".into(),
            para: ltr_defaults.clone(),
            ..Default::default()
        },
    );
    assert_eq!(
        StyleCascade::new(&ltr_style)
            .in_table_cell(Some(&layer))
            .direction(Some("L")),
        Some(TextDirection::Ltr),
        "the paragraph style beats the layer"
    );
}
