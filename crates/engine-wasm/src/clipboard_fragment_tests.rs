//! Issues #933 / #950 — the `.docx` flavour of a copy is a document of its
//! own: what the copied range looks like and shows is in it.

use super::*;
use engine::{Block, Paragraph, Table};
use format_docx::test_fixtures as fx;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    ok(e, Command::SetSelection { range, caret });
}

/// Select everything between two paragraphs around it.
fn select_all(e: &mut Engine) {
    let blocks = &e.undo.current().blocks;
    let last = blocks.len() as u32 - 1;
    let end = blocks[last as usize].as_paragraph().expect("a paragraph");
    let end = bpos_top(last, end.text.len() as u32);
    select(e, bpos_top(0, 0), end);
}

/// The document the copy of the selection is for another program.
fn copied(e: &mut Engine) -> DocumentTree {
    let cmd = Command::GetSelectionAsClipboard {
        include_docx: Some(true),
    };
    let Event::ClipboardPayload { docx_fragment, .. } = ok(e, cmd) else {
        panic!("no payload");
    };
    assert!(!docx_fragment.is_empty(), "no fragment");
    let read = format_docx::read_docx(&docx_fragment).expect("a document");
    read.document
}

fn table(doc: &DocumentTree) -> &Table {
    let mut tables = doc.blocks.iter().filter_map(|b| match b {
        Block::Table(t) => Some(t),
        _ => None,
    });
    tables.next().expect("a table")
}

fn said(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Paragraph::default()
    })
}

#[test]
fn a_new_table_has_its_lines_in_the_fragment() {
    let doc = DocumentTree::from_blocks([said("before"), said("after")]);
    let mut e = Engine::new_headless(doc);
    select(&mut e, bpos_top(0, 6), bpos_top(0, 6));
    ok(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
    let range = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(0, 6),
    };
    ok(
        &mut e,
        Command::ApplyStyle {
            range: Some(range),
            style_id: Some("Heading1".into()),
        },
    );
    select_all(&mut e);
    let doc = copied(&mut e);
    let look = |doc: &DocumentTree| {
        let p = doc.blocks[0].as_paragraph().expect("the heading");
        let at = to_engine_pos(bpos_top(0, 2)).path;
        let mut base = doc.run_cascade_at(&at, p.style_id.as_deref());
        /* Elements the reader only keeps stay in the part it read. */
        base.grab_bag = None;
        (p.style_id.clone(), format!("{base:?} {:?}", p.props))
    };
    /* The page names no font, a package made from it names the shown one. */
    let page = e.with_shown_look(e.undo.current().clone());
    assert_eq!(look(&doc), look(&page), "the heading's look");
    let format = doc.table_format(table(&doc));
    for cell in format.rows.iter().flatten() {
        let b = &cell.borders;
        for edge in [&b.top, &b.bottom, &b.left, &b.right] {
            assert!(edge.is_some(), "{b:?}");
        }
    }
    assert!(doc.table_styles.contains_key("TableGrid"), "its style too");
}

#[test]
fn a_built_in_style_and_the_ones_of_the_file_are_in_the_fragment() {
    /* The file defines a style of its own and not the one it is given. */
    let mut e = Engine::new_headless(
        format_docx::read_docx(&fx::banded_table_style_docx())
            .expect("a document")
            .document,
    );
    let source = e.undo.current().clone();
    let own: Vec<String> = source.table_styles.keys().cloned().collect();
    let at = source
        .blocks
        .iter()
        .position(|b| matches!(b, Block::Table(_)));
    let path = BridgeBlockPath::top(at.expect("a table") as u32);
    ok(
        &mut e,
        Command::ApplyTableStyle {
            table_path: path,
            style_id: Some("GridTable4-Accent1".into()),
        },
    );
    let whole = e.undo.current().clone();
    let shown = whole.table_format(table(&whole));
    select_all(&mut e);
    let doc = copied(&mut e);
    let there = doc.table_format(table(&doc));
    let paint = |f: &engine::TableFormat| format!("{:?}", f.rows);
    assert_eq!(paint(&there), paint(&shown));
    for id in &own {
        assert!(doc.table_styles.contains_key(id), "{id}");
    }
}

#[test]
fn drawings_and_charts_are_drawn_from_the_fragment() {
    for docx in [
        fx::shapes_docx(),
        fx::charts_docx(),
        fx::framed_pictures_docx(),
    ] {
        let mut e = Engine::new_headless(format_docx::read_docx(&docx).expect("read").document);
        select_all(&mut e);
        let there = copied(&mut e);
        let here = e.undo.current();
        let looks = |doc: &DocumentTree| {
            let mut out = Vec::new();
            engine::fields::for_each_paragraph_deep(&doc.blocks, &mut |_, p| {
                for o in &p.inline_objects {
                    let chart = o.kind.chart_part().map(|part| {
                        let charts = doc.charts.as_ref().expect("charts");
                        charts.get(part).map(|c| c.label())
                    });
                    let picture = o.kind.image_media_key().map(|k| {
                        let key = o.kind.chart_part().map_or(k, |_| "");
                        doc.media.get(key).map(|b| b.data.len())
                    });
                    out.push((o.drawing.clone(), chart, picture));
                }
            });
            out
        };
        let (want, got) = (looks(here), looks(&there));
        assert!(want.len() > 2);
        assert_eq!(got.len(), want.len());
        for (got, want) in got.iter().zip(&want) {
            assert_eq!(got, want);
        }
    }
}

/// An exported page has no picture to show for a chart: it says what it is.
#[test]
fn an_exported_page_names_every_chart() {
    let doc = format_docx::read_docx(&fx::charts_docx()).expect("read");
    let html = format_html::to_html_fragment(&doc.document);
    let charts = doc.document.charts.as_ref().expect("charts");
    assert_eq!(charts.len(), 10);
    for chart in charts.values() {
        assert!(
            html.contains(&format!(">{}</span>", chart.label())),
            "{html}"
        );
    }
    assert!(!html.contains("cid:"), "{html}");
}
