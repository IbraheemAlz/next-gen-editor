//! Issue #864 — the table tools through `Engine::apply`, over a laid-out
//! document: styles and options, the properties read-back, distribute,
//! AutoFit, sort, the crash-recovery journal, header tables.

use super::page_decor_tests::decor_engine;
use super::*;

pub(crate) fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

pub(crate) fn run(e: &mut Engine, cmd: Command) -> Event {
    let name = format!("{cmd:?}");
    let evt = block_on(e.apply(cmd));
    /* A never-painted headless engine answers `NotReady` for the reply's
    geometry; the edit is in. */
    if let Event::Error { kind, message, .. } = &evt {
        assert_eq!(
            *kind,
            Some(bridge::ErrorKind::NotReady),
            "{name}: {message}"
        );
    }
    evt
}

pub(crate) fn path() -> BridgeBlockPath {
    BridgeBlockPath {
        steps: vec![BridgePathStep::Block { idx: 0 }],
    }
}

pub(crate) fn in_cell(row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 0 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

pub(crate) fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    run(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start,
                end: end.clone(),
            },
            caret: end,
        },
    );
}

/// A 3 x 3 table with `texts` in its first column, the caret in it.
pub(crate) fn engine(texts: [&str; 3]) -> Engine {
    let mut doc = in_word_2013_mode(DocumentTree::from_text("after"));
    doc = doc.insert_table(EngineBlockPath::top(0), 3, 3);
    for (row, text) in texts.iter().enumerate() {
        doc = doc.insert_text(to_engine_pos(in_cell(row as u32, 0, 0)), text);
    }
    let bytes = format_docx::save_docx(&doc).expect("save");
    let mut e = decor_engine(&bytes);
    select(&mut e, in_cell(0, 0, 0), in_cell(0, 0, 0));
    e
}

pub(crate) fn table(e: &Engine) -> engine::Table {
    e.undo.current().blocks[0].as_table().unwrap().clone()
}

pub(crate) fn report(e: &mut Engine) -> bridge::TablePropertiesReport {
    match run(e, Command::GetTableProperties) {
        Event::TableProperties { table: Some(t) } => t,
        other => panic!("{other:?}"),
    }
}

fn depth(e: &Engine) -> u32 {
    e.undo.depth()
}

#[test]
fn a_style_from_the_gallery_is_one_step_and_its_options_another() {
    let mut e = engine(["a", "b", "c"]);
    let Event::TableStyleGallery {
        swatches, tiles, ..
    } = run(&mut e, Command::GetTableStyleGallery { accent: Some(1) })
    else {
        panic!("no gallery")
    };
    assert_eq!(swatches.len(), 7);
    assert_eq!(swatches[1], "#156082");
    let tile = tiles.iter().find(|t| t.id == "GridTable4-Accent1").unwrap();
    assert_eq!(tile.name, "Grid Table 4 Accent 1");
    assert_eq!(tile.cells.len(), 25);
    assert_eq!(tile.cells[0].fill.as_deref(), Some("#156082"));
    assert_eq!(tile.cells[0].text.as_deref(), Some("#FFFFFF"));
    assert!(tile.cells[0].bold);

    let before = depth(&e);
    let apply = Command::ApplyTableStyle {
        table_path: path(),
        style_id: Some("GridTable4-Accent1".into()),
    };
    run(&mut e, apply.clone());
    assert_eq!(depth(&e), before + 1);
    run(&mut e, apply);
    assert_eq!(depth(&e), before + 1, "the same style again is no step");
    let now = report(&mut e);
    assert_eq!(now.style_id.as_deref(), Some("GridTable4-Accent1"));
    assert!(now.style_options.header_row && now.style_options.banded_rows);
    let off = bridge::TableStyleOptions {
        header_row: false,
        ..now.style_options
    };
    let options = Command::SetTableProperties {
        table_path: path(),
        patch: bridge::TablePropertiesPatch {
            style_options: Some(off),
            ..Default::default()
        },
    };
    run(&mut e, options.clone());
    run(&mut e, options);
    assert_eq!(depth(&e), before + 2);
    assert_eq!(report(&mut e).style_options, off);
    run(&mut e, Command::Undo);
    run(&mut e, Command::Undo);
    assert_eq!(report(&mut e).style_id.as_deref(), Some("TableGrid"));

    let refused = block_on(e.apply(Command::ApplyTableStyle {
        table_path: path(),
        style_id: Some("NoSuchStyle".into()),
    }));
    assert!(matches!(
        refused,
        Event::Error {
            kind: Some(bridge::ErrorKind::NoSuchTarget),
            ..
        }
    ));
}

/// A table styled in a header takes the style definition with it: the
/// story's tree is a synthetic one, and what it defines is carried back.
fn enter_header(e: &mut Engine) {
    run(
        e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert!(e.story_active());
}

/// An engine over `text` alone, as a new document or a file that never held a
/// table: it defines no table style.
fn plain_engine(text: &str) -> Engine {
    let doc = in_word_2013_mode(DocumentTree::from_text(text));
    let bytes = format_docx::save_docx(&doc).expect("save");
    let mut e = decor_engine(&bytes);
    assert!(e.undo.current().table_styles.is_empty());
    let start = to_bridge_pos(EnginePos {
        path: EngineBlockPath::top(0),
        offset: 0,
    });
    select(&mut e, start.clone(), start);
    e
}

/// Whether the first cell of `table` is painted with a line on every side.
fn lined(doc: &DocumentTree, table: &engine::Table) -> bool {
    let format = doc.table_format(table);
    let edges = &format.cell(0, 0).expect("a first cell").borders;
    [&edges.top, &edges.left, &edges.bottom, &edges.right]
        .into_iter()
        .all(|edge| {
            edge.as_ref()
                .is_some_and(|s| s.style != engine::BorderStyle::None)
        })
}

fn first_table<'a>(blocks: impl IntoIterator<Item = &'a engine::Block>) -> engine::Table {
    blocks
        .into_iter()
        .find_map(|b| match b {
            engine::Block::Table(t) => Some(t.clone()),
            engine::Block::Paragraph(_) => None,
        })
        .expect("a table")
}

fn saved(e: &Engine) -> DocumentTree {
    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    format_docx::read_docx(&bytes).expect("reopen").document
}

/// A header is edited as a tree of its own: what it does not hold is still
/// the document's. (Centring one header line took the lines, the shading and
/// the fonts of every table style from the page and from the saved file.)
#[test]
fn a_command_in_a_header_leaves_the_body_tables_their_lines() {
    let mut e = plain_engine("body");
    run(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
    assert!(lined(e.undo.current(), &table(&e)));
    enter_header(&mut e);
    let at = |offset| {
        to_bridge_pos(EnginePos {
            path: EngineBlockPath::top(0),
            offset,
        })
    };
    run(
        &mut e,
        Command::InsertText {
            at: None,
            text: "head".into(),
        },
    );
    let head = BridgeLogicalRange {
        start: at(0),
        end: at(4),
    };
    for cmd in [
        Command::SetParagraphAlign {
            range: Some(head.clone()),
            align: BridgeAlignment::Center,
        },
        Command::ApplyFormatting {
            range: Some(head),
            attrs: TextAttrsPatch {
                bold: Some(true),
                ..Default::default()
            },
        },
        Command::InsertTableAtCaret { rows: 1, cols: 1 },
    ] {
        let name = format!("{cmd:?}");
        let before = depth(&e);
        run(&mut e, cmd);
        assert_eq!(depth(&e), before + 1, "{name}");
        assert!(lined(e.undo.current(), &table(&e)), "{name}");
    }
    let file = saved(&e);
    assert!(lined(&file, &first_table(&file.blocks)));
}

/// The other way round: the style a table inserted in a header needs is the
/// document's from then on, on the page and in the file.
#[test]
fn a_table_inserted_in_a_header_has_lines_and_is_saved_with_them() {
    let mut e = plain_engine("body");
    enter_header(&mut e);
    run(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
    let of_header = |doc: &DocumentTree| lined(doc, &first_table(doc.headers.values().flatten()));
    assert!(of_header(e.undo.current()));
    assert!(of_header(&saved(&e)));
}

/// Issue #809 — a table in a header has the width of the header, not of a
/// default A4 page: when it is inserted, and when a command measures it.
/// (A table as wide as a landscape page lost a third of its width to "Fixed
/// column width".) So the same commands give the same columns as in the body.
#[test]
fn a_header_table_is_as_wide_as_its_landscape_page() {
    let mut doc = in_word_2013_mode(DocumentTree::from_text("body"));
    let page = &mut doc.body_section.geometry;
    (page.width, page.height) = (page.height, page.width);
    let room = (page.content_width() * 20.0) as i32;
    let bytes = format_docx::save_docx(&doc).expect("save");
    let [body, header] = [false, true].map(|in_header| {
        let mut e = decor_engine(&bytes);
        if in_header {
            enter_header(&mut e);
        } else {
            select(&mut e, bpos_top(0, 0), bpos_top(0, 0));
        }
        let columns = |e: &Engine| {
            let doc = e.undo.current();
            if in_header {
                first_table(doc.headers.values().flatten()).grid
            } else {
                first_table(doc.blocks.iter()).grid
            }
        };
        run(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 3 });
        let mut seen = vec![columns(&e)];
        for mode in [bridge::TableAutoFit::Window, bridge::TableAutoFit::Fixed] {
            let table_path = report(&mut e).table_path;
            let before = depth(&e);
            run(
                &mut e,
                Command::AutoFitTable {
                    table_path,
                    mode,
                    measured: Vec::new(),
                },
            );
            assert_eq!(depth(&e), before + 1, "{mode:?}");
            seen.push(columns(&e));
        }
        seen
    });
    assert_eq!(header, body);
    for grid in body {
        /* Fixed: the outer lines (half a point) stand inside the room. */
        let width: i32 = grid.iter().sum();
        assert!((width - room).abs() <= 12, "{width} of {room}");
    }
}

#[test]
fn a_header_table_brings_its_style_into_the_document() {
    let mut e = engine(["a", "b", "c"]);
    enter_header(&mut e);
    run(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
    let table_path = report(&mut e).table_path;
    run(
        &mut e,
        Command::ApplyTableStyle {
            table_path,
            style_id: Some("ListTable3-Accent2".into()),
        },
    );
    assert_eq!(
        report(&mut e).style_id.as_deref(),
        Some("ListTable3-Accent2")
    );
    let doc = e.undo.current();
    assert!(doc.table_styles.contains_key("ListTable3-Accent2"));
    assert!(doc.table_styles.contains_key("TableGrid"));
    assert!(doc.styles_dirty);
}

#[test]
fn the_dialog_reads_the_selection_and_one_ok_is_one_step() {
    let mut e = engine(["a", "b", "c"]);
    select(&mut e, in_cell(0, 0, 0), in_cell(1, 0, 1));
    let shown = report(&mut e);
    assert_eq!((shown.from_row, shown.to_row), (0, 1));
    assert_eq!((shown.row_count, shown.column_count), (3, 3));
    assert!(shown.row_height_shown_pt.unwrap() > 10.0);
    let width = shown.column_width_shown_pt.unwrap();
    assert!((width - 150.45).abs() < 0.2, "{width}");
    let before = depth(&e);
    run(
        &mut e,
        Command::SetTableProperties {
            table_path: path(),
            patch: bridge::TablePropertiesPatch {
                alignment: Some(bridge::TableAlignment::Center),
                rows: Some(bridge::TableRowsPatch {
                    from: 0,
                    to: 0,
                    header: Some(true),
                    height: Some(bridge::TableRowHeight::Exactly { points: 30.0 }),
                    ..Default::default()
                }),
                columns: Some(bridge::TableColumnsPatch {
                    from: 0,
                    to: 0,
                    width: Some(bridge::TableWidth::Points { points: 72.0 }),
                }),
                cells: Some(bridge::TableCellsPatch {
                    from_row: 0,
                    from_col: 0,
                    to_row: 0,
                    to_col: 2,
                    vertical: Some(bridge::CellVerticalAlignment::Center),
                    horizontal: Some(BridgeAlignment::End),
                    ..Default::default()
                }),
                ..Default::default()
            },
        },
    );
    assert_eq!(depth(&e), before + 1);
    let shown = report(&mut e);
    assert_eq!(shown.alignment, bridge::TableAlignment::Center);
    assert_eq!(shown.header, None, "mixed");
    assert_eq!(shown.header_rows, 1);
    assert_eq!(shown.vertical, None, "mixed");
    /* An autofit table with stated widths is laid out at them (#625). */
    assert_eq!(shown.column_width_shown_pt, Some(72.0));
    assert_eq!(
        table(&e).rows[0].cells[2].blocks[0]
            .as_paragraph()
            .unwrap()
            .props
            .alignment,
        Some(engine::Alignment::End)
    );
    let refused = block_on(e.apply(Command::SetTableProperties {
        table_path: path(),
        patch: bridge::TablePropertiesPatch {
            width: Some(bridge::TableWidth::Points { points: 9000.0 }),
            ..Default::default()
        },
    }));
    assert!(matches!(
        refused,
        Event::Error {
            kind: Some(bridge::ErrorKind::OutOfRange),
            ..
        }
    ));
}

/// "Distribute" makes what is on the PAGE even, and a replay — which has no
/// layout — ends with the same document.
#[test]
fn distributed_columns_and_rows_look_even_and_replay_the_same() {
    let mut e = engine([
        "one two three four five six seven eight nine ten eleven twelve thirteen fourteen",
        "b",
        "c",
    ]);
    run(
        &mut e,
        Command::SetTableProperties {
            table_path: path(),
            patch: bridge::TablePropertiesPatch {
                columns: Some(bridge::TableColumnsPatch {
                    from: 0,
                    to: 0,
                    width: Some(bridge::TableWidth::Points { points: 60.0 }),
                }),
                ..Default::default()
            },
        },
    );
    let start = e.undo.current().clone();
    let commands = [
        Command::DistributeTable {
            table_path: path(),
            axis: bridge::TableAxis::Columns,
            from: 0,
            to: 2,
            measured: Vec::new(),
        },
        Command::DistributeTable {
            table_path: path(),
            axis: bridge::TableAxis::Rows,
            from: 0,
            to: 2,
            measured: Vec::new(),
        },
        Command::AutoFitTable {
            table_path: path(),
            mode: bridge::TableAutoFit::Fixed,
            measured: Vec::new(),
        },
    ];
    let mut journal = Vec::new();
    for cmd in commands {
        let evt = run(&mut e, cmd.clone());
        journal.push(e.journal_entry_for(&cmd, !matches!(evt, Event::Error { .. })));
        let doc = e.undo.current();
        let (rows, columns) = e
            .measure_table(doc, &EngineBlockPath::top(0))
            .expect("laid out");
        let spread = |v: &Vec<i32>| v.iter().max().unwrap() - v.iter().min().unwrap();
        assert!(spread(&columns) <= 1, "{cmd:?}: {columns:?}");
        if !matches!(
            cmd,
            Command::DistributeTable {
                axis: bridge::TableAxis::Columns,
                ..
            }
        ) {
            assert!(spread(&rows) <= 1, "{cmd:?}: {rows:?}");
        }
    }
    let live = table(&e);
    let mut replayed = assemble_engine(None, None);
    replayed.undo = UndoStack::new(start, 100);
    replayed.selection = e.selection.clone();
    for cmd in journal {
        run(&mut replayed, cmd);
    }
    let again = table(&replayed);
    assert_eq!(again.grid, live.grid);
    assert_eq!(again.props, live.props);
    for (a, b) in again.rows.iter().zip(&live.rows) {
        assert_eq!(a.props, b.props);
        assert!(
            a.cells
                .iter()
                .zip(&b.cells)
                .all(|(a, b)| a.props == b.props)
        );
    }
}

/// The `a3` of an Arabic Word IS the gallery's Table Grid: one tile, drawn
/// as the document has it, that the table's own style matches.
#[test]
fn the_gallery_shows_the_documents_own_builtins() {
    let mut e = decor_engine(&format_docx::test_fixtures::localized_table_grid_docx());
    let mut cell = in_cell(0, 0, 0);
    cell.path.steps[0] = BridgePathStep::Block { idx: 1 };
    select(&mut e, cell.clone(), cell);
    let style = report(&mut e).style_id;
    assert_eq!(style.as_deref(), Some("a3"));
    let Event::TableStyleGallery { tiles, .. } =
        run(&mut e, Command::GetTableStyleGallery { accent: None })
    else {
        panic!("no gallery")
    };
    let grids: Vec<_> = tiles.iter().filter(|t| t.name == "Table Grid").collect();
    assert_eq!(grids.len(), 1);
    assert_eq!(grids[0].id, "a3");
    assert!(grids[0].cells[0].top.is_some(), "with its lines");
}

/// `<w:trHeight>` counts a row without its top border: measured with it, the
/// rows grew by the border on every press.
#[test]
fn distributing_even_rows_again_changes_nothing() {
    let mut e = engine(["a", "b", "c"]);
    let distribute = Command::DistributeTable {
        table_path: path(),
        axis: bridge::TableAxis::Rows,
        from: 0,
        to: 2,
        measured: Vec::new(),
    };
    let shown = report(&mut e).row_height_shown_pt;
    let before = depth(&e);
    run(&mut e, distribute.clone());
    assert_eq!(depth(&e), before + 1);
    assert_eq!(report(&mut e).row_height_shown_pt, shown, "as high as ever");
    run(&mut e, distribute);
    assert_eq!(depth(&e), before + 1, "even rows are even");
}

#[test]
fn a_table_sorts_and_a_merged_one_is_refused() {
    let mut e = engine(["pear", "Apple", "fig"]);
    let sort = Command::SortTable {
        table_path: path(),
        from: 0,
        to: 2,
        keys: vec![bridge::TableSortKey::default()],
        header: false,
    };
    run(&mut e, sort.clone());
    let first: Vec<String> = table(&e)
        .rows
        .iter()
        .map(|r| r.cells[0].blocks[0].as_paragraph().unwrap().text.clone())
        .collect();
    assert_eq!(first, ["Apple", "fig", "pear"]);
    assert!(report(&mut e).sortable);
    run(
        &mut e,
        Command::MergeCells {
            table_path: path(),
            from_row: 0,
            from_col: 1,
            to_row: 1,
            to_col: 1,
        },
    );
    assert!(!report(&mut e).sortable);
    assert!(matches!(
        block_on(e.apply(sort)),
        Event::Error {
            kind: Some(bridge::ErrorKind::UnsupportedHere),
            ..
        }
    ));
}

/// Issue #864 — the widths a table states decide its columns: a stated
/// column keeps its width beside a wordy one, an `auto` column follows its
/// text, and a table whose cells all say `auto` is not stretched.
#[test]
fn stated_widths_decide_an_autofit_table() {
    let mut e = engine(["a", "b", "c"]);
    run(
        &mut e,
        Command::AutoFitTable {
            table_path: path(),
            mode: bridge::TableAutoFit::Contents,
            measured: Vec::new(),
        },
    );
    let narrow = report(&mut e).width_shown_pt.unwrap();
    assert!(narrow < 60.0, "fits its letters: {narrow}");
    run(
        &mut e,
        Command::AutoFitTable {
            table_path: path(),
            mode: bridge::TableAutoFit::Window,
            measured: Vec::new(),
        },
    );
    let wide = report(&mut e).width_shown_pt.unwrap();
    /* The table's outer lines stand at the margins, so its columns share
    the text width less half a line at each side: Word's own A4 table is
    9016 twips wide in 9026 (issue #875). */
    assert!((wide - 450.8).abs() < 0.1, "the text width: {wide}");
    run(
        &mut e,
        Command::SetTableProperties {
            table_path: path(),
            patch: bridge::TablePropertiesPatch {
                width: Some(bridge::TableWidth::Percent { percent: 50.0 }),
                ..Default::default()
            },
        },
    );
    let half = report(&mut e).width_shown_pt.unwrap();
    assert!((half - wide / 2.0).abs() < 0.5, "{half}");
}

/// Issue #625 — a table inserted into a cell it fits moves no outer column.
/// An inserted table states the width of every column, and a save keeps
/// them.
#[test]
fn a_nested_table_that_fits_moves_no_outer_column() {
    let columns = |e: &Engine| {
        let doc = e.undo.current();
        e.measure_table(doc, &EngineBlockPath::top(0))
            .expect("laid out")
            .1
    };
    let widths = |e: &Engine| -> Vec<Option<engine::CellWidth>> {
        let rows = table(e).rows;
        rows.iter()
            .flat_map(|r| r.cells.iter().map(|c| c.props.width))
            .collect()
    };
    let mut e = engine(["a1", "a2", "a3"]);
    let before = columns(&e);
    select(&mut e, in_cell(1, 1, 0), in_cell(1, 1, 0));
    run(&mut e, Command::InsertTableAtCaret { rows: 3, cols: 3 });
    assert!(
        table(&e).rows[1].cells[1]
            .blocks
            .iter()
            .any(|b| b.as_table().is_some()),
        "the second table is in the cell"
    );
    assert_eq!(columns(&e), before);
    assert!(
        widths(&e)
            .iter()
            .all(|w| matches!(w, Some(engine::CellWidth::Dxa(_))))
    );
    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    let reopened = decor_engine(&bytes);
    assert_eq!(widths(&reopened), widths(&e));
    assert_eq!(columns(&reopened), before);
}

/// The lines of a table the editor inserts come from "Table Grid": the
/// cell dialog shows them, and taking one off takes it off the cell.
#[test]
fn the_cell_borders_read_back_are_the_ones_the_cell_shows() {
    let mut e = engine(["a", "b", "c"]);
    let shown = |e: &mut Engine| {
        select(e, in_cell(0, 0, 0), in_cell(0, 0, 0));
        match e.selection_changed() {
            Event::SelectionChanged {
                cell_properties: Some(p),
                ..
            } => p.borders,
            other => panic!("{other:?}"),
        }
    };
    let text = |b: &bridge::BridgeCellBorders| format!("{b:?}");
    let lines = shown(&mut e);
    for edge in [&lines.top, &lines.left, &lines.bottom, &lines.right] {
        assert_eq!(edge.as_ref().unwrap().size_eighth_pt, 4);
    }
    let set = |borders: &bridge::BridgeCellBorders| Command::SetCellBorders {
        table_path: path(),
        row: 0,
        col: 0,
        borders: borders.clone(),
    };
    let before = depth(&e);
    run(&mut e, set(&lines));
    assert_eq!(depth(&e), before, "applied as it looks: no step");

    let no_left = bridge::BridgeCellBorders {
        left: None,
        ..lines.clone()
    };
    run(&mut e, set(&no_left));
    assert_eq!(depth(&e), before + 1);
    assert_eq!(text(&shown(&mut e)), text(&no_left));
    let doc = e.undo.current();
    let format = doc.table_format(&table(&e));
    let painted = &format.cell(0, 0).unwrap().borders;
    let drawn = |s: &Option<engine::BorderStroke>| {
        s.as_ref()
            .is_some_and(|s| s.style != engine::BorderStyle::None)
    };
    assert!(!drawn(&painted.left) && drawn(&painted.top) && drawn(&painted.right));

    /* The file says so too. */
    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    let mut again = decor_engine(&bytes);
    assert_eq!(text(&shown(&mut again)), text(&no_left));
    run(&mut e, Command::Undo);
    assert_eq!(text(&shown(&mut e)), text(&lines));
}
