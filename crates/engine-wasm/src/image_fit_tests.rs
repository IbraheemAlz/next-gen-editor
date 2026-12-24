//! Issue #720 - `InsertImage` sizes a picture the way Word does: NATURAL
//! size (pixels at 96 dpi, or the density a PNG `pHYs` / JPEG JFIF header
//! declares), scaled DOWN - never up - to the text area at the insertion
//! point: the section's column, or the content width of the table cell.
//!
//! It used to scale every picture to a fixed 6 in (`FitPage`: 5 in), so a
//! 120 x 80 px icon was blown up to 580 CSS px.

use super::*;
use bridge::ImageFit;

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

/// A PNG header: signature, IHDR, an optional `pHYs` (pixels per metre,
/// both axes), then `IDAT`. The bytes never decode - only the header scan
/// reads them.
fn png_bytes(ppm: Option<u32>) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    b.extend_from_slice(&13u32.to_be_bytes());
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&[0; 13 + 4]);
    if let Some(ppm) = ppm {
        b.extend_from_slice(&9u32.to_be_bytes());
        b.extend_from_slice(b"pHYs");
        b.extend_from_slice(&ppm.to_be_bytes());
        b.extend_from_slice(&ppm.to_be_bytes());
        b.extend_from_slice(&[1, 0, 0, 0, 0]);
    }
    b.extend_from_slice(&0u32.to_be_bytes());
    b.extend_from_slice(b"IDAT");
    b.extend_from_slice(&[0; 4]);
    b
}

/// A JPEG header with a JFIF `APP0` of `dpi` dots per inch.
fn jpeg_bytes(dpi: u16) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 16];
    b.extend_from_slice(b"JFIF\0");
    b.extend_from_slice(&[1, 1, 1]);
    b.extend_from_slice(&dpi.to_be_bytes());
    b.extend_from_slice(&dpi.to_be_bytes());
    b.extend_from_slice(&[0, 0, 0xFF, 0xDA, 0x00, 2]);
    b
}

fn blob(bytes: Vec<u8>, mime: &str, width: u32, height: u32) -> bridge::ImageBlob {
    bridge::ImageBlob {
        bytes,
        mime: mime.to_string(),
        width,
        height,
    }
}

fn png(width: u32, height: u32) -> bridge::ImageBlob {
    blob(png_bytes(None), "image/png", width, height)
}

fn pos_in(path: BridgeBlockPath) -> BridgeLogicalPos {
    BridgeLogicalPos { path, offset: 0 }
}

/// Insert `image` with `fit` at the start of the paragraph at `path` and
/// return the picture's `(width_emu, height_emu)` read back from the model.
fn insert(
    e: &mut Engine,
    path: BridgeBlockPath,
    image: bridge::ImageBlob,
    fit: ImageFit,
) -> (i64, i64) {
    let at = pos_in(path.clone());
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at.clone(),
        },
    );
    apply(
        e,
        Command::InsertImage {
            at: Some(at),
            image,
            fit,
            more: Vec::new(),
            pasted: false,
        },
    );
    let doc = e.undo.current();
    let para = doc
        .paragraph_at_path(&bridge_to_engine_path(path))
        .expect("the paragraph");
    let io = para
        .inline_objects
        .iter()
        .find(|io| io.at == 0)
        .expect("the inserted picture");
    let engine::InlineKind::Image {
        width_emu,
        height_emu,
        ..
    } = &io.kind
    else {
        panic!("not an image");
    };
    (*width_emu, *height_emu)
}

fn body_engine() -> Engine {
    tests::test_engine_with_doc(DocumentTree::from_paragraphs([
        "above".to_string(),
        "below".to_string(),
    ]))
}

/// A4 with 1 in margins: 9 026 twips of text column, 13 958 of page height.
const COLUMN_EMU: i64 = 9_026 * 635;
const PAGE_HEIGHT_EMU: i64 = 13_958 * 635;
const PX: i64 = 9_525;

fn cell_path(row: u32, col: u32) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 0 },
            BridgePathStep::Cell { row, col },
            BridgePathStep::Block { idx: 0 },
        ],
    }
}

#[test]
fn a_small_picture_keeps_its_natural_size_under_every_fit() {
    for fit in [ImageFit::FitWidth, ImageFit::FitPage, ImageFit::Original] {
        let mut e = body_engine();
        /* 120 x 80 px was 5 486 400 x 3 657 600 (6 x 4 in) before. */
        let size = insert(&mut e, BridgeBlockPath::top(1), png(120, 80), fit);
        assert_eq!(size, (120 * PX, 80 * PX), "{fit:?}");
    }
}

#[test]
fn a_picture_wider_than_the_column_is_scaled_down_to_it_keeping_its_aspect() {
    let mut e = body_engine();
    let (w, h) = insert(
        &mut e,
        BridgeBlockPath::top(0),
        png(2000, 1000),
        ImageFit::FitWidth,
    );
    assert_eq!(w, COLUMN_EMU);
    assert_eq!(h, COLUMN_EMU / 2);

    /* "Original size" is the one fit that does not shrink. */
    let mut e = body_engine();
    let size = insert(
        &mut e,
        BridgeBlockPath::top(0),
        png(2000, 1000),
        ImageFit::Original,
    );
    assert_eq!(size, (2000 * PX, 1000 * PX));
}

#[test]
fn fit_page_also_bounds_the_height_by_the_pages_text_area() {
    /* 400 x 4 000 px: fits the column, is far taller than the page. */
    let mut e = body_engine();
    let (w, h) = insert(
        &mut e,
        BridgeBlockPath::top(0),
        png(400, 4000),
        ImageFit::FitPage,
    );
    assert_eq!(h, PAGE_HEIGHT_EMU);
    assert!(
        (w - 400 * PX * PAGE_HEIGHT_EMU / (4000 * PX)).abs() <= 1,
        "{w}"
    );
    /* FitWidth only looks at the width. */
    let mut e = body_engine();
    let (w, h) = insert(
        &mut e,
        BridgeBlockPath::top(0),
        png(400, 4000),
        ImageFit::FitWidth,
    );
    assert!(h > PAGE_HEIGHT_EMU, "{h}");
    assert!(w <= COLUMN_EMU);
}

#[test]
fn a_multi_column_section_fits_pictures_to_one_column() {
    let mut doc = DocumentTree::from_paragraphs(["a".to_string(), "b".to_string()]);
    doc.body_section.columns = engine::ColumnSpec::from_twips(2, 720);
    let mut e = tests::test_engine_with_doc(doc);
    let (w, h) = insert(
        &mut e,
        BridgeBlockPath::top(0),
        png(1000, 500),
        ImageFit::FitWidth,
    );
    let column = (9_026 - 720) / 2 * 635;
    assert_eq!(w, column);
    assert_eq!(h, column / 2);
}

#[test]
fn a_picture_in_a_narrow_table_cell_is_fitted_to_the_cell() {
    /* Eight columns: each cell's content is well under an inch. */
    let doc = DocumentTree::from_paragraphs(["a".to_string()]).insert_table(
        engine::BlockPath::top(0),
        2,
        8,
    );
    let grid = doc
        .table_at_path(&engine::BlockPath::top(0))
        .expect("the table")
        .grid[3];
    let cell_emu = i64::from(grid - 216) * 635;
    assert!(cell_emu < 914_400, "a narrow cell: {cell_emu} EMU");
    let mut e = tests::test_engine_with_doc(doc);
    /* 400 x 200 px (4.2 x 2.1 in) would burst the cell. */
    let (w, h) = insert(&mut e, cell_path(1, 3), png(400, 200), ImageFit::FitWidth);
    assert_eq!(w, cell_emu);
    assert!((h * 2 - w).abs() <= 2, "aspect kept: {w} x {h}");
    /* The same picture in the body is untouched by the cell's width. */
    let mut e = body_engine();
    let size = insert(
        &mut e,
        BridgeBlockPath::top(1),
        png(400, 200),
        ImageFit::FitWidth,
    );
    assert_eq!(size, (400 * PX, 200 * PX));
    /* A small one in the cell keeps its natural size. */
    let doc = DocumentTree::from_paragraphs(["a".to_string()]).insert_table(
        engine::BlockPath::top(0),
        2,
        8,
    );
    let mut e = tests::test_engine_with_doc(doc);
    let size = insert(&mut e, cell_path(0, 0), png(20, 10), ImageFit::FitWidth);
    assert_eq!(size, (20 * PX, 10 * PX));
}

#[test]
fn a_declared_density_sets_the_natural_size() {
    /* 300 dpi = 11 811 px / m: 1 200 px is 4 in, not 12.5. */
    let mut e = body_engine();
    let (w, h) = insert(
        &mut e,
        BridgeBlockPath::top(1),
        blob(png_bytes(Some(11_811)), "image/png", 1200, 600),
        ImageFit::FitWidth,
    );
    assert_eq!(w, (1200.0 * 36_000_000.0_f64 / 11_811.0).round() as i64);
    assert!((w - 3_657_600).abs() < 400, "4 in, got {w}");
    assert!((h * 2 - w).abs() <= 2, "{w} x {h}");

    /* A JPEG's JFIF density counts the same way. */
    let mut e = body_engine();
    let size = insert(
        &mut e,
        BridgeBlockPath::top(1),
        blob(jpeg_bytes(300), "image/jpeg", 1200, 600),
        ImageFit::FitWidth,
    );
    assert_eq!(size, (3_657_600, 1_828_800));

    /* 72 dpi grows past the pixel size (macOS screenshots) - still never
    past the column. */
    let mut e = body_engine();
    let (w, _) = insert(
        &mut e,
        BridgeBlockPath::top(1),
        blob(png_bytes(Some(2_835)), "image/png", 72, 72),
        ImageFit::FitWidth,
    );
    assert!((w - 914_400).abs() < 700, "1 in, got {w}");

    /* A high-density scan still caps at the column. */
    let mut e = body_engine();
    let (w, _) = insert(
        &mut e,
        BridgeBlockPath::top(1),
        blob(png_bytes(Some(11_811)), "image/png", 3000, 3000),
        ImageFit::FitWidth,
    );
    assert_eq!(w, COLUMN_EMU);
    /* Original keeps the density-derived natural size. */
    let mut e = body_engine();
    let (w, _) = insert(
        &mut e,
        BridgeBlockPath::top(1),
        blob(png_bytes(Some(11_811)), "image/png", 3000, 3000),
        ImageFit::Original,
    );
    assert_eq!(w, (3000.0 * 36_000_000.0_f64 / 11_811.0).round() as i64);
}

#[test]
fn the_22_inch_bound_still_applies_after_the_fit() {
    /* Original at 20 000 px is 208 in natural; FitWidth is capped by the
    column; both stay inside Word's 22 in. */
    let mut e = body_engine();
    let (w, h) = insert(
        &mut e,
        BridgeBlockPath::top(0),
        png(20_000, 20_000),
        ImageFit::Original,
    );
    assert_eq!((w, h), (engine::MAX_DRAWING_EMU, engine::MAX_DRAWING_EMU));
    let mut e = body_engine();
    let (w, h) = insert(
        &mut e,
        BridgeBlockPath::top(0),
        png(20_000, 20_000),
        ImageFit::FitWidth,
    );
    assert_eq!((w, h), (COLUMN_EMU, COLUMN_EMU));
}

#[test]
fn an_undone_insert_leaves_no_picture_and_the_size_survives_redo() {
    let mut e = body_engine();
    let size = insert(
        &mut e,
        BridgeBlockPath::top(0),
        png(2000, 1000),
        ImageFit::FitWidth,
    );
    apply(&mut e, Command::Undo);
    assert!(
        e.undo
            .current()
            .paragraph_at_path(&engine::BlockPath::top(0))
            .unwrap()
            .inline_objects
            .is_empty()
    );
    apply(&mut e, Command::Redo);
    let para = e
        .undo
        .current()
        .paragraph_at_path(&engine::BlockPath::top(0))
        .unwrap()
        .clone();
    let engine::InlineKind::Image {
        width_emu,
        height_emu,
        ..
    } = &para.inline_objects[0].kind
    else {
        panic!("not an image");
    };
    assert_eq!((*width_emu, *height_emu), size);
}
