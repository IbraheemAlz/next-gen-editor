//! Issue #1071 — what a table takes over from its last layout is what laying
//! it out makes.

use super::*;
use crate::kept_table::KeptTables;
use crate::nested_table_tests::{empty_sctx, test_fonts};
use crate::varied_documents::Rng;

const WORDS: [&str; 8] = [
    "a",
    "fox",
    "\u{645}\u{631}\u{62d}\u{628}\u{627}",
    "quick brown",
    "12,500",
    "widely",
    "to the",
    "margin",
];

fn text(rng: &mut Rng) -> String {
    let most = if rng.chance(20) { 14 } else { 2 };
    let words: Vec<&str> = (0..rng.below(most + 1))
        .map(|_| *rng.pick(&WORDS))
        .collect();
    words.join(" ")
}

fn paragraph(rng: &mut Rng) -> engine::Block {
    let mut props = engine::ParaProperties {
        alignment: *rng.pick(&[
            None,
            None,
            Some(EngineAlignment::Start),
            Some(EngineAlignment::Center),
            Some(EngineAlignment::End),
            Some(EngineAlignment::Justify),
        ]),
        ..Default::default()
    };
    if rng.chance(30) {
        props.direction = Some(engine::TextDirection::Rtl);
    }
    if rng.chance(8) {
        props.shading = Some([200, 220, 240, 255]);
    }
    if rng.chance(8) {
        props.indent.start_twips = 200;
    }
    engine::Block::Paragraph(engine::Paragraph {
        text: text(rng),
        props,
        ..Default::default()
    })
}

fn cell(rng: &mut Rng) -> engine::TableCell {
    let blocks = (0..1 + usize::from(rng.chance(15))).map(|_| paragraph(rng));
    let mut cell = engine::TableCell {
        blocks: blocks.collect(),
        ..Default::default()
    };
    if rng.chance(10) {
        cell.props.v_align = engine::VerticalAlign::Center;
    }
    if rng.chance(10) {
        cell.props.text = text_flow(rng);
    }
    cell
}

/// Issue #1061 — turned text, text that may not wrap, text that fills its cell.
fn text_flow(rng: &mut Rng) -> engine::CellTextFlow {
    let mut flow = engine::CellTextFlow::default();
    match rng.below(4) {
        0 => flow.direction = Some(engine::CellTextDirection::BtLr),
        1 => flow.direction = Some(engine::CellTextDirection::TbRl),
        2 => flow.no_wrap = Some(true),
        _ => flow.fit = Some(true),
    }
    flow
}

/// Issue #915 — a row that takes no room.
fn hidden_row(cols: usize) -> engine::TableRow {
    let mark = engine::SpanStyle {
        vanish: Some(true),
        ..Default::default()
    };
    let cell = engine::TableCell {
        blocks: vec![engine::Block::Paragraph(engine::Paragraph {
            mark_style: Some(Box::new(mark)),
            ..Default::default()
        })],
        ..Default::default()
    };
    engine::TableRow {
        cells: vec![cell; cols],
        ..Default::default()
    }
}

fn row(rng: &mut Rng, cols: usize) -> engine::TableRow {
    engine::TableRow {
        cells: (0..cols).map(|_| cell(rng)).collect(),
        ..Default::default()
    }
}

/// 2 to 4 columns, some rows merged; half of the tables say how wide their
/// columns are.
fn table(rng: &mut Rng, rows: usize) -> engine::Table {
    let cols = 2 + rng.below(3);
    let mut table = engine::Table {
        rows: (0..rows).map(|_| row(rng, cols)).collect(),
        ..Default::default()
    };
    if rng.chance(50) {
        table.grid = vec![9000 / cols as i32; cols];
        for cell in table.rows.iter_mut().flat_map(|r| &mut r.cells) {
            let twips = 9000 / cols as i32;
            cell.props.width = Some(engine::CellWidth::Dxa(twips));
        }
    }
    table.props.bidi_visual = rng.chance(30);
    if rng.chance(50) {
        merge(rng, &mut table);
    }
    table
}

/// Two or three rows become one in some column.
fn merge(rng: &mut Rng, table: &mut engine::Table) {
    let (first, many) = (rng.below(table.rows.len()), 2 + rng.below(2));
    let col = rng.below(table.rows[first].cells.len());
    for r in first..(first + many).min(table.rows.len()) {
        if let Some(cell) = table.rows[r].cells.get_mut(col) {
            cell.props.v_merge = match r == first {
                true => engine::VMergeRole::Restart,
                false => engine::VMergeRole::Continue,
            };
        }
    }
    table.heal_orphan_continuations();
}

/// One edit; what it was.
fn edit(rng: &mut Rng, table: &mut engine::Table) -> &'static str {
    let r = rng.below(table.rows.len());
    let cols = table.rows[0].cells.len();
    match rng.below(15) {
        0..=5 => {
            let cells = &mut table.rows[r].cells;
            let cell = rng.below(cells.len());
            if let Some(engine::Block::Paragraph(p)) = cells[cell].blocks.first_mut() {
                let more = *rng.pick(&["i", "mm", " fox", "\u{628}"]);
                p.text.push_str(more);
            }
            "typed"
        }
        6 => {
            let cell = rng.below(table.rows[r].cells.len());
            table.rows[r].cells[cell].blocks = vec![paragraph(rng)];
            "another cell"
        }
        7 => {
            let new = row(rng, cols);
            table.rows.insert(r, new);
            table.heal_orphan_continuations();
            "a row more"
        }
        8 if table.rows.len() > 6 => {
            table.rows.remove(r);
            table.heal_orphan_continuations();
            "a row less"
        }
        9 => {
            merge(rng, table);
            "a merge"
        }
        10 => {
            let twips = 300 + 200 * rng.below(4) as i32;
            table.rows[r].props.height = Some(engine::RowHeight::AtLeast { twips });
            "a height"
        }
        12 => {
            let cell = rng.below(table.rows[r].cells.len());
            table.rows[r].cells[cell].props.text = text_flow(rng);
            "the way text runs"
        }
        13 => {
            let places = [
                None,
                Some(EngineAlignment::Center),
                Some(EngineAlignment::End),
            ];
            table.rows[r].props.alignment = *rng.pick(&places);
            "the place of a row"
        }
        14 if rng.chance(50) => {
            table.rows.insert(r, hidden_row(cols));
            table.heal_orphan_continuations();
            "a row that hides"
        }
        11 if rng.chance(30) => {
            table.props.bidi_visual = !table.props.bidi_visual;
            "the direction"
        }
        _ => "nothing",
    }
}

struct Bench {
    fonts: FontStack,
    cfg: RenderConfig,
}

impl Bench {
    fn new() -> Self {
        let cfg = RenderConfig {
            font_id: "test-latin".to_string(),
            base_direction: ShapingDirection::Ltr,
            px_size: 12.0,
            line_height: 16.0,
            alignment: Alignment::Start,
            scale: 1.0,
            base_scale: 1.0,
            zoom: 1.0,
        };
        Self {
            fonts: test_fonts(),
            cfg,
        }
    }

    /// The table, and how many rows were laid out for it.
    fn lay_out(
        &self,
        kept: &mut KeptTables,
        cache: &std::cell::RefCell<LayoutCache>,
        table: &engine::Table,
    ) -> (TableBox, usize) {
        self.lay_out_in(450.0, kept, cache, table)
    }

    /// The same in a column `width` wide.
    fn lay_out_in(
        &self,
        width: f32,
        kept: &mut KeptTables,
        cache: &std::cell::RefCell<LayoutCache>,
        table: &engine::Table,
    ) -> (TableBox, usize) {
        let mut cache = cache.borrow_mut();
        let mut tl = TableLayout::new(&self.fonts, &self.cfg, 1.0, empty_sctx(), &mut cache);
        ROWS_LAID_OUT.with(|n| n.set(0));
        let laid = kept.lay_out(&mut tl, table, width, &mut 7);
        (laid, ROWS_LAID_OUT.with(std::cell::Cell::get))
    }
}

#[test]
fn a_table_taken_over_is_the_table_laid_out() {
    let _strict = StrictLayoutNotes::on();
    let bench = Bench::new();
    let seeds = std::env::var("SEEDS").ok().and_then(|n| n.parse().ok());
    for seed in 0..seeds.unwrap_or(12) {
        let rng = &mut Rng::new(seed + 1);
        let rows = 8 + rng.below(12);
        let mut table = table(rng, rows);
        let (mut kept, cache) = (KeptTables::default(), new_layout_cache());
        bench.lay_out(&mut kept, &cache, &table);
        for step in 0..30 {
            let what = edit(rng, &mut table);
            let (quick, _) = bench.lay_out(&mut kept, &cache, &table);
            let (full, _) = bench.lay_out(&mut KeptTables::default(), &new_layout_cache(), &table);
            assert_eq!(
                quick.columns, full.columns,
                "seed {seed} step {step}: {what}"
            );
            for (i, (a, b)) in quick.rows.iter().zip(&full.rows).enumerate() {
                assert!(
                    a == b,
                    "seed {seed} step {step}: {what}: row {i}\n{a:#?}\n{b:#?}"
                );
            }
            assert!(quick == full, "seed {seed} step {step}: {what}");
        }
    }
}

/// A letter costs its row, one row that is checked, and nothing else: also
/// where it makes every column a little wider or narrower.
#[test]
fn a_letter_lays_its_own_row_out() {
    let bench = Bench::new();
    for stated in [true, false] {
        let mut table = engine::Table {
            rows: (0..400)
                .map(|r| engine::TableRow {
                    cells: [format!("{r}"), format!("fox {}", r % 9), "12,500".into()]
                        .map(|text| engine::TableCell {
                            blocks: vec![engine::Block::Paragraph(engine::Paragraph {
                                text,
                                ..Default::default()
                            })],
                            ..Default::default()
                        })
                        .to_vec(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        if stated {
            table.grid = vec![3000; 3];
            for cell in table.rows.iter_mut().flat_map(|r| &mut r.cells) {
                cell.props.width = Some(engine::CellWidth::Dxa(3000));
            }
        }
        let (mut kept, cache) = (KeptTables::default(), new_layout_cache());
        let (first, rows) = bench.lay_out(&mut kept, &cache, &table);
        assert_eq!(rows, 400);
        let mut columns = first.columns;
        for letter in "widely typed".chars() {
            if let engine::Block::Paragraph(p) = &mut table.rows[200].cells[1].blocks[0] {
                p.text.push(letter);
            }
            let (quick, rows) = bench.lay_out(&mut kept, &cache, &table);
            assert_eq!(rows, 2, "widths stated: {stated}");
            assert_eq!(quick.columns == columns, stated);
            columns = quick.columns;
        }
    }
}

/// A table of 40 rows, none of which another one has.
fn version(n: usize) -> engine::Table {
    let row = |r: usize| engine::TableRow {
        cells: vec![engine::TableCell {
            blocks: vec![engine::Block::Paragraph(engine::Paragraph {
                text: format!("version {n:02} row {r:02}"),
                ..Default::default()
            })],
            ..Default::default()
        }],
        ..Default::default()
    };
    engine::Table {
        rows: (0..40).map(row).collect(),
        ..Default::default()
    }
}

/// A document of these tables: with their very rows.
fn document_of(tables: &[engine::Table]) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    let blocks: Vec<_> = tables.iter().cloned().map(engine::Block::Table).collect();
    doc.blocks = blocks.into();
    doc
}

/// Issue #1411 — a command that changes every row leaves a whole version
/// behind. The old ones go once all weigh too much; the one on the pages
/// stays, whatever it weighs.
#[test]
fn the_versions_of_a_long_table_weigh_no_more_than_they_may() {
    let bench = Bench::new();
    let cache = new_layout_cache();
    let mut alone = KeptTables::default();
    let (laid, _) = bench.lay_out(&mut alone, &cache, &version(0));
    let one = alone.bytes();
    let rows: usize = laid.rows.iter().map(table_cache::row_box_bytes).sum();
    assert_eq!(one, rows);

    let most = 3 * one + one / 2;
    let mut kept = KeptTables::weighing(most);
    for n in 0..16 {
        let table = [version(n)];
        kept = kept.next_layout(&document_of(&table));
        bench.lay_out(&mut kept, &cache, &table[0]);
        let bytes = kept.bytes();
        assert!(
            (one..=most).contains(&bytes),
            "version {n}: {bytes}, one: {one}"
        );
    }
    assert!(kept.bytes() > 2 * one, "there is room for more than one");

    /* Too heavy by itself: a letter costs its row and the one checked all the
    same, and the weight follows it. */
    let mut kept = KeptTables::weighing(0);
    let mut table = version(0);
    bench.lay_out(&mut kept, &cache, &table);
    for letters in 1..4 {
        if let engine::Block::Paragraph(p) = &mut table.rows[20].cells[0].blocks[0] {
            p.text.push('x');
        }
        kept = kept.next_layout(&document_of(std::slice::from_ref(&table)));
        let (laid, rows) = bench.lay_out(&mut kept, &cache, &table);
        assert_eq!(rows, 2, "{letters} letters");
        let all: usize = laid.rows.iter().map(table_cache::row_box_bytes).sum();
        assert_eq!(kept.bytes(), all, "{letters} letters");
    }
}

/// Issues #1071 / #1411 — nothing of a document's own tables goes, however many
/// or heavy they are: a line more in front of them moves all of them, and none
/// is laid out as a whole for it. What a command left behind goes.
#[test]
fn all_long_tables_of_one_document_are_taken_over() {
    let bench = Bench::new();
    for (most, count) in [(1, 4), (usize::MAX, 20)] {
        let cache = new_layout_cache();
        let mut kept = KeptTables::weighing(most);
        let mut tables: Vec<engine::Table> = (0..count).map(version).collect();
        for layout in 0..3 {
            kept = kept.next_layout(&document_of(&tables));
            for (i, table) in tables.iter().enumerate() {
                let (_, rows) = bench.lay_out(&mut kept, &cache, table);
                let whole = rows >= table.rows.len();
                assert_eq!(
                    whole,
                    layout == 0,
                    "layout {layout}, {i} of {count}: {rows}"
                );
            }
        }

        /* Every row of one is another one; then all stand in a column of
        another width. */
        tables[1] = version(99);
        for width in [450.0, 300.0] {
            kept = kept.next_layout(&document_of(&tables));
            let mut all = 0;
            for table in &tables {
                let (laid, _) = bench.lay_out_in(width, &mut kept, &cache, table);
                all += laid
                    .rows
                    .iter()
                    .map(table_cache::row_box_bytes)
                    .sum::<usize>();
            }
            assert_eq!(kept.bytes(), all, "{count} tables, {width} wide");
        }
    }
}
