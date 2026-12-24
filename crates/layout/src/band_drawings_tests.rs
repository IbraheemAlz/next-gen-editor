//! Issue #602 — which drawings of a header or footer own a place in the body's
//! part of a page, and how much of it.

use crate::band_drawings::BandDrawing;
use crate::boxes::{
    FloatAnchorRef, FloatBox, FloatWrap, LayoutBlock, LineBox, LineHyphen, PageBox, ParaFlow,
    ParagraphBox, Point, Size, TableBox,
};
use crate::drawing::{DrawingBox, DrawingItem};
use crate::floats::story_frame_page;
use crate::page::Margins;
use crate::vector::{PathItem, VectorPath};
use std::sync::Arc;

const HEADER: FloatAnchorRef = FloatAnchorRef::Header {
    block: 0,
    cell: None,
};
const FOOTER: FloatAnchorRef = FloatAnchorRef::Footer {
    block: 0,
    cell: None,
};
const BODY: FloatAnchorRef = FloatAnchorRef::Body {
    block: 0,
    cell: None,
};

/// A page of 600 by 800 whose text area is 100..500 by 100..700, with the
/// `blocks` from its top left corner on.
fn page(blocks: Vec<LayoutBlock>, floats: Vec<FloatBox>) -> PageBox {
    let size = Size {
        width: 600.0,
        height: 800.0,
    };
    PageBox {
        margins: Margins {
            top: 100.0,
            right: 100.0,
            bottom: 100.0,
            left: 100.0,
        },
        floats,
        ..story_frame_page(blocks, size, 1)
    }
}

/// A picture of `anchor`'s story at `(x, y)`, `w` by `h`, in front of the text.
fn picture(anchor: FloatAnchorRef, (x, y): (f32, f32), (w, h): (f32, f32)) -> FloatBox {
    FloatBox {
        origin: Point { x, y },
        size: Size {
            width: w,
            height: h,
        },
        framing: Default::default(),
        rel_id: "rId1".into(),
        at: 0,
        anchor,
        z_order: 0,
        behind_doc: false,
        hidden: false,
        frame_origin: Point::default(),
        wrap: FloatWrap::default(),
        text_box: None,
        drawing: None,
    }
}

/// `n` lines, 20 high, whose text is `width` wide, `y` below the text area's top.
fn lines(n: usize, width: f32, y: f32) -> LayoutBlock {
    let line = |i: usize| LineBox {
        origin: Point {
            x: 0.0,
            y: i as f32 * 20.0,
        },
        baseline: 15.0,
        height: 20.0,
        spare: 0.0,
        width,
        runs: Default::default(),
        alignment: text_pipeline::Alignment::Start,
        source_start: 0,
        segments: Vec::new(),
        segment: 0,
        hyphen: LineHyphen::None,
    };
    LayoutBlock::Paragraph(ParagraphBox {
        origin: Point { x: 0.0, y },
        size: Size {
            width: 400.0,
            height: n as f32 * 20.0,
        },
        lines: (0..n).map(line).collect(),
        direction: text_pipeline::ShapingDirection::Ltr,
        marker: None,
        source_paragraph_id: 0,
        source: None,
        fields: Vec::new(),
        page_break_after_line: Vec::new(),
        borders: None,
        shading: None,
        bars: Vec::new(),
        keep_next: false,
        flow: ParaFlow::default(),
        review_mark: None,
    })
}

fn place(header: bool, (x, y): (f32, f32), (w, h): (f32, f32)) -> BandDrawing {
    BandDrawing {
        header,
        origin: Point { x, y },
        size: Size {
            width: w,
            height: h,
        },
    }
}

/// The part below the header's end and the part above the footer's.
#[test]
fn a_drawing_owns_what_reaches_into_the_body() {
    let logo = picture(HEADER, (350.0, 40.0), (100.0, 90.0));
    let seal = picture(FOOTER, (350.0, 650.0), (100.0, 120.0));
    let inside = picture(HEADER, (10.0, 10.0), (50.0, 60.0));
    let page = page(vec![lines(3, 200.0, 0.0)], vec![logo, seal, inside]);
    assert_eq!(
        page.band_drawings(),
        [
            place(true, (350.0, 100.0), (100.0, 30.0)),
            place(false, (350.0, 650.0), (100.0, 50.0)),
        ]
    );
}

/// What stands on the page's edge ends there.
#[test]
fn nothing_is_beyond_the_paper() {
    let bar = picture(HEADER, (-50.0, 60.0), (80.0, 200.0));
    let page = page(Vec::new(), vec![bar]);
    assert_eq!(
        page.band_drawings(),
        [place(true, (0.0, 100.0), (30.0, 160.0))]
    );
}

/// The lines keep their place as far as their text goes, with what lies between
/// them; above and below them is the drawing's.
#[test]
fn the_text_of_the_body_comes_first() {
    /* From 160 to 220, their text from 100 to 300. */
    let text = lines(3, 200.0, 60.0);
    let over_it = picture(HEADER, (250.0, 90.0), (100.0, 300.0));
    let beside_it = picture(HEADER, (300.0, 90.0), (100.0, 300.0));
    let page = page(vec![text], vec![over_it, beside_it]);
    assert_eq!(
        page.band_drawings(),
        [
            place(true, (250.0, 100.0), (100.0, 60.0)),
            place(true, (250.0, 220.0), (100.0, 170.0)),
            place(true, (300.0, 100.0), (100.0, 290.0)),
        ]
    );
}

/// An empty line is no text, a table is one thing, and so is a picture of the
/// body.
#[test]
fn tables_and_pictures_of_the_body_come_first_too() {
    let logo = picture(HEADER, (90.0, 90.0), (100.0, 100.0));
    let on_blank = page(vec![lines(2, 0.0, 0.0)], vec![logo.clone()]);
    assert_eq!(
        on_blank.band_drawings(),
        [place(true, (90.0, 100.0), (100.0, 90.0))]
    );

    let table = LayoutBlock::Table(TableBox {
        origin: Point::default(),
        size: Size {
            width: 200.0,
            height: 60.0,
        },
        columns: vec![200.0],
        rows: Vec::new(),
        outer_borders: Default::default(),
        placement_dx: 0.0,
    });
    let on_table = page(vec![table], vec![logo.clone()]);
    assert_eq!(
        on_table.band_drawings(),
        [place(true, (90.0, 160.0), (100.0, 30.0))]
    );

    for behind_the_text in [false, true] {
        let mut own = picture(BODY, (0.0, 120.0), (200.0, 200.0));
        own.behind_doc = behind_the_text;
        let under_a_picture = page(Vec::new(), vec![logo.clone(), own]);
        assert_eq!(
            under_a_picture.band_drawings(),
            [place(true, (90.0, 100.0), (100.0, 20.0))]
        );
    }
}

/// A watermark, a letterhead over the whole page and a frame around the text
/// are what the text stands on or in, not something to click.
#[test]
fn the_ground_of_the_text_is_the_bodys() {
    let mut mark = picture(HEADER, (150.0, 300.0), (300.0, 200.0));
    mark.behind_doc = true;
    let mut gone = picture(HEADER, (150.0, 300.0), (300.0, 200.0));
    gone.hidden = true;
    let paper = picture(HEADER, (0.0, 0.0), (600.0, 800.0));
    let mut frame = picture(HEADER, (120.0, 120.0), (300.0, 300.0));
    frame.drawing = Some(drawing(None));
    let page = page(vec![lines(1, 200.0, 0.0)], vec![mark, gone, paper, frame]);
    assert_eq!(page.band_drawings(), []);
}

/// A filled shape is something, and it is where it is seen: a turned one covers
/// more than its frame.
#[test]
fn a_filled_shape_counts_as_far_as_it_is_seen() {
    let mut shape = picture(HEADER, (350.0, 90.0), (100.0, 40.0));
    shape.drawing = Some(drawing(Some([200, 30, 30, 255])));
    let mut turned = picture(HEADER, (200.0, 200.0), (100.0, 40.0));
    turned.framing.rotation = 90 * 60_000;
    let page = page(Vec::new(), vec![shape, turned]);
    assert_eq!(
        page.band_drawings(),
        [
            place(true, (350.0, 100.0), (100.0, 30.0)),
            place(true, (230.0, 170.0), (40.0, 100.0)),
        ]
    );
}

/// One path, filled or not.
fn drawing(fill: Option<[u8; 4]>) -> Arc<DrawingBox> {
    let mut path = PathItem::filled(VectorPath::default(), fill.unwrap_or_default());
    if fill.is_none() {
        path.fill = None;
    }
    Arc::new(DrawingBox {
        size: Size {
            width: 100.0,
            height: 40.0,
        },
        items: vec![DrawingItem::Path(Arc::new(path))],
        key: 1,
        live: None,
    })
}
