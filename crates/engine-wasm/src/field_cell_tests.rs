//! Issue #126 — fields inside table cells: `InsertField` accepts a cell
//! caret, and PAGE / NUMPAGES in a cell (body, header / footer table, any
//! nesting depth) resolve on screen, on F9 and in the saved file. Issue
//! #782 — the names of a DATE field are painted in the field's language.

use super::*;

/// `"<label><cached>"` with a field over the cached text.
fn field_para(label: &str, code: &str, cached: &str) -> engine::Paragraph {
    let start = label.len() as u32;
    engine::Paragraph {
        text: format!("{label}{cached}"),
        fields: vec![engine::Field {
            start,
            end: start + cached.len() as u32,
            instruction: code.into(),
            span: None,
            source: None,
        }],
        ..Default::default()
    }
}

fn plain(text: &str) -> engine::Paragraph {
    engine::Paragraph {
        text: text.into(),
        ..Default::default()
    }
}

pub(super) fn table_of(rows: Vec<Vec<Vec<engine::Block>>>) -> engine::Table {
    let cols = rows.first().map_or(0, Vec::len);
    engine::Table {
        grid: vec![4000; cols],
        rows: rows
            .into_iter()
            .map(|cells| engine::TableRow {
                cells: cells
                    .into_iter()
                    .map(|blocks| engine::TableCell {
                        blocks,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn block(p: engine::Paragraph) -> engine::Block {
    engine::Block::Paragraph(p)
}

/// Page 1: `first`. Page 2: a table whose first cell reads
/// `Page <page>` and whose second holds a nested table reading
/// `of <total>`. Every page: a header table `P<h_page> / N<h_total>`.
fn fixture(page: &str, total: &str, h_page: &str, h_total: &str) -> DocumentTree {
    let inner = table_of(vec![vec![vec![block(field_para(
        "of ", "NUMPAGES", total,
    ))]]]);
    let body = table_of(vec![vec![
        vec![block(field_para("Page ", "PAGE", page))],
        vec![engine::Block::Table(inner), block(plain(""))],
    ]]);
    let header = table_of(vec![vec![
        vec![block(field_para("P", "PAGE", h_page))],
        vec![block(field_para("N", "NUMPAGES", h_total))],
    ]]);
    let mut doc = DocumentTree::from_text("first\u{000C}");
    doc.blocks.push_back(engine::Block::Table(body));
    doc.blocks.push_back(block(plain("tail")));
    doc.with_updated_header_part("ngeHdr126", vec![engine::Block::Table(header)])
        .set_section_hf_ref_at(
            engine::LogicalPos::new(engine::BlockPath::top(0), 0),
            true,
            engine::HeaderFooterRole::Default,
            Some("ngeHdr126"),
        )
}

fn cell_path(table: u32, row: u32, col: u32, inner: u32) -> EngineBlockPath {
    EngineBlockPath::top(table)
        .push(EnginePathStep::Cell { row, col })
        .push(EnginePathStep::Block(inner))
}

fn body_text(doc: &DocumentTree, path: &EngineBlockPath) -> String {
    doc.paragraph_at_path(path).expect("paragraph").text.clone()
}

/// `(body cell, nested cell, header cell 0, header cell 1)`.
fn texts(doc: &DocumentTree) -> [String; 4] {
    let nested = cell_path(1, 0, 1, 0)
        .push(EnginePathStep::Cell { row: 0, col: 0 })
        .push(EnginePathStep::Block(0));
    let engine::Block::Table(h) = doc.headers.values().next().expect("header")[0].clone() else {
        panic!("a header table");
    };
    let head = |c: usize| {
        h.rows[0].cells[c].blocks[0]
            .as_paragraph()
            .expect("paragraph")
            .text
            .clone()
    };
    [
        body_text(doc, &cell_path(1, 0, 0, 0)),
        body_text(doc, &nested),
        head(0),
        head(1),
    ]
}

const LIVE: [&str; 4] = ["Page 2", "of 2", "P1", "N2"];

fn scene_of(engine: &Engine) -> render::scene::DisplayList {
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    assert_eq!(pages.len(), 2);
    render::scene::build_document_scene(&pages, 0.0)
}

/// F9 stamps the page a cell lies on and the document's page count, at any
/// depth and in a header table, as ONE undo step; a second F9 is a no-op.
#[test]
fn f9_updates_page_fields_in_body_header_and_nested_cells() {
    let mut engine = tests::test_engine_with_doc(fixture("9", "9", "9", "9"));
    let depth = engine.undo.depth();
    let evt = engine.do_update_fields();
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(texts(engine.undo.current()), LIVE);
    assert_eq!(engine.undo.depth(), depth + 1);
    engine.do_update_fields();
    assert_eq!(engine.undo.depth(), depth + 1, "already current");
    engine.do_undo();
    assert_eq!(
        texts(engine.undo.current()),
        ["Page 9", "of 9", "P9", "N9"],
        "undo restores every story at once"
    );
}

/// The saved file carries the live values; the open document is untouched.
#[test]
fn a_save_writes_live_page_fields_in_cells() {
    let engine = tests::test_engine_with_doc(fixture("9", "9", "9", "9"));
    let Event::DocumentSaved { bytes, .. } = engine.save_docx_bytes("test") else {
        panic!("saved");
    };
    let reread = format_docx::read_docx(&bytes).expect("re-read").document;
    assert_eq!(texts(&reread), LIVE);
    let p = reread
        .paragraph_at_path(&cell_path(1, 0, 0, 0))
        .expect("cell");
    assert_eq!(p.fields.len(), 1, "still a field");
    assert_eq!(p.fields[0].instruction, "PAGE");
    assert_eq!(texts(engine.undo.current())[0], "Page 9");
}

/// The screen: every page paints its own number in the header table, and
/// the body table its page — exactly what documents whose cached text is
/// already current paint.
#[test]
fn cells_paint_the_live_page_numbers() {
    let stale = tests::test_engine_with_doc(fixture("9", "9", "9", "9"));
    let live = scene_of(&stale);
    /* Another stale cache paints the same: nothing of it is on screen. */
    assert_eq!(
        live,
        scene_of(&tests::test_engine_with_doc(fixture("7", "7", "7", "7")))
    );
    /* A current body, a header that is current for page 1. */
    assert_eq!(
        live,
        scene_of(&tests::test_engine_with_doc(fixture("2", "2", "1", "2")))
    );
    /* ... and the two header bands differ (P1 / P2). */
    let (pages, ..) = stale.build_pages(1.0, false, None).expect("layout");
    let ids = |page: &PageBox| -> Vec<u32> {
        let mut out = Vec::new();
        page.header
            .as_ref()
            .expect("band")
            .for_each_paragraph(&mut |p| {
                out.extend(
                    p.lines
                        .iter()
                        .flat_map(|l| &l.runs)
                        .flat_map(|r| &r.glyphs)
                        .map(|g| u32::from(g.id)),
                );
            });
        out
    };
    assert_ne!(ids(&pages[0]), ids(&pages[1]));
}

/// A table cut over pages: each row takes the page it lands on, and a
/// repeated header row the page the row belongs to (the model holds one
/// value) while every page paints its own.
#[test]
fn rows_of_a_split_table_take_their_own_page() {
    let mut rows: Vec<Vec<Vec<engine::Block>>> =
        vec![vec![vec![block(field_para("head ", "PAGE", "9"))]]];
    rows.extend((1..90).map(|i| vec![vec![block(field_para(&format!("r{i} p"), "PAGE", "9"))]]));
    let mut table = table_of(rows);
    table.rows[0].props.header = true;
    let mut doc = DocumentTree::from_text("");
    doc.blocks = [engine::Block::Table(table), block(plain("tail"))]
        .into_iter()
        .collect();
    let mut engine = tests::test_engine_with_doc(doc);
    let (pages, ..) = engine
        .build_pages(engine.scale(), false, None)
        .expect("layout");
    assert!(pages.len() >= 3, "{} pages", pages.len());
    /* What the layout says: the first page each model row is on. */
    let mut want: Vec<usize> = vec![0; 90];
    for (pi, page) in pages.iter().enumerate() {
        for b in &page.blocks {
            if let LayoutBlock::Table(t) = b {
                for r in &t.rows {
                    let slot = &mut want[r.source_row as usize];
                    if *slot == 0 {
                        *slot = pi + 1;
                    }
                }
            }
        }
    }
    assert!(want.contains(&2) && want.contains(&3));
    engine.do_update_fields();
    let doc = engine.undo.current();
    for (i, page) in want.iter().enumerate() {
        let text = body_text(doc, &cell_path(0, i as u32, 0, 0));
        let label = if i == 0 {
            "head ".to_string()
        } else {
            format!("r{i} p")
        };
        assert_eq!(text, format!("{label}{page}"), "row {i}");
    }
}

/// The content-keyed table cache tells two field codes over the same
/// cached text apart: a PAGE turned into NUMPAGES must not be served the
/// box that still evaluates PAGE.
#[test]
fn the_table_cache_sees_the_field_code() {
    let _strict = StrictLayoutNotes::on();
    let doc = |code: &str| {
        let mut d = DocumentTree::from_text("first\u{000C}");
        d.blocks
            .push_back(engine::Block::Table(table_of(vec![vec![vec![block(
                field_para("x", code, "7"),
            )]]])));
        d.blocks.push_back(block(plain("tail\u{000C}")));
        d.blocks.push_back(block(plain("third")));
        d
    };
    let value = |engine: &Engine| {
        let (pages, ..) = engine
            .build_pages(engine.scale(), false, None)
            .expect("layout");
        let LayoutBlock::Table(t) = &pages[1].blocks[0] else {
            panic!("the table opens page 2");
        };
        let LayoutBlock::Paragraph(p) = &t.rows[0].cells[0].content[0] else {
            panic!("a paragraph");
        };
        p.fields[0].evaluated_text.clone()
    };
    let mut engine = tests::test_engine_with_doc(doc("PAGE"));
    assert_eq!(value(&engine).as_deref(), Some("2"));
    engine.undo.push(doc("NUMPAGES"));
    assert_eq!(value(&engine).as_deref(), Some("3"));
}

/// NUMPAGES in a cell needs the final page count, so the viewport cull is
/// off for it as for a top-level one.
#[test]
fn numpages_in_a_cell_forces_a_full_layout() {
    let build = |code: &str| {
        let mut d = DocumentTree::from_text("p0");
        for i in 1..120 {
            d.blocks
                .push_back(block(plain(&format!("paragraph {i}\u{000C}"))));
        }
        d.blocks
            .push_back(engine::Block::Table(table_of(vec![vec![vec![block(
                field_para("of ", code, "1"),
            )]]])));
        let engine = tests::test_engine_with_doc(d);
        let (.., info) = engine
            .build_pages(engine.scale(), false, Some(500.0))
            .expect("layout");
        info.is_full_layout
    };
    assert!(build("NUMPAGES"));
    assert!(!build("PAGE"), "PAGE alone keeps the cull");
}

fn bridge_cell(table: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: engine_to_bridge_path(cell_path(table, 0, 0, 0)),
        offset,
    }
}

/// `InsertField` at a cell caret: the field lands in the cell, the caret
/// behind it, one undo step — and the file reads back with the field.
#[test]
fn insert_field_works_at_a_cell_caret() {
    let mut doc = DocumentTree::from_text("body\u{000C}");
    doc.blocks
        .push_back(engine::Block::Table(table_of(vec![vec![vec![block(
            plain("Page  of it"),
        )]]])));
    doc.blocks.push_back(block(plain("tail")));
    let mut engine = tests::test_engine_with_doc(doc);
    let depth = engine.undo.depth();
    let evt = engine.do_insert_field(bridge_cell(1, 5), bridge::FieldKind::Page);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(engine.undo.depth(), depth + 1);
    let caret = engine.selection.as_ref().expect("selection").caret.clone();
    assert_eq!(caret, bridge_cell(1, 6));
    let p = engine
        .undo
        .current()
        .paragraph_at_path(&cell_path(1, 0, 0, 0))
        .expect("cell")
        .clone();
    assert_eq!((p.text.as_str(), p.fields.len()), ("Page 1 of it", 1));

    engine.do_update_fields();
    assert_eq!(
        body_text(engine.undo.current(), &cell_path(1, 0, 0, 0)),
        "Page 2 of it"
    );
    let Event::DocumentSaved { bytes, .. } = engine.save_docx_bytes("test") else {
        panic!("saved");
    };
    let reread = format_docx::read_docx(&bytes).expect("re-read").document;
    let p = reread
        .paragraph_at_path(&cell_path(1, 0, 0, 0))
        .expect("cell");
    assert_eq!(p.text, "Page 2 of it");
    assert_eq!(p.fields[0].instruction, "PAGE");
}

/// The canonical case: "Page X of Y" authored in the cells of the header
/// table being edited. The fields land in the part (the body is untouched
/// and the header stays active), F9 pressed inside the header gives them
/// their values, and so does a save.
#[test]
fn insert_field_works_in_the_table_of_an_edited_header() {
    let (mut engine, rid) = story_tab_tests::header_table_engine();
    let body = engine.undo.current().to_plain_text();
    let first = engine.selection.as_ref().expect("selection").caret.clone();
    let mut second = first.clone();
    second.path.steps[1] = BridgePathStep::Cell { row: 0, col: 1 };
    for (at, kind) in [
        (first, bridge::FieldKind::Page),
        (second, bridge::FieldKind::NumPages),
    ] {
        let evt = engine.do_insert_field(at.clone(), kind);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        let caret = engine.selection.as_ref().expect("selection").caret.clone();
        assert_eq!((caret.path, caret.offset), (at.path, 1));
        assert!(engine.story_active(), "still in the header");
    }
    assert_eq!(engine.undo.current().to_plain_text(), body);

    /* A second page, so that the count is not the inserted placeholder. */
    let mut longer = engine.undo.current().clone();
    longer.blocks.push_back(block(plain("more\u{000C}")));
    longer.blocks.push_back(block(plain("page two")));
    engine.undo.push(longer);
    let cells = |part: &[engine::Block]| -> Vec<(String, String)> {
        let table = part.iter().find_map(|b| b.as_table()).expect("table");
        table.rows[0]
            .cells
            .iter()
            .map(|c| {
                let p = c.blocks[0].as_paragraph().expect("paragraph");
                (p.text.clone(), p.fields[0].instruction.clone())
            })
            .collect()
    };
    let live = [
        ("1".to_string(), "PAGE".to_string()),
        ("2".to_string(), "NUMPAGES".to_string()),
    ];
    let Event::DocumentSaved { bytes, .. } = engine.save_docx_bytes("test") else {
        panic!("saved");
    };
    let reread = format_docx::read_docx(&bytes).expect("re-read").document;
    assert_eq!(
        cells(reread.headers.values().next().expect("a header part")),
        live,
        "the saved file"
    );
    engine.do_update_fields();
    assert!(engine.story_active(), "F9 leaves the header active");
    assert_eq!(cells(&engine.undo.current().headers[&rid]), live, "F9");
}

/// A path that names no cell is refused with nothing applied.
#[test]
fn insert_field_refuses_a_dangling_cell() {
    let mut engine = tests::test_engine_with_doc(DocumentTree::from_text("body"));
    let depth = engine.undo.depth();
    let evt = engine.do_insert_field(bridge_cell(0, 0), bridge::FieldKind::Page);
    let Event::Error { kind, .. } = &evt else {
        panic!("{evt:?}");
    };
    assert_eq!(*kind, Some(bridge::ErrorKind::NotInParagraph));
    assert_eq!(engine.undo.depth(), depth);
}

/// Issue #782 — F9, the save, the screen and a fresh insert agree on the
/// language: an Arabic cell gets Arabic names everywhere.
#[test]
fn a_date_in_an_arabic_cell_is_arabic_on_screen_on_f9_and_in_the_file() {
    const CODE: &str = "DATE \\@ \"dddd d MMMM yyyy\"";
    const WANT: &str = "التاريخ الأربعاء 23 ديسمبر 2026";
    let build = |cached: &str| {
        let mut d = DocumentTree::from_text("body");
        d.blocks
            .push_back(engine::Block::Table(table_of(vec![vec![vec![block(
                field_para("التاريخ ", CODE, cached),
            )]]])));
        let mut e = tests::test_engine_with_doc(d);
        e.render_date = Some((2026, 12, 23));
        e.render_clock = Some((21, 5, Some(7)));
        e
    };
    let mut engine = build("1/1/2020");
    let evaluated = |engine: &Engine| {
        let (pages, ..) = engine
            .build_pages(engine.scale(), false, None)
            .expect("layout");
        let LayoutBlock::Table(t) = &pages[0].blocks[1] else {
            panic!("table");
        };
        let LayoutBlock::Paragraph(p) = &t.rows[0].cells[0].content[0] else {
            panic!("paragraph");
        };
        p.fields[0].evaluated_text.clone()
    };
    assert_eq!(
        evaluated(&engine).as_deref(),
        Some("الأربعاء 23 ديسمبر 2026"),
        "the paginator's live value"
    );
    let Event::DocumentSaved { bytes, .. } = engine.save_docx_bytes("test") else {
        panic!("saved");
    };
    let reread = format_docx::read_docx(&bytes).expect("re-read").document;
    assert_eq!(body_text(&reread, &cell_path(1, 0, 0, 0)), WANT);
    engine.do_update_fields();
    assert_eq!(
        body_text(engine.undo.current(), &cell_path(1, 0, 0, 0)),
        WANT
    );

    engine.do_insert_field(bridge_cell(1, WANT.len() as u32), bridge::FieldKind::Time);
    assert_eq!(
        body_text(engine.undo.current(), &cell_path(1, 0, 0, 0)),
        format!("{WANT}9:05 م")
    );
}

/// A live value of another length than the cached text leaves every
/// position in the paragraph where it is in the MODEL: the line still runs
/// to the paragraph's end, the text behind the field keeps its offsets, and
/// the field's end sits at the painted value's end. In a cell and in the
/// body alike.
#[test]
fn a_live_value_of_another_length_keeps_source_offsets() {
    /* Page 2 of the document: PAGE paints "2", NUMPAGES paints "2". */
    for cached in ["2", "9999", "12", "ب"] {
        let text = format!("Page {cached} of it");
        let mut p = field_para("Page ", "PAGE", cached);
        p.text.push_str(" of it");
        let mut doc = DocumentTree::from_text("first\u{000C}");
        doc.blocks.push_back(block(p.clone()));
        doc.blocks
            .push_back(engine::Block::Table(table_of(vec![vec![vec![block(p)]]])));
        let engine = tests::test_engine_with_doc(doc);
        let geom = engine.document_geometry().expect("geometry");
        let lines = &geom[1..];
        assert_eq!(lines.len(), 2, "{cached}: the body line and the cell line");
        let (field_start, field_end) = (5, 5 + cached.len() as u32);
        for line in lines {
            assert_eq!((line.start_byte, line.end_byte), (0, text.len() as u32));
            let x = |byte: u32| {
                line.slots
                    .iter()
                    .find(|s| s.byte == byte)
                    .unwrap_or_else(|| panic!("{cached}: no stop at {byte}"))
                    .x
            };
            /* " of it" keeps its own stops, and they do not depend on the
            cached text: the painted line is "Page 2 of it". */
            let tail: Vec<f32> = (0..=6).map(|k| x(field_end + k) - x(field_start)).collect();
            assert!(tail.windows(2).all(|w| w[0] < w[1]), "{cached}: {tail:?}");
            let digit = tail[0];
            assert!((6.0..30.0).contains(&digit), "{cached}: one digit, {digit}");
            assert!(line.slots.iter().all(|s| s.byte <= text.len() as u32));
        }
    }
}

/// The same for a value longer than the cached text, in Arabic and in
/// ASCII: one stop addresses each position, and the caret behind the field
/// sits at the painted value's far edge, not inside it.
#[test]
fn a_longer_live_value_has_one_stop_per_position() {
    for (label, picture) in [("التاريخ ", "d MMMM yyyy"), ("On ", "MM/dd/yyyy")] {
        let mut p = field_para(label, &format!("DATE \\@ \"{picture}\""), "1/1");
        p.text.push_str(" tail");
        let len = p.text.len() as u32;
        let (start, end) = (label.len() as u32, label.len() as u32 + 3);
        let mut doc = DocumentTree::from_text("x");
        doc.blocks.push_back(block(p));
        let mut engine = tests::test_engine_with_doc(doc);
        engine.render_date = Some((2026, 12, 23));
        let geom = engine.document_geometry().expect("geometry");
        let line = &geom[1];
        assert_eq!((line.start_byte, line.end_byte), (0, len));
        for run in &line.runs {
            let mut bytes: Vec<u32> = run.slots.iter().map(|s| s.byte).collect();
            bytes.sort_unstable();
            let n = bytes.len();
            bytes.dedup();
            assert_eq!(bytes.len(), n, "one stop per byte: {bytes:?}");
        }
        for byte in end..=len {
            assert!(
                line.slots.iter().any(|s| s.byte == byte),
                "{label}: a stop at {byte} (the text behind the field)"
            );
        }
        if label == "On " {
            /* Ten painted characters between the field's two edges. */
            let x = |b: u32| line.slots.iter().find(|s| s.byte == b).expect("stop").x;
            let digit = x(end) - x(start);
            let three = x(3) - x(0); /* "On " */
            assert!(digit > 2.0 * three, "{digit} vs {three}");
        }
    }
}

/// The text of every page of the exported PDF.
fn pdf_text(doc: DocumentTree) -> Vec<String> {
    let engine = tests::test_engine_with_doc(doc);
    let Event::PdfExported { bytes, .. } = engine.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("exported");
    };
    format_pdf::test_support::extracted_text(&bytes)
        .iter()
        .map(|page| page.replace('\n', ""))
        .collect()
}

/// Issue #784 — a reader copies the numbers a page SHOWS, whatever the
/// document stores for them: in a header, a cell and a body paragraph, for a
/// value of another length and one that is cut by a line.
#[test]
fn a_pdf_says_the_values_each_page_shows() {
    let mut pages: Vec<engine::Paragraph> = (0..10).map(|_| plain("x\u{000C}")).collect();
    pages.push(field_para("body ", "PAGE", "7"));
    let mut doc = DocumentTree::from_blocks(pages.into_iter().map(block));
    doc.body_section.page_num.format = engine::PageNumFormat::from_token("lowerRoman");
    let mut footer = field_para("Page ", "PAGE", "4");
    footer.text.push_str(" of 9 !");
    footer.fields.push(engine::Field {
        start: 10,
        end: 11,
        instruction: "NUMPAGES".into(),
        span: None,
        source: None,
    });
    let cell = table_of(vec![vec![vec![block(field_para("c", "PAGE", "123"))]]]);
    let at = engine::LogicalPos::new(engine::BlockPath::top(0), 0);
    let role = engine::HeaderFooterRole::Default;
    let doc = doc
        .with_updated_header_part("h", vec![engine::Block::Table(cell)])
        .with_updated_footer_part("f", vec![block(footer)])
        .set_section_hf_ref_at(at.clone(), true, role, Some("h"))
        .set_section_hf_ref_at(at, false, role, Some("f"));
    let text = pdf_text(doc);
    for (i, roman) in [
        "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            text[i].contains(&format!("Page {roman} of 11 !")),
            "{i}: {:?}",
            text[i]
        );
        assert!(text[i].contains(&format!("c{roman}")), "{i}: {:?}", text[i]);
    }
    assert!(text[10].contains("body xi"), "{:?}", text[10]);
}

/// The PDF of a document with a stale page number in a cell: the text
/// behind the field is read at its own offsets (the live value is one
/// character, the cached one four), so it extracts as it reads.
#[test]
fn a_pdf_reads_the_text_behind_a_live_cell_value() {
    let mut p = field_para("Page ", "PAGE", "9999");
    p.text.push_str(" zebra");
    let mut doc = DocumentTree::from_text("first\u{000C}");
    doc.blocks
        .push_back(engine::Block::Table(table_of(vec![vec![vec![block(p)]]])));
    let engine = tests::test_engine_with_doc(doc);
    let Event::PdfExported { bytes, .. } = engine.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("exported");
    };
    let text = format_pdf::test_support::extracted_text(&bytes).concat();
    assert!(text.trim_end().ends_with("Page 2 zebra"), "{text:?}");
}
