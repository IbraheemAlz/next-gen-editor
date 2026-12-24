//! Issues #1019 / #1026 — the colour of text that names none on what it
//! stands on, and a highlight that is not shading: on the page, at the caret
//! and in the file. The colours are the ones measured in Word for the web.

use super::*;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

const DARK_SHD: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="1F3864"/>"#;
const WHITE_SHD: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="FFFFFF"/>"#;

fn run(props: &str, text: &str) -> String {
    format!(r#"<w:r><w:rPr>{props}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn para(props: &str, runs: &str) -> String {
    format!("<w:p><w:pPr>{props}</w:pPr>{runs}</w:p>")
}

fn table(cells: &[(&str, String)]) -> String {
    let grid = "<w:gridCol w:w=\"3000\"/>".repeat(cells.len());
    let cells: String = cells
        .iter()
        .map(|(props, blocks)| format!("<w:tc><w:tcPr>{props}</w:tcPr>{blocks}</w:tc>"))
        .collect();
    format!("<w:tbl><w:tblGrid>{grid}</w:tblGrid><w:tr>{cells}</w:tr></w:tbl>")
}

fn open(body: &str) -> Engine {
    let docx = format_docx::test_fixtures::docx_with_body(body);
    crate::tests::test_engine_with_doc(format_docx::read_docx(&docx).expect("read").document)
}

/// The colour of every run of the paragraphs in `blocks`, cells included.
fn colors_in<'a>(blocks: impl Iterator<Item = &'a LayoutBlock>, out: &mut Vec<[u8; 4]>) {
    for block in blocks {
        match block {
            LayoutBlock::Paragraph(p) => {
                let runs = p.lines.iter().flat_map(|l| &l.runs);
                out.extend(runs.map(|r| r.attrs.color));
            }
            LayoutBlock::Table(t) => {
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    colors_in(c.content.iter(), out);
                }
            }
        }
    }
}

fn colors(e: &Engine) -> Vec<[u8; 4]> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let mut out = Vec::new();
    colors_in(pages.iter().flat_map(|p| &p.blocks), &mut out);
    out
}

fn cell_pos(steps: &[(u32, Option<(u32, u32)>)], offset: u32) -> BridgeLogicalPos {
    let steps = steps
        .iter()
        .flat_map(|&(idx, cell)| {
            std::iter::once(bridge::PathStep::Block { idx })
                .chain(cell.map(|(row, col)| bridge::PathStep::Cell { row, col }))
        })
        .collect();
    BridgeLogicalPos {
        path: bridge::BlockPath { steps },
        offset,
    }
}

fn caret_color(e: &mut Engine, at: BridgeLogicalPos) -> [u8; 4] {
    let set = Command::SetSelection {
        range: BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        },
        caret: at,
    };
    let Event::SelectionChanged { attrs_at_caret, .. } = apply(e, set) else {
        panic!("SelectionChanged");
    };
    let Color { r, g, b, a } = attrs_at_caret.color;
    [r, g, b, a]
}

/// Word's page, row by row: the nearest shading decides, a highlight never,
/// a colour of its own stays.
#[test]
fn text_without_a_colour_shows_on_what_it_stands_on() {
    let red = r#"<w:color w:val="FF0000"/>"#;
    let auto = r#"<w:color w:val="auto"/>"#;
    let yellow = r#"<w:highlight w:val="yellow"/>"#;
    let black = r#"<w:highlight w:val="black"/>"#;
    let plain = |t: &str| para("", &run("", t));
    let inner = table(&[("", plain("in")), (WHITE_SHD, plain("lit"))]);
    let body = [
        plain("paper"),
        para(
            "",
            &(run(black, "a") + &run(DARK_SHD, "b") + &run(red, "c")),
        ),
        para(
            DARK_SHD,
            &(run("", "a") + &run(auto, "b") + &run(WHITE_SHD, "c")),
        ),
        table(&[
            (
                DARK_SHD,
                para("", &(run("", "a") + &run(yellow, "b") + &run(red, "c"))),
            ),
            (DARK_SHD, para(WHITE_SHD, &run("", "lit"))),
            (DARK_SHD, inner + "<w:p/>"),
            ("", plain("paper")),
        ]),
        "<w:p/>".to_owned(),
    ]
    .concat();
    let e = open(&body);
    let expected = [
        vec![BLACK],
        vec![BLACK, WHITE, RED],
        vec![WHITE, WHITE, BLACK],
        vec![WHITE, WHITE, RED],
        vec![BLACK],
        vec![WHITE, BLACK],
        vec![BLACK],
    ];
    assert_eq!(colors(&e), expected.concat());
}

/// The caret has the colour the next letter gets, and so does the toolbar.
#[test]
fn the_caret_reads_the_colour_the_text_has() {
    let plain = |t: &str| para("", &run("", t));
    let inner = table(&[("", plain("in")), (WHITE_SHD, plain("lit"))]);
    let body = [
        plain("paper"),
        para("", &(run(DARK_SHD, "dark") + &run("", "light"))),
        table(&[(DARK_SHD, plain("cell") + &inner + "<w:p/>")]),
        "<w:p/>".to_owned(),
    ]
    .concat();
    let mut e = open(&body);
    let first = Some((0, 0));
    assert_eq!(caret_color(&mut e, bpos_top(0, 2)), BLACK);
    assert_eq!(caret_color(&mut e, bpos_top(1, 2)), WHITE, "the run's own");
    assert_eq!(caret_color(&mut e, bpos_top(1, 6)), BLACK);
    let cell = |steps: &[(u32, Option<(u32, u32)>)]| cell_pos(steps, 1);
    assert_eq!(caret_color(&mut e, cell(&[(2, first), (0, None)])), WHITE);
    let nested = [(2, first), (1, first), (0, None)];
    assert_eq!(caret_color(&mut e, cell(&nested)), WHITE);
    let nested = [(2, first), (1, Some((0, 1))), (0, None)];
    assert_eq!(caret_color(&mut e, cell(&nested)), BLACK);
}

/// Shading a cell turns its text over at once, undo turns it back, and the
/// file never hears of it: the colour is read, not written.
#[test]
fn shading_a_cell_turns_its_text_white_and_undo_black() {
    let plain = |t: &str| para("", &run("", t));
    let mut e = open(&(table(&[("", plain("one")), ("", plain("two"))]) + &plain("end")));
    assert_eq!(colors(&e), [BLACK; 3]);
    let shade = |color| Command::SetCellShading {
        table_path: bridge::BlockPath {
            steps: vec![bridge::PathStep::Block { idx: 0 }],
        },
        row: 0,
        col: 1,
        color,
    };
    let dark = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    apply(&mut e, shade(Some(dark)));
    assert_eq!(colors(&e), [BLACK, WHITE, BLACK]);
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("saved");
    };
    let saved = format_docx::read_docx(&bytes).expect("reread").document;
    let mut again = crate::tests::test_engine_with_doc(saved);
    assert_eq!(colors(&again), [BLACK, WHITE, BLACK]);
    let at = cell_pos(&[(0, Some((0, 1))), (0, None)], 1);
    let engine::Block::Table(t) = &again.undo.current().blocks[0] else {
        panic!("a table");
    };
    let cell = t.rows[0].cells[1].blocks[0].as_paragraph().expect("text");
    assert_eq!(cell.style_at(1).color, None, "the file names no colour");
    assert_eq!(caret_color(&mut again, at), WHITE);
    apply(&mut e, Command::Undo);
    assert_eq!(colors(&e), [BLACK; 3]);
}

/// Text in a text box stands on the box; one without a fill lets what is
/// around it through, in the layout and at the caret.
#[test]
fn text_in_a_box_stands_on_the_box() {
    let story = |fill, body| {
        Box::new(engine::TextBoxStory {
            body,
            fill,
            ..Default::default()
        })
    };
    let text = |text: &str| engine::Paragraph {
        text: text.into(),
        ..Default::default()
    };
    let boxed = |story| engine::Paragraph {
        inline_objects: vec![engine::InlineObject {
            at: 0,
            kind: engine::InlineKind::TextBox {
                width_emu: 1_828_800,
                height_emu: 914_400,
                story,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        }],
        ..text("\u{FFFC}")
    };
    let block = engine::Block::Paragraph;
    let clear = story(None, vec![block(text("clear"))]);
    let dark = story(
        Some([0, 0, 0, 255]),
        vec![block(text("dark")), block(boxed(clear))],
    );
    let doc = DocumentTree::from_blocks(vec![block(text("paper")), block(boxed(dark))]);
    let hop = |n: u32| (EngineBlockPath::top(n), 0);
    let mut at = engine::StoryRef {
        root: engine::StoryRoot::Body,
        boxes: vec![hop(1)],
    };
    let ground = Some([0, 0, 0, 255]);
    assert_eq!(doc.text_box_look(&at), (None, ground));
    at.boxes.push(hop(1));
    assert_eq!(doc.text_box_look(&at), (None, ground));
    at.boxes[0] = hop(0);
    assert_eq!(doc.text_box_look(&at), (None, None), "no such box");

    let e = crate::tests::test_engine_with_doc(doc);
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let painted: Vec<[u8; 4]> = render::scene::build_document_scene(&pages, 0.0)
        .cmds
        .iter()
        .filter_map(|c| match c {
            render::scene::DisplayCmd::DrawGlyphRun(run) => run.paint.solid_rgba8(),
            _ => None,
        })
        .collect();
    assert_eq!(painted, [BLACK, WHITE, WHITE]);
}

#[test]
fn a_dark_page_turns_its_text_white() {
    let mut e = open(&para("", &run("", "page")));
    let mut doc = e.undo.current().clone();
    doc.settings.page_color = Some([0x20, 0x20, 0x20]);
    assert_eq!(page_ground(&doc), None, "a colour nobody shows");
    doc.settings.display_background = true;
    e = crate::tests::test_engine_with_doc(doc);
    assert_eq!(colors(&e), [WHITE]);
    assert_eq!(caret_color(&mut e, bpos_top(0, 1)), WHITE);
}

/// The marks an overlay tints stay visible as such: a link on a dark ground
/// is blue, not white, and a list marker is white like its text.
#[test]
fn links_keep_their_colour_and_markers_follow_the_text() {
    let mut e = open(&para(DARK_SHD, &run("", "linked item")));
    let whole = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(0, 11),
    };
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(whole),
            kind: bridge::ListKind::Bullet,
        },
    );
    let marker = |e: &Engine| {
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let LayoutBlock::Paragraph(p) = &pages[0].blocks[0] else {
            panic!("a paragraph");
        };
        p.marker.as_ref().expect("a marker").line.runs[0]
            .attrs
            .color
    };
    assert_eq!(marker(&e), WHITE);
    let mut p = e.undo.current().blocks[0]
        .as_paragraph()
        .expect("p")
        .clone();
    p.hyperlinks.push(engine::Hyperlink {
        start: 0,
        end: 6,
        target: "https://example.com".into(),
        ..Default::default()
    });
    let spans = apply_hyperlink_overlay(
        build_style_spans(&p, StyleContext::of(e.undo.current()), 12.0, 1.0),
        &p.hyperlinks,
    );
    assert_eq!(spans[0].color, HYPERLINK_BLUE);
    assert_eq!(spans.last().expect("the rest").color, WHITE);
}
