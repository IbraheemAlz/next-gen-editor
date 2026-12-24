//! Issue #936 — which runs the canvas may blit, and over what colour.

use crate::ground::Ground;
use crate::scene::{DisplayCmd, GlyphRun, build_single_page_scene};
use kurbo::Rect;
use layout::{
    FloatAnchorRef, FloatBox, FloatWrap, LayoutBlock, Margins, PageBox, ParagraphBox,
    ParagraphConfig, Point, Size, StyleSpan, TableBox, TableCellBox, TableRowBox, TextBoxFrame,
    TextBoxGlyph, layout_paragraph,
};
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 200, 255];

/// `text`, 20 px, in a paragraph 400 px wide.
fn paragraph(text: &str) -> ParagraphBox {
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let face = LoadedFont::parse("lib".to_string(), bytes).expect("font");
    let faces = [("lib".to_string(), Arc::new(face))];
    let fonts = FontStack::from_faces(faces.into_iter().collect(), "lib");
    let span = StyleSpan {
        start: 0,
        end: text.len() as u32,
        px_size: 20.0,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    };
    layout_paragraph(ParagraphConfig {
        text,
        fonts: &fonts,
        spans: &[span],
        base_direction: ShapingDirection::Ltr,
        max_width: 400.0,
        line_height: 26.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 20.0,
        inline_objects: &[],
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: None,
        hyphenation: None,
    })
}

fn blocks(text: &str) -> Vec<LayoutBlock> {
    vec![LayoutBlock::Paragraph(paragraph(text))]
}

fn page(body: Vec<LayoutBlock>, floats: Vec<FloatBox>) -> PageBox {
    PageBox {
        size: Size {
            width: 500.0,
            height: 600.0,
        },
        margins: Margins::uniform(50.0),
        scale: 1.0,
        blocks: body,
        header: None,
        footer: None,
        header_offset: 20.0,
        footer_offset: 20.0,
        footnotes: layout::NoteBand::default(),
        endnotes: layout::NoteBand::default(),
        hf_role: layout::HeaderRole::Default,
        page_number: 1,
        floats,
        decor: Default::default(),
    }
}

/// The runs of a page with `body` and `floats`: the glyph count tells them
/// apart.
fn runs(body: Vec<LayoutBlock>, floats: Vec<FloatBox>) -> Vec<GlyphRun> {
    runs_of(&page(body, floats))
}

fn runs_of(page: &PageBox) -> Vec<GlyphRun> {
    let cmds = build_single_page_scene(page).cmds;
    cmds.into_iter()
        .filter_map(|c| match c {
            DisplayCmd::DrawGlyphRun(run) => Some(run),
            _ => None,
        })
        .collect()
}

/// A text box 100 px high at `(x, y)` with `text` in it.
fn text_box(
    [x, y, width]: [f32; 3],
    text: &str,
    fill: Option<[u8; 4]>,
    behind: bool,
    floats: Vec<FloatBox>,
) -> FloatBox {
    FloatBox {
        framing: Default::default(),
        origin: Point { x, y },
        size: Size {
            width,
            height: 100.0,
        },
        rel_id: String::new(),
        at: 0,
        anchor: FloatAnchorRef::Body {
            block: 0,
            cell: None,
        },
        z_order: 1,
        behind_doc: behind,
        hidden: false,
        frame_origin: Point { x: 0.0, y: 0.0 },
        wrap: FloatWrap::default(),
        text_box: Some(Box::new(TextBoxFrame {
            source: TextBoxGlyph {
                story: Arc::new(engine::TextBoxStory::default()),
                key: 1,
                insets: [5.0; 4],
                v_align: engine::TextBoxVAlign::Top,
                fill,
                outline: None,
                inline: false,
                note_anchors: Vec::new(),
                text_color: None,
                ground: None,
            },
            blocks: blocks(text),
            floats,
        })),
        drawing: None,
    }
}

/// `(colour behind, composited)` of the run with `n` glyphs.
fn of(runs: &[GlyphRun], n: usize) -> (Option<[u8; 4]>, bool) {
    let run = runs
        .iter()
        .find(|r| r.glyphs.len() == n)
        .unwrap_or_else(|| panic!("no run of {n} glyphs"));
    (run.bg_color, run.composite)
}

/// Body text on a filled box behind it is composited, the rest of the page
/// keeps the plain blit.
#[test]
fn text_over_a_box_behind_the_text_is_composited() {
    let mut second = paragraph("abcd");
    second.origin.y = 300.0;
    let body = vec![
        LayoutBlock::Paragraph(paragraph("abc")),
        LayoutBlock::Paragraph(second),
    ];
    let behind = text_box([40.0, 40.0, 200.0], "x", Some(GREEN), true, Vec::new());
    let runs = runs(body, vec![behind]);
    assert_eq!(of(&runs, 3), (None, true), "on the box");
    assert_eq!(of(&runs, 4), (None, false), "on the paper");
    assert_eq!(of(&runs, 1), (Some(GREEN), false), "the box's own text");
}

/// Issue #1009 - all of a header lies under the body: its boxes "in front of
/// text" too, and its own words where it reaches into the text. The header's
/// words lie over its box behind them, and under the one in front.
#[test]
fn text_over_a_header_is_composited() {
    let header = |text: &str, y: f32, behind: bool| FloatBox {
        anchor: FloatAnchorRef::Header {
            block: 0,
            cell: None,
        },
        ..text_box([40.0, y, 200.0], text, Some(GREEN), behind, Vec::new())
    };
    let line = |text: &str, y: f32| {
        let mut p = paragraph(text);
        p.origin.y = y;
        LayoutBlock::Paragraph(p)
    };
    let body = vec![line("ab", 0.0), line("abc", 200.0), line("abcd", 400.0)];
    let floats = vec![header("x", 240.0, false), header("abcdefgh", 95.0, true)];
    let mut page = page(body, floats);
    page.header = Some(layout::HeaderFooterBox {
        blocks: vec![line("abcde", 0.0), line("abcdef", 60.0)],
        source_rid: None,
    });
    page.header_offset = 40.0;
    let runs = runs_of(&page);
    assert_eq!(of(&runs, 2), (None, true), "over the header's words");
    assert_eq!(of(&runs, 3), (None, true), "over the header's box");
    assert_eq!(of(&runs, 4), (None, false), "on the paper");
    assert_eq!(of(&runs, 5), (None, false), "the header, on the paper");
    assert_eq!(of(&runs, 6), (None, true), "the header, over its own box");
}

/// A box without a fill may lie on anything; so may one inside a filled box.
#[test]
fn text_in_a_box_without_a_fill_is_composited() {
    let inner = text_box([10.0, 40.0, 80.0], "abcd", None, false, Vec::new());
    let outer = text_box([40.0, 40.0, 200.0], "abc", Some(BLUE), false, vec![inner]);
    let runs = runs(blocks("ab"), vec![outer]);
    assert_eq!(of(&runs, 2), (None, false), "the body");
    assert_eq!(of(&runs, 3), (Some(BLUE), false));
    assert_eq!(of(&runs, 4), (None, true));
}

/// A box behind the text of a filled box covers the fill for that text.
#[test]
fn text_over_a_box_inside_its_own_box_is_composited() {
    let inner = text_box([0.0, 0.0, 80.0], "x", Some(GREEN), true, Vec::new());
    let outer = text_box([40.0, 40.0, 200.0], "abc", Some(BLUE), false, vec![inner]);
    let runs = runs(Vec::new(), vec![outer]);
    assert_eq!(of(&runs, 3), (None, true));
    assert_eq!(of(&runs, 1), (Some(GREEN), false));
}

/// A word wider than its shaded cell stands on two grounds; a paragraph's
/// own shading comes before the cell's.
#[test]
fn a_word_that_leaves_its_shaded_cell_is_composited() {
    let cell = |x: f32, width: f32, p: ParagraphBox| TableCellBox {
        origin: Point { x, y: 0.0 },
        size: Size {
            width,
            height: 40.0,
        },
        grid_span: 1,
        v_merge: engine::VMergeRole::None,
        borders: engine::CellBorders::default(),
        shading: Some(GREEN),
        content: vec![LayoutBlock::Paragraph(p)],
        padding_left: 5.0,
        padding_top: 0.0,
        padding_right: 5.0,
        padding_bottom: 0.0,
        ..Default::default()
    };
    let mut shaded = paragraph("abcd");
    shaded.shading = Some(layout::ParagraphFill::around_indents(
        BLUE,
        ShapingDirection::Ltr,
        [0.0; 4],
        1.0,
    ));
    let size = Size {
        width: 400.0,
        height: 40.0,
    };
    let origin = Point { x: 0.0, y: 0.0 };
    let row = TableRowBox {
        origin,
        size,
        cells: vec![
            cell(0.0, 100.0, paragraph("abc")),
            cell(100.0, 100.0, shaded),
            cell(200.0, 60.0, paragraph("mmmmmmm")),
        ]
        .into(),
        header: false,
        cant_split: false,
        source_row: 0,
        exact_height: false,
        border_above: 0.0,
        border_below: 0.0,
        ..Default::default()
    };
    let table = TableBox {
        origin,
        size,
        columns: vec![100.0, 100.0, 60.0],
        rows: vec![row],
        outer_borders: engine::CellBorders::default(),
        placement_dx: 0.0,
    };
    let runs = runs(vec![LayoutBlock::Table(table)], Vec::new());
    assert_eq!(of(&runs, 3), (Some(GREEN), false));
    assert_eq!(of(&runs, 4), (Some(BLUE), false));
    assert_eq!(of(&runs, 7), (None, true));
}

#[test]
fn a_ground_answers_for_the_whole_run() {
    let rect = Rect::new(0.0, 0.0, 100.0, 20.0);
    let run = Rect::new(10.0, 2.0, 60.0, 18.0);
    let box_ = [Rect::new(50.0, 0.0, 200.0, 50.0)];
    assert_eq!(Ground::default().under(run), (None, false));
    assert_eq!(Ground::unknown().under(run), (None, true));
    assert_eq!(Ground::filled(rect, GREEN).under(run), (Some(GREEN), false));
    let past = Rect::new(10.0, 2.0, 102.0, 18.0);
    assert_eq!(Ground::filled(rect, GREEN).under(past), (None, true));
    assert_eq!(
        Ground::filled(rect, GREEN).with_boxes(&box_).under(run),
        (None, true)
    );
    assert_eq!(Ground::paper(&box_).under(run), (None, true));
    assert_eq!(
        Ground::filled(rect, [1, 2, 3, 128]).under(run),
        (None, true)
    );
}
