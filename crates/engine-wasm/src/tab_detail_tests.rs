//! Issues #884 / #881 / #882 / #880 — Word's print rendering of the finer
//! points of tab stops next to ours: a tab and the word behind it wrap
//! together, and a word longer than a line is cut behind the tab on the next
//! one; a decimal stop aligns the document's own decimal sign, and the numbers
//! of a table column without any tab; a bar is a line on the page. The pages are
//! `format_docx::test_fixtures::word_tab_wraps_docx` and its siblings; the
//! first page of tabs is in `tab_layout_tests`, the rules are pinned in
//! `layout::tabs` (`tab_tests.rs`).

use super::tab_layout_tests::{
    Piece, SCALES, apply, body_paragraphs, engine_at, one_cell_table, pieces, read,
};
use super::*;
use format_docx::test_fixtures::{
    BAR_TWIPS, DECIMAL_TAB_TWIPS, NUMBER_CELL_COLUMNS, NUMBER_CELL_TEXTS, NUMBER_CELL_TWIPS,
    WORD_TAB_WRAPS_TEXT_WIDTH_TWIPS, decimal_tabs_docx, word_bars_docx, word_number_cells_docx,
    word_tab_wraps, word_tab_wraps_docx,
};

/// The lines of a laid-out paragraph, as text.
fn lines_of(lines: &[Vec<Piece>]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            let pieces: Vec<&str> = l.iter().map(|p| p.text.as_str()).collect();
            pieces.join("\t")
        })
        .collect()
}

/// Which side of the text Word's tab puts in place, and where, twips from the
/// leading margin.
#[derive(Debug, Clone, Copy)]
enum At {
    Start(f32),
    End(f32),
    Centre(f32),
}

/// Per paragraph of [`word_tab_wraps`]: the text Word puts on each line
/// behind the first one, and where it stands. What stands in front of the
/// tab always keeps the first line to itself.
fn word_wraps() -> Vec<Vec<(String, At)>> {
    let m = |n: usize| "m".repeat(n);
    let tab = |n: usize| format!("\t{}", m(n));
    let one = |text: &str, at: At| vec![(text.to_string(), at)];
    vec![
        one("\t12345", At::End(5200.0)),
        /* 8 pt behind the stop: room for one digit. */
        vec![
            ("\t1".into(), At::Start(5040.0)),
            ("2345".into(), At::Start(0.0)),
        ],
        /* Centred on 255 pt it would pass the margin: it ends at it. */
        one("\t12345", At::End(5200.0)),
        one("\t123.45", At::End(5200.0)),
        one("\t12345", At::End(5200.0)),
        one("\t12345", At::End(5020.0)),
        vec![
            (tab(22), At::Start(1440.0)),
            (m(31), At::Start(0.0)),
            (m(7), At::Start(0.0)),
        ],
        vec![(tab(31), At::End(5200.0)), (m(29), At::Start(0.0))],
        vec![
            (tab(26), At::Start(720.0)),
            (m(31), At::Start(0.0)),
            (m(3), At::Start(0.0)),
        ],
        vec![(tab(31), At::Centre(2600.0)), (m(29), At::Start(0.0))],
        vec![(tab(31), At::Start(0.0)), (m(29), At::Start(0.0))],
        vec![
            (tab(22), At::Start(1440.0)),
            (m(31), At::Start(0.0)),
            (m(7), At::Start(0.0)),
        ],
        vec![(m(31), At::Start(0.0)), (m(29), At::Start(0.0))],
    ]
}

/// Every line of the page holds the text Word puts on it, and the text
/// behind each tab stands where Word's does, at every scale.
#[test]
fn a_tab_and_the_word_behind_it_wrap_together_as_in_word() {
    let paragraphs = word_tab_wraps();
    let word = word_wraps();
    assert_eq!(paragraphs.len(), word.len());
    for scale in SCALES {
        let e = engine_at(read(&word_tab_wraps_docx()), scale);
        let laid = body_paragraphs(&e, scale);
        assert_eq!(laid.len(), paragraphs.len());
        for (i, ((p, (_, text)), word)) in laid.iter().zip(&paragraphs).zip(&word).enumerate() {
            let lines = pieces(p, text, scale);
            let label = text.split(['\t', 'm']).next().unwrap_or_default();
            let expected: Vec<String> = std::iter::once(label.to_string())
                .chain(word.iter().map(|(text, _)| text.clone()))
                .collect();
            assert_eq!(lines_of(&lines), expected, "row {i} at {scale}");
            for (line, (text, at)) in lines[1..].iter().zip(word) {
                let piece = line.last().expect("text");
                let (ours, word) = match *at {
                    At::Start(x) => (piece.lo, x),
                    At::End(x) => (piece.hi, x),
                    At::Centre(x) => ((piece.lo + piece.hi) / 2.0, x),
                };
                assert!(
                    (ours - word).abs() < 1.0,
                    "row {i} {text:?} at {scale}: {ours}, Word {at:?}"
                );
                assert!(
                    piece.hi <= WORD_TAB_WRAPS_TEXT_WIDTH_TWIPS as f32 + 1.0,
                    "row {i} {text:?} at {scale}: past the margin, {piece:?}"
                );
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* The decimal sign (issue #881)                                        */

/// The advance of `text` in Arial 10 pt, twips: what the tests below put
/// right of a decimal stop.
fn arial_width(text: &str) -> f32 {
    let em = |c: char| match c {
        '0'..='9' | 'a' | 'b' | 'g' => 0.556_15,
        '.' | ',' | ' ' => 0.277_83,
        '-' => 0.333_01,
        'c' | 'k' => 0.5,
        other => panic!("no width for {other:?}"),
    };
    text.chars().map(em).sum::<f32>() * 200.0
}

/// Where the decimals of `number` (`sign` in front of them) start, twips.
fn sign_at(number: &Piece, sign: char) -> f32 {
    let (_, decimals) = number.text.split_once(sign).expect("a decimal sign");
    number.hi - arial_width(decimals) - arial_width(&sign.to_string())
}

/// `1,234.50` and `12.50` stand with their points on the stop in an English
/// document, `1.234,50` and `12,50` with their commas in a German one. (The
/// first mark of either kind used to stand there.)
#[test]
fn a_decimal_stop_aligns_the_documents_own_decimal_sign() {
    for sign in ['.', ','] {
        let doc = read(&decimal_tabs_docx(sign));
        for scale in SCALES {
            let e = engine_at(doc.clone(), scale);
            let laid = body_paragraphs(&e, scale);
            assert_eq!(laid.len(), 2);
            for (i, p) in laid.iter().enumerate() {
                let text = &doc.nth_paragraph(i as u32).expect("a paragraph").text;
                let number = &pieces(p, text, scale)[0][1];
                let at = sign_at(number, sign);
                assert!(
                    (at - DECIMAL_TAB_TWIPS as f32).abs() < 1.0,
                    "{:?} at {scale}: {at}",
                    number.text
                );
            }
        }
    }
}

/// A document without the setting goes by the language of its text.
#[test]
fn a_document_without_a_decimal_sign_goes_by_its_language() {
    for (language, sign) in [(None, '.'), (Some("de-DE"), ','), (Some("en-GB"), '.')] {
        let mut doc = read(&decimal_tabs_docx(sign));
        doc.settings.decimal_symbol = None;
        doc.style_run_defaults.lang = language.map(|tag| {
            Box::new(engine::Lang {
                val: Some(tag.into()),
                bidi: None,
            })
        });
        let text = doc.nth_paragraph(0).expect("a paragraph").text.clone();
        let laid = body_paragraphs(&engine_at(doc, 1.0), 1.0);
        let at = sign_at(&pieces(&laid[0], &text, 1.0)[0][1], sign);
        assert!((at - 3000.0).abs() < 1.0, "{language:?}: {at}");
    }
}

/// The sign is an input of the layout caches: another document's paragraph
/// with the same text and stops, in the body and in a cell, is laid out by
/// its own sign.
#[test]
fn another_documents_decimal_sign_is_not_served_from_the_layout_caches() {
    let doc = |sign: Option<char>| {
        let mut doc = DocumentTree::from_text("");
        let stop = engine::TabStop {
            position_pt: 100.0,
            kind: engine::TabKind::Decimal,
            leader: engine::TabLeader::None,
        };
        let mut paragraph = engine::Paragraph {
            text: "\t1,234.50".into(),
            ..Default::default()
        };
        paragraph.props.tab_stops = vec![stop];
        let mut table = one_cell_table("");
        if let engine::Block::Table(t) = &mut table {
            t.rows[0].cells[0].blocks = vec![engine::Block::Paragraph(paragraph.clone())];
        }
        doc.blocks = [table, engine::Block::Paragraph(paragraph)]
            .into_iter()
            .collect();
        doc.settings.decimal_symbol = sign;
        doc
    };
    let layout = |e: &Engine| {
        let _strict = StrictLayoutNotes::on();
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(info.degradations.is_empty(), "{:?}", info.degradations);
        layout::geometry_fingerprint(&pages)
    };
    let mut e = engine_at(doc(None), 1.0);
    let point = layout(&e);
    e.undo = UndoStack::new(doc(Some(',')), UNDO_CAP);
    let warm = layout(&e);
    assert_ne!(warm, point, "the comma stands on the stop");
    assert_eq!(warm, layout(&engine_at(doc(Some(',')), 1.0)));
}

/* ------------------------------------------------------------------ */
/* Columns of numbers (issue #882)                                      */

/// The cells of a page's tables, laid out: per table, per row, the cell's
/// one paragraph.
fn cell_paragraphs(e: &Engine, scale: f32) -> Vec<Vec<Vec<ParagraphBox>>> {
    let (pages, ..) = e.build_pages(scale, true, None).expect("layout");
    let tables = pages[0].blocks.iter().filter_map(LayoutBlock::as_table);
    tables
        .map(|t| {
            let rows = t.rows.iter();
            rows.map(|r| {
                let cells = r.cells.iter();
                cells
                    .map(|c| c.content[0].as_paragraph().expect("a paragraph").clone())
                    .collect()
            })
            .collect()
        })
        .collect()
}

/// What stands in front of the stop in each of [`NUMBER_CELL_TEXTS`]: a
/// number up to its decimal point or its last digit, a word whole.
const IN_FRONT: [&str; 6] = ["1,234", "12", "7", "abc", "-3", "5"];

/// Word's columns, cell by cell: one decimal stop takes the text of its cell
/// without a tab; two stops take nothing; a centred line is centred with the
/// room in front of its number; a right-aligned one ends at the cell's edge;
/// a right-to-left one counts from the right.
#[test]
fn a_decimal_stop_takes_the_numbers_of_its_cells_as_in_word() {
    let doc = read(&word_number_cells_docx());
    let cell_width = NUMBER_CELL_TWIPS as f32;
    for scale in SCALES {
        let e = engine_at(doc.clone(), scale);
        let tables = cell_paragraphs(&e, scale);
        for (row, (&text, front)) in NUMBER_CELL_TEXTS.iter().zip(IN_FRONT).enumerate() {
            let cells: Vec<&ParagraphBox> = tables[0][row].iter().chain(&tables[1][row]).collect();
            assert_eq!(cells.len(), NUMBER_CELL_COLUMNS.len());
            let (front, whole) = (arial_width(front), arial_width(text));
            let behind = whole - front;
            for (column, p) in cells.into_iter().enumerate() {
                /* The text starts here, from the cell's leading edge. */
                let expected = match column {
                    0 => 1000.0 - front,
                    1 | 2 => 0.0,
                    3 => (cell_width - 1000.0 - behind) / 2.0 + 1000.0 - front,
                    /* The tab typed there: the next test. */
                    4 => continue,
                    5 => (300.0 - front).max(0.0),
                    /* The end of the text is its leading edge here, and `5 kg`
                    has its number there. */
                    6 if text == "5 kg" => 1000.0,
                    /* A minus sign reads before the number there: to the
                    right of its fraction. */
                    6 if text == "-3.25" => 1000.0 - behind - arial_width("-"),
                    6 => 1000.0 - behind,
                    _ => cell_width - whole,
                };
                let lines = pieces(p, text, scale);
                assert_eq!(lines.len(), 1, "column {column} {text:?} at {scale}");
                let piece = &lines[0][0];
                assert!(
                    (piece.lo - expected).abs() < 1.0,
                    "column {column} {text:?} at {scale}: {piece:?}, not {expected}"
                );
            }
        }
    }
}

/// The tab typed in front of the number goes on from the stop to the next
/// automatic one (72 pt), where the word is cut; the line it goes on in leads
/// in to the stop again.
#[test]
fn a_typed_tab_goes_on_from_the_cells_stop_and_every_line_leads_in() {
    let e = engine_at(read(&word_number_cells_docx()), 1.0);
    let table = &cell_paragraphs(&e, 1.0)[0];
    let word: [(&str, Option<(&str, &str)>); 6] = [
        ("1", Some((",234.50", ",234"))),
        ("1", Some(("2.5", "2"))),
        ("7", None),
        ("a", Some(("bc", "bc"))),
        ("-", Some(("3.25", "3"))),
        ("5", Some(("kg", "kg"))),
    ];
    for (row, (first, second)) in word.into_iter().enumerate() {
        let text = format!("\t{}", NUMBER_CELL_TEXTS[row]);
        let lines = pieces(&table[row][4], &text, 1.0);
        assert_eq!(lines[0][1].text.trim_end(), first, "row {row}");
        assert!((lines[0][1].lo - 1440.0).abs() < 1.0, "{:?}", lines[0]);
        assert_eq!(lines.len(), 1 + usize::from(second.is_some()), "row {row}");
        if let Some((text, front)) = second {
            assert_eq!(lines[1][0].text, text);
            let at = lines[1][0].lo + arial_width(front);
            assert!((at - 1000.0).abs() < 1.0, "row {row} line 2: {at}");
        }
    }
}

/// Outside a table the same paragraph stands at the margin, and the two are
/// different entries of the layout caches: laid out in one engine, in either
/// order, each has its own box.
#[test]
fn the_same_paragraph_outside_a_table_is_not_moved() {
    let paragraph = || {
        let mut p = engine::Paragraph {
            text: "12.50".into(),
            ..Default::default()
        };
        p.props.tab_stops = vec![engine::TabStop {
            position_pt: 100.0,
            kind: engine::TabKind::Decimal,
            leader: engine::TabLeader::None,
        }];
        p
    };
    /* A cell as wide as the page's text, without padding: every other input
    of the two boxes is the same. */
    let width = {
        let e = engine_at(DocumentTree::from_text("x"), 1.0);
        body_paragraphs(&e, 1.0)[0].size.width
    };
    let table = || {
        let mut table = one_cell_table("");
        if let engine::Block::Table(t) = &mut table {
            t.grid = vec![(width * 20.0).round() as i32];
            t.props.layout = engine::TableLayout::Fixed;
            t.props.cell_margins = engine::CellMargins {
                top_twips: Some(0),
                left_twips: Some(0),
                bottom_twips: Some(0),
                right_twips: Some(0),
            };
            t.rows[0].cells[0].blocks = vec![engine::Block::Paragraph(paragraph())];
        }
        table
    };
    for table_first in [true, false] {
        let mut doc = DocumentTree::from_text("");
        let body = engine::Block::Paragraph(paragraph());
        doc.blocks = if table_first {
            [table(), body].into_iter().collect()
        } else {
            [body, table()].into_iter().collect()
        };
        let e = engine_at(doc, 1.0);
        let body = &body_paragraphs(&e, 1.0)[0];
        let cell = &cell_paragraphs(&e, 1.0)[0][0][0];
        let start = |p: &ParagraphBox| pieces(p, "12.50", 1.0)[0][0].lo;
        assert!(start(body).abs() < 0.01, "{table_first}: {}", start(body));
        /* "12" ends at 100 pt. */
        assert!(start(cell) > 1000.0, "{table_first}: {}", start(cell));
    }
}

/// The caret of such a cell: in an empty one it stands where the number will
/// end its integer part, in front of a number at its first digit.
#[test]
fn the_caret_of_a_number_cell_stands_in_front_of_the_number() {
    for scale in SCALES {
        let mut doc = DocumentTree::from_text("x");
        let mut table = one_cell_table("");
        if let engine::Block::Table(t) = &mut table
            && let engine::Block::Paragraph(p) = &mut t.rows[0].cells[0].blocks[0]
        {
            p.props.tab_stops = vec![engine::TabStop {
                position_pt: 50.0,
                kind: engine::TabKind::Decimal,
                leader: engine::TabLeader::None,
            }];
        }
        doc.blocks.push_front(table);
        let mut e = engine_at(doc, scale);
        let caret_x = |evt: Event| match evt {
            Event::SelectionChanged { caret, .. } => caret.x,
            other => panic!("{other:?}"),
        };
        let place = |e: &mut Engine, offset: u32| {
            let at = BridgeLogicalPos {
                path: BridgeBlockPath {
                    steps: vec![
                        BridgePathStep::Block { idx: 0 },
                        BridgePathStep::Cell { row: 0, col: 0 },
                        BridgePathStep::Block { idx: 0 },
                    ],
                },
                offset,
            };
            let range = BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            };
            caret_x(apply(e, Command::SetSelection { range, caret: at }))
        };
        /* The document's own text size, not the 10 pt of the fixtures. */
        let size = e.layout_cfg.as_ref().expect("a layout config").px_size;
        let width = |text: &str| arial_width(text) / 20.0 * size / 10.0 * scale;
        let stop = place(&mut e, 0);
        let mut last = stop;
        for (typed, behind) in [("1", ""), ("2", ""), (".", "."), ("5", ".5")] {
            let text = typed.to_string();
            last = caret_x(apply(&mut e, Command::InsertText { at: None, text }));
            let want = stop + width(behind);
            assert!(
                (last - want).abs() < 0.05,
                "{typed} at {scale}: {last}, {want}"
            );
        }
        let start = place(&mut e, 0);
        assert!(
            (last - start - width("12.5")).abs() < 0.1,
            "{start} .. {last}"
        );
    }
}

/* ------------------------------------------------------------------ */
/* Bar stops (issue #880)                                               */

/// The upright black lines of a page's display list, `[x0, y0, x1, y1]`, each
/// with its place in the list.
fn upright_lines(scene: &render::scene::DisplayList) -> Vec<(usize, [f32; 4])> {
    let cmds = scene.cmds.iter().enumerate();
    cmds.filter_map(|(i, c)| match c {
        render::scene::DisplayCmd::FillRect { rect, paint }
            if paint.solid_rgba8() == Some([0, 0, 0, 255])
                && rect.width() < 2.0
                && rect.height() > 5.0 =>
        {
            let r = [rect.x0, rect.y0, rect.x1, rect.y1];
            Some((i, r.map(|v| v as f32)))
        }
        _ => None,
    })
    .collect()
}

/// `p`'s band on its page, its own spacing included: `(top, bottom)`.
fn spaced_band(p: &ParagraphBox, base_y: f32) -> (f32, f32) {
    let top = base_y + p.origin.y;
    (
        top - p.flow.space_before,
        top + p.size.height + p.flow.space_after,
    )
}

/// `got` covers whole pixels (issue #989), none further from `want`.
#[track_caller]
fn same_rect(got: [f32; 4], want: [f32; 4], what: &str) {
    let on = |(a, b): (&f32, f32)| a.fract() == 0.0 && (a - b).abs() < 1.0;
    let near = got.iter().zip(want).all(on);
    assert!(near, "{what}: {got:?}, not {want:?}");
}

/// Word's page: half a point wide, at the stop's position, over the paragraph
/// and its spacing (three paragraphs with one bar show ONE line), under the
/// text, which it does not move; mirrored in a right-to-left paragraph,
/// measured from the cell in a table.
#[test]
fn a_bar_is_a_line_over_its_paragraph_and_the_spacing() {
    let doc = read(&word_bars_docx());
    for scale in SCALES {
        let e = engine_at(doc.clone(), scale);
        let (pages, ..) = e.build_pages(scale, true, None).expect("layout");
        let page = &pages[0];
        let (left, top) = (page.margins.left, page.margins.top);
        let bar = BAR_TWIPS as f32 / 20.0 * scale;
        let width = (0.5 * scale).max(1.0);
        let scene = render::scene::build_document_scene(&pages[..1], 0.0);
        let lines = upright_lines(&scene);
        assert_eq!(lines.len(), 5, "at {scale}: {lines:?}");

        let paragraphs: Vec<&ParagraphBox> = page
            .blocks
            .iter()
            .filter_map(LayoutBlock::as_paragraph)
            .collect();
        for i in 0..3 {
            let (y0, y1) = spaced_band(paragraphs[i], top);
            let x = left + bar;
            let what = format!("paragraph {i} at {scale}");
            same_rect(lines[i].1, [x, y0, x + width, y1], &what);
        }
        /* The first paragraph's space-before is on the page, and the three
        lines meet. */
        assert!((lines[0].1[1] - top).abs() < 1.0, "at {scale}: {lines:?}");
        for i in 0..2 {
            assert!(lines[i].1[3] >= lines[i + 1].1[1] - 0.02, "{lines:?}");
        }
        let (y0, y1) = spaced_band(paragraphs[4], top);
        let x = page.size.width - page.margins.right - bar;
        same_rect(lines[3].1, [x - width, y0, x, y1], "right to left");
        let table = page
            .blocks
            .iter()
            .find_map(LayoutBlock::as_table)
            .expect("table");
        let cell = &table.rows[0].cells[0];
        let x = left + table.origin.x + cell.origin.x + cell.padding_left + bar;
        let y = top + table.origin.y + cell.origin.y + cell.padding_top;
        let (y0, y1) = spaced_band(cell.content[0].as_paragraph().expect("paragraph"), y);
        same_rect(lines[4].1, [x, y0, x + width, y1], "in a cell");

        /* Under the text. */
        let cmds = scene.cmds.iter();
        let first_text = cmds
            .into_iter()
            .position(|c| matches!(c, render::scene::DisplayCmd::DrawGlyphRun(_)));
        assert!(lines[0].0 < first_text.expect("text"));

        /* It is no stop: the tabs of the third paragraph go to the real ones
        in front of it and behind it. */
        let third = &pieces(paragraphs[2], "third\tx\ty", scale)[0];
        assert!((third[1].lo - 1200.0).abs() < 1.0, "{third:?}");
        assert!((third[2].lo - 2800.0).abs() < 1.0, "{third:?}");
    }
}

/// The page of Word's own tab stops has one bar, at 5000 twips.
#[test]
fn the_bar_of_words_tab_page_is_drawn() {
    let doc = read(&format_docx::test_fixtures::word_tabs_docx());
    for scale in SCALES {
        let e = engine_at(doc.clone(), scale);
        let (pages, ..) = e.build_pages(scale, true, None).expect("layout");
        let page = &pages[0];
        let scene = render::scene::build_document_scene(&pages[..1], 0.0);
        let barred = |b: &&LayoutBlock| b.as_paragraph().is_some_and(|p| !p.bars.is_empty());
        let block = page
            .blocks
            .iter()
            .find(barred)
            .expect("the bar's paragraph");
        let (y0, y1) = spaced_band(block.as_paragraph().expect("paragraph"), page.margins.top);
        let x = page.margins.left + 250.0 * scale;
        let lines = upright_lines(&scene);
        assert_eq!(lines.len(), 1, "at {scale}: {lines:?}");
        same_rect(
            lines[0].1,
            [x, y0, x + (0.5 * scale).max(1.0), y1],
            "the bar",
        );
    }
}

/// In the PDF: half a point, under the text, an artifact in a tagged export.
#[test]
fn a_bar_is_stroked_in_the_pdf_as_an_artifact() {
    let e = engine_at(read(&word_bars_docx()), 1.0);
    let stream = |profile| {
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("export");
        };
        format_pdf::test_support::content_streams(&bytes)
            .iter()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect::<String>()
    };
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let page = &pages[0];
    let line = "0 0 0 RG\n0.5 w\n";
    let plain = stream(format_pdf::PdfProfile::Plain);
    let lines: Vec<Vec<f32>> = plain
        .match_indices(line)
        .map(|(at, _)| {
            let ops = plain[at + line.len()..].split_whitespace();
            ops.filter_map(|t| t.parse().ok()).take(4).collect()
        })
        .collect();
    assert_eq!(lines.len(), 5, "{plain}");
    let first = page.blocks[0].as_paragraph().expect("paragraph");
    let (y0, y1) = spaced_band(first, page.margins.top);
    /* `x y m x y l`, up from the page's bottom, the line's centre. */
    let x = page.margins.left + 100.25;
    let want = [x, page.size.height - y0, x, page.size.height - y1];
    let near = lines[0].iter().zip(want).all(|(a, b)| (a - b).abs() < 0.02);
    assert!(near, "{:?}, not {want:?}", lines[0]);
    assert!(plain.find(line) < plain.find("BT"), "under the text");

    let tagged = stream(format_pdf::PdfProfile::Ua1);
    assert_eq!(tagged.matches(line).count(), 5);
    for (at, _) in tagged.match_indices(line) {
        let open = tagged[..at].rfind("/Artifact").expect("artifact opened");
        assert!(!tagged[open..at].contains("EMC"), "outside an artifact");
    }
}

/// A paragraph that runs over a page break has the line on both pages.
#[test]
fn a_bar_goes_on_over_a_page_break() {
    let mut doc = DocumentTree::from_text(&vec!["line"; 120].join("\u{2028}"));
    if let Some(engine::Block::Paragraph(p)) = doc.blocks.get_mut(0) {
        p.props.tab_stops = vec![engine::TabStop {
            position_pt: 100.0,
            kind: engine::TabKind::Bar,
            leader: engine::TabLeader::None,
        }];
    }
    let e = engine_at(doc, 1.0);
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    assert!(pages.len() > 1);
    for page in &pages {
        let part = page.blocks[0].as_paragraph().expect("paragraph");
        let scene = render::scene::build_document_scene(std::slice::from_ref(page), 0.0);
        let (y0, y1) = spaced_band(part, page.margins.top);
        let x = page.margins.left + 100.0;
        let lines = upright_lines(&scene);
        assert_eq!(lines.len(), 1);
        same_rect(lines[0].1, [x, y0, x + 1.0, y1], "one page's part");
    }
}
