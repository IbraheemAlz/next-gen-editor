//! Issues #1060 / #955 — what a `<w:shd>` says, on the page, at the caret and
//! through the commands: colours only the theme names, patterns, "no color"
//! over a style's fill.

use crate::table_geometry_tests::{open, pages_at};
use crate::*;
use format_docx::test_fixtures::{shading_docx, themed_docx};
use render::scene::DisplayCmd;

const ACCENT1: [u8; 4] = [0x44, 0x72, 0xC4, 255];
const WHITE: [u8; 4] = [255; 4];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match Box::pin(fut).as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn at(steps: &[BridgePathStep]) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: steps.to_vec(),
    }
}

fn table_of(page: &PageBox, i: usize) -> &TableBox {
    let mut tables = page.blocks.iter().filter_map(|b| match b {
        LayoutBlock::Table(t) => Some(t),
        LayoutBlock::Paragraph(_) => None,
    });
    tables.nth(i).expect("the table")
}

fn text_color(cell: &TableCellBox) -> [u8; 4] {
    let LayoutBlock::Paragraph(p) = &cell.content[0] else {
        panic!("a paragraph");
    };
    p.lines[0].runs[0].attrs.color
}

/// The text of a `<w:shd>` by the colours it shows, never by the ones it
/// spells: the table style names the theme alone.
#[test]
fn the_theme_colours_fills_lines_and_the_text_on_them() {
    let e = open(&shading_docx());
    let page = &pages_at(&e, 4.0)[0];
    let t = table_of(page, 0);
    let fill = |r: usize, c: usize| t.rows[r].cells[c].shading;
    assert_eq!(
        (fill(0, 0), fill(0, 1), fill(0, 2)),
        (Some(ACCENT1), None, Some(ACCENT1))
    );
    let tint = fill(1, 0).expect("the band");
    assert!(
        tint[0] > 200 && tint[2] > tint[0],
        "a pale accent 1: {tint:?}"
    );
    assert_eq!((fill(1, 2), fill(2, 0)), (None, None));
    let top = t.rows[0].cells[0].borders.top.as_ref().expect("a line");
    assert_eq!(top.color, Some(ACCENT1));
    /* The paragraphs: accent 4, and "no color" over it. */
    let shade = |i: usize| {
        let LayoutBlock::Paragraph(p) = &page.blocks[i] else {
            panic!("a paragraph");
        };
        p.shading.map(|f| f.shade.rgba)
    };
    assert_eq!((shade(0), shade(1)), (Some([0xFF, 0xC0, 0, 255]), None));
}

#[test]
fn a_pattern_is_a_mixed_colour_or_lines_on_paper() {
    let e = open(&shading_docx());
    let page = &pages_at(&e, 4.0)[0];
    let t = table_of(page, 1);
    let cell = |r: usize, c: usize| &t.rows[r].cells[c];
    /* `solid`: accent 1 all over, white text on it only where it is dark. */
    assert_eq!(cell(0, 5).shading, Some(ACCENT1));
    assert_eq!(cell(0, 5).shade_lines, None);
    assert_eq!(text_color(cell(0, 0)), BLACK);
    let lines = cell(1, 0).shade_lines.expect("stripes");
    assert_eq!((lines.ink, lines.paper), (ACCENT1, [0xFF, 0xF2, 0xCC, 255]));
    /* In the display list: the paper, then the lines as one path per cell. */
    let scene = render::scene::build_document_scene(std::slice::from_ref(page), 0.0);
    let paths = scene.cmds.iter().filter_map(|c| match c {
        DisplayCmd::DrawPath { item, .. } => item.fill.as_ref()?.as_solid(),
        _ => None,
    });
    let of_cells = paths.clone().filter(|c| *c == ACCENT1).count();
    assert_eq!(of_cells, 12, "two rows of six patterns");
    assert_eq!(paths.count(), 14, "and two paragraphs");
}

/// A quarter of black on white is 191 grey, and on black the text turns white.
#[test]
fn text_reads_on_the_colour_a_pattern_adds_up_to() {
    let cell = |shd: &str| {
        format!(
            "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc>\
             <w:tcPr>{shd}</w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"
        )
    };
    for (shd, shade, text) in [
        (
            r#"<w:shd w:val="pct25" w:color="auto" w:fill="auto"/>"#,
            [191, 191, 191, 255],
            BLACK,
        ),
        (
            r#"<w:shd w:val="solid" w:color="auto" w:fill="auto"/>"#,
            BLACK,
            WHITE,
        ),
        (
            r#"<w:shd w:val="pct95" w:color="000000" w:fill="FFFF00"/>"#,
            [13, 13, 0, 255],
            WHITE,
        ),
        (
            r#"<w:shd w:val="clear" w:color="auto" w:themeFill="text1"/>"#,
            BLACK,
            WHITE,
        ),
    ] {
        let e = open(&themed_docx(&cell(shd), ""));
        let pages = pages_at(&e, 1.0);
        let cell = &table_of(&pages[0], 0).rows[0].cells[0];
        assert_eq!(
            (cell.shading, text_color(cell)),
            (Some(shade), text),
            "{shd}"
        );
    }
}

/// "No Color" on a cell whose style gives it one takes it away, in one step;
/// where nothing gives one it is no change.
#[test]
fn no_color_takes_the_fill_of_the_style_away() {
    let mut e = open(&shading_docx());
    pages_at(&e, 1.0);
    let table = at(&[BridgePathStep::Block { idx: 2 }]);
    let set = |row, col, color: Option<[u8; 4]>| Command::SetCellShading {
        table_path: table.clone(),
        row,
        col,
        color: color.map(rgba_to_bridge_color),
    };
    let caret = |e: &mut Engine, row, col| {
        let steps = [
            BridgePathStep::Block { idx: 2 },
            BridgePathStep::Cell { row, col },
            BridgePathStep::Block { idx: 0 },
        ];
        let pos = BridgeLogicalPos {
            path: at(&steps),
            offset: 0,
        };
        let evt = apply(
            e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: pos.clone(),
                    end: pos.clone(),
                },
                caret: pos,
            },
        );
        let Event::SelectionChanged {
            cell_properties, ..
        } = evt
        else {
            panic!("{evt:?}");
        };
        let shown = cell_properties.expect("in a cell").shading;
        shown.map(|c| [c.r, c.g, c.b, c.a])
    };
    let accent = Some(ACCENT1);
    /* The dialog shows the fill the cell shows. */
    assert_eq!(caret(&mut e, 0, 0), accent);
    assert_eq!(caret(&mut e, 0, 1), None);
    let steps = e.undo.depth();
    apply(&mut e, set(0, 0, None));
    assert_eq!(caret(&mut e, 0, 0), None);
    assert_eq!(e.undo.depth(), steps + 1);
    /* Again, and where there is no fill: nothing changes. */
    apply(&mut e, set(0, 0, None));
    apply(&mut e, set(2, 0, None));
    apply(&mut e, set(0, 2, accent));
    assert_eq!(e.undo.depth(), steps + 1);
    apply(&mut e, Command::Undo);
    assert_eq!(caret(&mut e, 0, 0), accent);
}

/// The same table laid out in another theme is another picture: a cache that
/// did not see the theme would show the old colours.
#[test]
fn a_cached_table_is_laid_out_again_for_another_theme() {
    let mut e = open(&shading_docx());
    let fill = |e: &Engine| table_of(&pages_at(e, 1.0)[0], 0).rows[0].cells[0].shading;
    assert_eq!(fill(&e), Some(ACCENT1));
    let mut doc = e.undo.current().clone();
    let mut theme = doc.theme.as_deref().expect("a theme").clone();
    theme.colors.set(engine::SchemeColor::Accent1, [1, 2, 3]);
    doc.theme = Some(std::sync::Arc::new(theme));
    e.undo.push(doc);
    assert_eq!(fill(&e), Some([1, 2, 3, 255]));
}
