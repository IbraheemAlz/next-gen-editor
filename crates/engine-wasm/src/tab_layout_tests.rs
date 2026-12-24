//! Issues #639 / #807 / #808 — tab stops through the engine: the document's
//! own automatic grid at every scale and in every story, the caret the Tab
//! key leaves, and Word's print rendering of a page of tabs next to ours.
//! The rules themselves are pinned in `layout::tabs` (`tab_tests.rs`).

use super::*;
use format_docx::test_fixtures::{
    TAB_GRID_TEXTS, TAB_GRID_TWIPS, WORD_TABS, WORD_TABS_TEXT_WIDTH_TWIPS, default_tab_stop_docx,
    word_tabs_docx,
};

/// Screen at 100 % on an ordinary display (and the PDF), at 150 %, and on a
/// high-DPI display.
pub(super) const SCALES: [f32; 3] = [1.0, 1.5, 2.0];

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

pub(super) fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// A native engine at `scale` holding `doc`, with the faces of the page
/// under test: Liberation Sans (Arial's advances) and an Arabic face.
pub(super) fn engine_at(doc: DocumentTree, scale: f32) -> Engine {
    let mut e = tests::test_engine_with_doc(doc);
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-arabic".to_string(), amiri).expect("amiri");
    e.fonts.insert("test-arabic".to_string(), Arc::new(font));
    /* Text naming no family takes the Latin face, as in the shell. */
    e.font_priority =
        HashMap::from([(text_pipeline::Script::Latin, vec!["test-latin".to_string()])]);
    let cfg = e.layout_cfg.as_mut().expect("a layout config");
    cfg.scale = scale;
    cfg.base_scale = scale;
    e
}

pub(super) fn read(bytes: &[u8]) -> DocumentTree {
    format_docx::read_docx(bytes).expect("read").document
}

/// The text between two tabs of a line, and the edges of its ink-bearing
/// glyphs (a trailing space hangs), in twips from the leading text margin:
/// from the left edge of an LTR paragraph, from the right of an RTL one.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Piece {
    pub(super) text: String,
    pub(super) lo: f32,
    pub(super) hi: f32,
}

/// `p`'s lines, each cut at its tabs. `text` is the paragraph's source.
pub(super) fn pieces(p: &ParagraphBox, text: &str, scale: f32) -> Vec<Vec<Piece>> {
    let twips = 20.0 / scale;
    let rtl = p.direction == ShapingDirection::Rtl;
    p.lines
        .iter()
        .map(|line| {
            let mut glyphs: Vec<(usize, f32, f32)> = Vec::new();
            let mut pen = line.origin.x;
            for run in &line.runs {
                for g in &run.glyphs {
                    let at = (run.source_range.start + g.cluster) as usize;
                    let (lo, hi) = (pen * twips, (pen + g.x_advance) * twips);
                    let width = p.size.width * twips;
                    glyphs.push(match rtl {
                        true => (at, width - hi, width - lo),
                        false => (at, lo, hi),
                    });
                    pen += g.x_advance;
                }
            }
            let start = line.source_start as usize;
            let end = line
                .runs
                .iter()
                .map(|r| r.source_range.end as usize)
                .max()
                .unwrap_or(start);
            let mut from = start;
            text[start..end]
                .split('\t')
                .map(|piece| {
                    let ink = from..from + piece.trim_end_matches(' ').len();
                    from += piece.len() + 1;
                    let of_piece = || glyphs.iter().filter(|g| ink.contains(&g.0));
                    Piece {
                        text: piece.to_string(),
                        lo: of_piece().map(|g| g.1).fold(f32::INFINITY, f32::min),
                        hi: of_piece().map(|g| g.2).fold(f32::NEG_INFINITY, f32::max),
                    }
                })
                .collect()
        })
        .collect()
}

fn tabbed(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

pub(super) fn one_cell_table(text: &str) -> engine::Block {
    engine::Block::Table(engine::Table {
        grid: vec![4000],
        rows: vec![engine::TableRow {
            cells: vec![engine::TableCell {
                blocks: vec![tabbed(text)],
                ..Default::default()
            }],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

/// The body's paragraphs, laid out at `scale` as the screen shows them (an
/// IME preview included).
pub(super) fn body_paragraphs(e: &Engine, scale: f32) -> Vec<ParagraphBox> {
    let (pages, ..) = e.build_pages(scale, true, None).expect("layout");
    pages
        .iter()
        .flat_map(|page| page.blocks.iter())
        .filter_map(LayoutBlock::as_paragraph)
        .cloned()
        .collect()
}

/* ------------------------------------------------------------------ */
/* Word's own page                                                      */

/// The edge of a [`Piece`] a tab stop puts in place.
#[derive(Debug, Clone, Copy)]
enum Edge {
    Start,
    End,
    Centre,
    /// The decimal point.
    Point,
}

/// `(paragraph of WORD_TABS, line, piece, edge, where the rule puts it,
/// where Word's ink is)`, twips from the leading text margin. Word's
/// numbers were read off its print rendering (Word for the web, Reading
/// View, 2026-12-24) to about 10 twips; a glyph's ink stands up to 30
/// inside its advance.
const WORD: [(usize, usize, usize, Edge, f32, f32); 32] = [
    /* The automatic grid counts from the margin: 1000, 2000, 3000. */
    (0, 0, 1, Edge::Start, 1000.0, 1003.0),
    (0, 0, 2, Edge::Start, 2000.0, 2002.0),
    (0, 0, 3, Edge::Start, 3000.0, 3001.0),
    /* First line in by 700: the stop at 2500 is still at 2500. */
    (1, 0, 0, Edge::Start, 700.0, 704.0),
    (1, 0, 1, Edge::Start, 2500.0, 2492.0),
    /* A hanging indent is a stop, before the grid's 1000. */
    (2, 0, 0, Edge::Start, 700.0, 704.0),
    (2, 0, 1, Edge::Start, 1400.0, 1413.0),
    (2, 1, 0, Edge::Start, 1400.0, 1403.0),
    /* The paragraph's own stop comes first, then the indent. */
    (3, 0, 0, Edge::Start, 800.0, 804.0),
    (3, 0, 1, Edge::Start, 1500.0, 1513.0),
    (3, 0, 2, Edge::Start, 2200.0, 2202.0),
    /* The label ran past the indent: on to the grid. */
    (4, 0, 0, Edge::Start, 700.0, 704.0),
    (4, 0, 1, Edge::Start, 3000.0, 3011.0),
    /* Aligned stops. */
    (5, 0, 1, Edge::End, 9000.0, 8985.0),
    (7, 0, 1, Edge::Start, 3805.0, 3810.0),
    (7, 0, 1, Edge::Centre, 4500.0, 4500.0),
    (7, 0, 2, Edge::End, 9000.0, 8985.0),
    (8, 0, 1, Edge::Point, 3000.0, 3000.0),
    (9, 0, 1, Edge::Point, 3000.0, 3000.0),
    /* A right stop outside the right indent, inside the margin. */
    (11, 0, 1, Edge::End, 9000.0, 8995.0),
    /* A tab takes its real width: `near` no longer fits. */
    (12, 0, 1, Edge::Start, 9000.0, 8995.0),
    /* A bar is no stop. */
    (13, 0, 1, Edge::Start, 6000.0, 5998.0),
    (14, 0, 1, Edge::Start, 4000.0, 4000.0),
    /* Measured from the margin, then the line is centred. */
    (15, 0, 0, Edge::Start, 3341.0, 3351.0),
    (15, 0, 1, Edge::End, 6165.0, 6148.0),
    /* Right-to-left: everything counts from the right margin. */
    (16, 0, 1, Edge::Start, 1000.0, 1001.0),
    (16, 0, 2, Edge::Start, 2000.0, 2030.0),
    (17, 0, 1, Edge::Start, 2500.0, 2519.0),
    (18, 0, 1, Edge::End, 9000.0, 8992.0),
    (19, 0, 1, Edge::Centre, 4500.0, 4507.0),
    (20, 0, 0, Edge::Start, 700.0, 711.0),
    (20, 0, 1, Edge::Start, 1400.0, 1410.0),
];

/// The paragraphs of [`WORD_TABS`] Word breaks into several lines, and the
/// text it puts on each. Every other one is a single line.
const WORD_LINES: [(usize, &[&str]); 5] = [
    (
        2,
        &[
            "3a\thanging 700 at 1400: the tab goes to 1400? and this text wraps to a second \
             line that starts ",
            "at the indent of the paragraph, 1400 twips",
        ],
    ),
    /* Too long for its right stop: the tab gives its room back and the
    line fills on to the margin, an ordinary word wrap. */
    (
        6,
        &[
            "7 left\tright stop at 9000 and then a text that is far too long to fit in front \
             of the stop so that it has to wrap ",
            "somewhere, where?",
        ],
    ),
    /* A stop past the margin: the tab has a line to itself. */
    (10, &["10", "\t", "stop beyond the right margin (10500)"]),
    (
        12,
        &[
            "12 a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a \
             a a a a a a a a a\ttab ",
            "near the end of the line",
        ],
    ),
    (
        14,
        &[
            "14 justified line with a\ttab in it and then enough text to make this line wrap \
             so that it ",
            "is justified up to its right edge, really",
        ],
    ),
];

/// The whole reference page: every line holds the words Word puts on it,
/// and every tabbed text stands where Word's ink is, at every scale.
#[test]
fn tabs_stand_where_word_puts_them() {
    for scale in SCALES {
        let e = engine_at(read(&word_tabs_docx()), scale);
        let laid = body_paragraphs(&e, scale);
        assert_eq!(laid.len(), WORD_TABS.len(), "one page of paragraphs");
        let lines: Vec<Vec<Vec<Piece>>> = laid
            .iter()
            .zip(&WORD_TABS)
            .map(|(p, (_, text))| pieces(p, text, scale))
            .collect();

        for (i, (_, text)) in WORD_TABS.iter().enumerate() {
            let on_lines: Vec<String> = lines[i]
                .iter()
                .map(|l| {
                    let pieces: Vec<&str> = l.iter().map(|p| p.text.as_str()).collect();
                    pieces.join("\t")
                })
                .collect();
            match WORD_LINES.iter().find(|(row, _)| *row == i) {
                Some((_, word)) => assert_eq!(on_lines, *word, "row {i} at {scale}"),
                None => assert_eq!(on_lines, [*text], "row {i} at {scale}"),
            }
        }

        for (row, line, piece, edge, rule, word) in WORD {
            let p = &lines[row][line][piece];
            let ours = match edge {
                Edge::Start => p.lo,
                Edge::End => p.hi,
                Edge::Centre => (p.lo + p.hi) / 2.0,
                Edge::Point => {
                    let (whole, _) = p.text.split_once('.').expect("a decimal number");
                    p.lo + digits_width(whole.len())
                }
            };
            let what = format!("row {row} line {line} {:?} {edge:?} at {scale}", p.text);
            assert!((ours - rule).abs() < 1.0, "{what}: {ours}, not {rule}");
            assert!((ours - word).abs() <= 31.0, "{what}: {ours}, Word {word}");
        }
    }
}

/// `n` digits of Arial 10 pt, twips (0.556 em each).
fn digits_width(n: usize) -> f32 {
    n as f32 * 0.556_15 * 200.0
}

/// A justified line with a tab keeps the spaces in front of it natural and
/// stretches the text behind it to the right margin; the line that wrapped
/// behind an over-long right-aligned text ends inside the margin.
#[test]
fn a_justified_line_stretches_only_behind_its_tab_as_in_word() {
    let e = engine_at(read(&word_tabs_docx()), 1.0);
    let laid = body_paragraphs(&e, 1.0);
    let row = |i: usize| pieces(&laid[i], WORD_TABS[i].1, 1.0);

    let justified = row(14);
    let (label, text) = (&justified[0][0], &justified[0][1]);
    /* "14 justified line with a" at its natural width. */
    assert!((label.hi - 1901.1).abs() < 1.0, "{label:?}");
    assert!(
        (text.hi - WORD_TABS_TEXT_WIDTH_TWIPS as f32).abs() < 1.0,
        "{text:?}"
    );

    let too_long = &row(6)[0];
    assert!((too_long[0].hi - 433.6).abs() < 1.0, "{too_long:?}");
    assert!(
        too_long[1].hi <= WORD_TABS_TEXT_WIDTH_TWIPS as f32,
        "nothing past the margin: {too_long:?}"
    );
}

/* ------------------------------------------------------------------ */
/* The document's own grid (issue #639)                                 */

/// `<w:defaultTabStop w:val="360"/>`: a quarter-inch grid, the same at every
/// scale. The hanging label's tab goes to its indent (480), past the grid's
/// first stop at 360.
#[test]
fn the_documents_own_default_tab_stop_is_the_grid_at_every_scale() {
    let doc = read(&default_tab_stop_docx());
    assert_eq!(doc.settings.default_tab_stop, Some(TAB_GRID_TWIPS));
    for scale in SCALES {
        let e = engine_at(doc.clone(), scale);
        let laid = body_paragraphs(&e, scale);
        let starts = |i: usize| -> Vec<(String, i32)> {
            pieces(&laid[i], TAB_GRID_TEXTS[i], scale)[0]
                .iter()
                .filter(|p| !p.text.is_empty())
                .map(|p| (p.text.clone(), p.lo.round() as i32))
                .collect()
        };
        assert_eq!(
            starts(0),
            [
                ("one".into(), 360),
                ("two".into(), 1080),
                ("three".into(), 1800)
            ],
            "at {scale}"
        );
        assert_eq!(
            starts(1),
            [("1.".into(), 0), ("Hanging".into(), 480)],
            "at {scale}"
        );
    }
}

/// A document that says nothing has Word's half inch.
#[test]
fn a_document_without_the_setting_has_the_half_inch_grid() {
    for scale in SCALES {
        let e = engine_at(DocumentTree::from_text("\ta\tb"), scale);
        let laid = body_paragraphs(&e, scale);
        let line = &pieces(&laid[0], "\ta\tb", scale)[0];
        let starts: Vec<i32> = line[1..].iter().map(|p| p.lo.round() as i32).collect();
        assert_eq!(starts, [720, 1440], "at {scale}");
    }
}

/// The caret after the Tab key stands on the grid: at 100 % on an ordinary
/// display 36 px from the margin, on a high-DPI display 72 (it was 36
/// there too, half of what the PDF shows).
#[test]
fn the_caret_after_the_tab_key_stands_on_the_scaled_grid() {
    for scale in SCALES {
        for (grid, stop_pt) in [(None, 36.0), (Some(TAB_GRID_TWIPS), 18.0)] {
            let mut doc = DocumentTree::from_text("");
            doc.settings.default_tab_stop = grid;
            let mut e = engine_at(doc, scale);
            let caret_x = |evt: Event| match evt {
                Event::SelectionChanged { caret, .. } => caret.x,
                other => panic!("{other:?}"),
            };
            let margin = caret_x(e.selection_changed());
            let mut at = Vec::new();
            for _ in 0..3 {
                let evt = apply(
                    &mut e,
                    Command::InsertText {
                        at: None,
                        text: "\t".into(),
                    },
                );
                at.push(caret_x(evt) - margin);
            }
            for (i, x) in at.iter().enumerate() {
                let expected = stop_pt * scale * (i + 1) as f32;
                assert!((x - expected).abs() < 0.01, "{grid:?} at {scale}: {at:?}");
            }
        }
    }
}

/// Every story takes the document's grid: the body, a table cell, a
/// header, a footnote and a text box, each from its own leading edge.
#[test]
fn every_story_takes_the_documents_grid() {
    for scale in SCALES {
        let mut doc = DocumentTree::from_paragraphs(["\tbody".to_string(), "x".to_string()]);
        doc.settings.default_tab_stop = Some(TAB_GRID_TWIPS);
        doc.headers.insert("rIdHead".into(), vec![tabbed("\thead")]);
        doc.body_section.header_refs.default = Some("rIdHead".into());
        doc.blocks.push_back(one_cell_table("\tcell"));
        let mut e = engine_at(doc, scale);
        /* The note's and the box's text go in as typing into them. */
        let text_box = Command::InsertTextBox {
            at: Some(bpos_top(1, 0)),
            width_emu: 1_371_600,
            height_emu: 685_800,
        };
        for (enter, text) in [
            (
                Command::InsertFootnote {
                    at: Some(bpos_top(1, 1)),
                },
                "\tnote",
            ),
            (text_box, "\tbox"),
        ] {
            apply(&mut e, enter);
            let text = text.to_string();
            apply(&mut e, Command::InsertText { at: None, text });
            apply(&mut e, Command::ExitHeaderFooter);
        }

        let (pages, ..) = e.build_pages(scale, false, None).expect("layout");
        let page = &pages[0];
        let cell = page.blocks.iter().find_map(LayoutBlock::as_table);
        let cell = &cell.expect("the table").rows[0].cells[0].content[0];
        let head = &page.header.as_ref().expect("a header band").blocks[0];
        let note = &page.footnotes.entries[0].blocks[0];
        let frame = page.floats[0].text_box.as_deref().expect("the text box");
        for (word, block) in [
            ("body", &page.blocks[0]),
            ("cell", cell),
            ("head", head),
            /* Behind the note's own number. */
            ("note", note),
            ("box", &frame.blocks[0]),
        ] {
            let line = &block.as_paragraph().expect("a paragraph").lines[0];
            let glyphs: Vec<f32> = line
                .runs
                .iter()
                .flat_map(|r| r.glyphs.iter().map(|g| g.x_advance))
                .collect();
            let before = &glyphs[..glyphs.len() - word.len()];
            let at = (line.origin.x + before.iter().sum::<f32>()) * 20.0 / scale;
            assert!((at - 360.0).abs() < 0.5, "{word} at {scale}: {at}");
        }
    }
}

/// The IME preview behind a tab is laid out on the same stops the commit
/// gets: the text before the composition does not move.
#[test]
fn an_ime_preview_behind_a_tab_uses_the_documents_grid() {
    for scale in SCALES {
        let mut doc = DocumentTree::from_text("a\tb");
        doc.settings.default_tab_stop = Some(TAB_GRID_TWIPS);
        let mut e = engine_at(doc, scale);
        let p = bpos_top(0, 3);
        apply(
            &mut e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: p.clone(),
                    end: p.clone(),
                },
                caret: p,
            },
        );
        apply(&mut e, Command::BeginComposition { at: None });
        let composed = Command::UpdateComposition {
            text: "c".into(),
            target_range: None,
        };
        apply(&mut e, composed);
        let preview = pieces(&body_paragraphs(&e, scale)[0], "a\tbc", scale);
        assert_eq!(preview[0][1].text, "bc");
        assert_eq!(preview[0][1].lo.round() as i32, 360, "at {scale}");
        let commit = Command::EndComposition { commit: true };
        apply(&mut e, commit);
        let committed = pieces(&body_paragraphs(&e, scale)[0], "a\tbc", scale);
        assert_eq!(preview, committed, "at {scale}");
    }
}

/// The caches are keyed by content and the grid is an input: a document
/// with another `<w:defaultTabStop>` and otherwise identical paragraphs —
/// one of them in a table cell — is laid out afresh, not served the boxes
/// of the document before it.
#[test]
fn another_documents_grid_is_not_served_from_the_layout_caches() {
    let doc = |grid: Option<u32>| {
        let mut doc = DocumentTree::from_text("\tbody");
        doc.blocks.push_front(one_cell_table("\tcell"));
        doc.settings.default_tab_stop = grid;
        doc
    };
    let layout = |e: &Engine| {
        let _strict = StrictLayoutNotes::on();
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(info.degradations.is_empty(), "{:?}", info.degradations);
        layout::geometry_fingerprint(&pages)
    };
    let mut e = engine_at(doc(None), 1.0);
    let half_inch = layout(&e);
    e.undo = UndoStack::new(doc(Some(TAB_GRID_TWIPS)), UNDO_CAP);
    let warm = layout(&e);
    assert_ne!(warm, half_inch, "the grid moves the text");
    assert_eq!(warm, layout(&engine_at(doc(Some(TAB_GRID_TWIPS)), 1.0)));
}
