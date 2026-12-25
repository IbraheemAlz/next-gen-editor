//! Issue #836 — the look a table's style gives the text in its cells crosses
//! the clipboard: a document without the style keeps it, one that has the
//! style gets it from there.

use super::*;
use engine::{Block, BlockPath, Paragraph, PathStep, StyleRun, Table};
use format_docx::test_fixtures::{BANDED_TABLE_ROWS, banded_table_style_docx};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

fn engine_with(doc: DocumentTree) -> Engine {
    Engine::new_headless(doc)
}

fn empty() -> DocumentTree {
    DocumentTree::from_blocks(vec![Block::Paragraph(Paragraph::default())])
}

fn banded() -> DocumentTree {
    format_docx::read_docx(&banded_table_style_docx())
        .expect("read")
        .document
}

fn cell(table: u32, row: u32, col: u32) -> BlockPath {
    BlockPath {
        steps: vec![
            PathStep::Block(table),
            PathStep::Cell { row, col },
            PathStep::Block(0),
        ],
    }
}

fn pos(table: u32, row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: table },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

/// The paragraph at the top of the cell `(0, col)` of the table `at`.
fn header_mut(doc: &mut DocumentTree, at: u32, col: usize) -> &mut Paragraph {
    let Some(Block::Table(t)) = doc.blocks.get_mut(at as usize) else {
        panic!("a table");
    };
    match &mut t.rows[0].cells[col].blocks[0] {
        Block::Paragraph(p) => p,
        Block::Table(_) => panic!("text"),
    }
}

/// The HTML of the whole table, block `table` of `e`'s document.
fn copy_table(e: &mut Engine, table: u32) -> String {
    let (rows, cols) = (BANDED_TABLE_ROWS.len() as u32, 3);
    let range = BridgeLogicalRange {
        start: pos(table, 0, 0, 0),
        end: pos(table, rows - 1, cols - 1, 1),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
    match ok(e, Command::GetSelectionAsClipboard { include_docx: None }) {
        Event::ClipboardPayload { html, .. } => html,
        other => panic!("{other:?}"),
    }
}

/// The first table of `doc`: its place and itself.
fn table_of(doc: &DocumentTree) -> (u32, &Table) {
    let found = doc.blocks.iter().enumerate().find_map(|(i, b)| match b {
        Block::Table(t) => Some((i as u32, t)),
        Block::Paragraph(_) => None,
    });
    found.expect("a table")
}

/// The paragraph at the top of every cell, row by row.
fn cells(doc: &DocumentTree) -> Vec<Paragraph> {
    let (_, t) = table_of(doc);
    let cells = t.rows.iter().flat_map(|r| &r.cells);
    cells
        .map(|c| c.blocks[0].as_paragraph().expect("text").clone())
        .collect()
}

/// Text of a cell with its colour, weight (Latin, Arabic) and slant.
type Look = (String, Option<[u8; 4]>, bool, bool, bool);

/// The text of every cell as it is shown.
fn shown(doc: &DocumentTree) -> Vec<Look> {
    let (table, t) = table_of(doc);
    let mut out = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        for (c, cl) in row.cells.iter().enumerate() {
            let p = cl.blocks[0].as_paragraph().expect("text");
            let own = p.spans.first().map(|s| &s.style);
            let s = doc.resolve_text_style_at(
                &cell(table, r as u32, c as u32),
                p.style_id.as_deref(),
                own,
            );
            let on = |flag: Option<bool>| flag == Some(true);
            let color = s.color.filter(|c| *c != [0, 0, 0, 255]);
            out.push((
                p.text.to_string(),
                color,
                on(s.bold),
                on(s.bold_cs),
                on(s.italic),
            ));
        }
    }
    out
}

#[test]
fn a_document_without_the_style_keeps_the_look_of_the_text() {
    let source = banded();
    let was = shown(&source);
    let white = Some([255, 255, 255, 255]);
    assert_eq!(was[0], ("Region".into(), white, true, true, false));
    let (at, _) = table_of(&source);
    let html = copy_table(&mut engine_with(source), at);
    assert!(
        html.contains("color:#ffffff") && html.contains("font-weight:bold"),
        "every program sees it: {html}"
    );

    let mut target = engine_with(empty());
    ok(
        &mut target,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(shown(target.undo.current()), was);
}

#[test]
fn a_document_with_the_style_gets_the_look_from_there() {
    let source = banded();
    let (was, look) = (cells(&source), shown(&source));
    let (at, _) = table_of(&source);
    let html = copy_table(&mut engine_with(source), at);
    let mut target = banded();
    target.blocks = empty().blocks;
    let mut target = engine_with(target);
    ok(
        &mut target,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let doc = target.undo.current();
    for (now, was) in cells(doc).iter().zip(&was) {
        assert_eq!(now.text, was.text);
        assert_eq!(now.spans, was.spans, "no direct formatting: {}", was.text);
        assert_eq!(now.mark_style, was.mark_style, "{}", was.text);
    }
    assert_eq!(shown(doc), look);
}

/// What the paragraph's style and the text itself say wins over the table's
/// style, here and in every program that reads the HTML.
#[test]
fn a_stronger_look_is_not_overwritten() {
    let blue = [0, 0, 255, 255];
    let mut source = banded();
    let normal = source.styles.get("Normal").expect("Normal").clone();
    let mut heading = normal.clone();
    heading.id = "Blue".into();
    heading.run.color = Some(blue);
    source.styles.insert("Blue".into(), heading);
    let (at, _) = table_of(&source);
    header_mut(&mut source, at, 0).style_id = Some("Blue".into());
    let p = header_mut(&mut source, at, 1);
    let plain = SpanStyle {
        bold: Some(false),
        bold_cs: Some(false),
        ..SpanStyle::default()
    };
    p.spans = vec![StyleRun {
        start: 0,
        end: p.text.len() as u32,
        style: plain,
    }]
    .into_iter()
    .collect();
    let was = shown(&source);
    assert_eq!((was[0].1, was[0].2), (Some(blue), true));
    assert!(!was[1].2);

    let styles = source.styles.clone();
    let html = copy_table(&mut engine_with(source), at);
    /* The target knows the paragraph's style, not the table's. */
    let mut target = empty();
    target.styles = styles;
    let mut target = engine_with(target);
    ok(
        &mut target,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(shown(target.undo.current()), was);
}

/// A table in a cell has a style of its own: nothing of the outer one's
/// reaches its text.
#[test]
fn a_table_in_a_cell_does_not_take_the_look_around_it() {
    let mut source = banded();
    let (at, _) = table_of(&source);
    let inner = {
        let p = Paragraph {
            text: "inner".into(),
            ..Paragraph::default()
        };
        let cell = engine::TableCell {
            blocks: vec![Block::Paragraph(p)],
            ..Default::default()
        };
        let row = engine::TableRow {
            cells: vec![cell],
            ..Default::default()
        };
        Table {
            grid: vec![2000],
            rows: vec![row].into(),
            ..Default::default()
        }
    };
    let Some(Block::Table(t)) = source.blocks.get_mut(at as usize) else {
        panic!("a table");
    };
    t.rows[0].cells[0].blocks.insert(0, Block::Table(inner));
    let html = engine::html::to_clipboard_html(&[source.blocks[at as usize].clone()], &source).html;
    let around = html.find("inner").expect("the inner text");
    let before = &html[..around];
    let cell = before.rfind("<td").expect("its cell");
    assert!(!before[cell..].contains("<span"), "{}", &before[cell..]);
    assert!(html[around..].contains("data-nge-given"), "{html}");
}

#[test]
fn an_exported_file_shows_it_too() {
    let html = format_html::to_html(&banded());
    let header = html.find("Region").expect("the header row");
    let before = &html[header.saturating_sub(80)..header];
    assert!(
        before.contains("color:#ffffff;font-weight:bold"),
        "{before}"
    );
    assert!(!html.contains("data-nge-"), "nothing of ours in a file");
    let body = html.find("North").expect("the body");
    assert!(html[body..].contains("30"), "{html}");
}
