//! Issue #191 — cropped, padded, turned and mirrored pictures, end to end from
//! the opened document (`framed_pictures_docx`: five 2 x 1 in frames — whole,
//! cropped, turned a quarter, padded, floating tilted + mirrored):
//!
//! 1. the display list draws each frame once, with its crop, inside the
//!    transform that mirrors and turns it; the line reserves a turned
//!    picture's bounding box and text wraps around a tilted float's;
//! 2. `GetImageRects` reports the UNROTATED frame + the rotation, so a resize
//!    ratio holds; a resize and a drag keep crop and rotation in the model, in
//!    the saved file and through undo;
//! 3. the PDF clips and turns the same frames;
//! 4. the layout caches key by the framing;
//! 5. a copy pasted back keeps it.

use super::*;
use engine::{ImageCrop, ImageFraming};
use format_docx::test_fixtures::{FRAMED_EXTENT, framed_pictures_docx};
use render::scene::DisplayCmd;

const KEY: &str = "word/media/image1.png";
/// 2 in x 1 in in layout px at scale 1.
const FRAME: (f64, f64) = (144.0, 72.0);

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

fn open() -> Engine {
    let doc = format_docx::read_docx(&framed_pictures_docx())
        .expect("read")
        .document;
    crate::tests::test_engine_with_doc(crate::tests::with_config_look(doc))
}

fn pages(e: &Engine) -> Vec<layout::PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// Every picture of the display list: its frame, crop and the transform in
/// force around it.
fn draws(e: &Engine) -> Vec<(kurbo::Rect, ImageCrop, Option<kurbo::Affine>)> {
    let scene = render::scene::build_document_scene(&pages(e), 0.0);
    let mut transform = None;
    let mut out = Vec::new();
    for c in &scene.cmds {
        match c {
            DisplayCmd::PushTransform(a) => transform = Some(*a),
            DisplayCmd::PopTransform => transform = None,
            DisplayCmd::DrawImage {
                rect,
                media_key,
                crop,
                ..
            } => {
                assert_eq!(media_key, KEY);
                out.push((*rect, *crop, transform));
            }
            _ => {}
        }
    }
    assert_eq!(
        out.len(),
        e.undo.current().blocks.len(),
        "one draw per picture, one picture per paragraph"
    );
    out
}

fn framing_at(e: &Engine, block: u32) -> ((i64, i64), ImageFraming) {
    let doc = e.undo.current();
    let p = doc
        .paragraph_at_path(&EngineBlockPath::top(block))
        .expect("paragraph");
    match &p.inline_objects[0].kind {
        engine::InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } => ((*width_emu, *height_emu), *framing),
        other => panic!("not a picture: {other:?}"),
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

/// The fixture's pictures in paint order: the four inline ones, then the
/// float.
#[test]
fn the_display_list_crops_turns_and_mirrors_each_frame() {
    let e = open();
    let d = draws(&e);
    for (rect, _, _) in &d {
        assert!(
            near(rect.width(), FRAME.0) && near(rect.height(), FRAME.1),
            "every frame is 2 x 1 in, unrotated: {rect:?}"
        );
    }
    let crop_of = |i: usize| (d[i].1.left, d[i].1.top, d[i].1.right, d[i].1.bottom);
    assert_eq!(crop_of(0), (0, 0, 0, 0));
    assert_eq!(crop_of(1), (25_000, 0, 25_000, 15_000));
    assert_eq!(crop_of(2), (0, 0, 0, 0));
    assert_eq!(crop_of(3), (-25_000, -25_000, -25_000, -25_000));
    assert_eq!(
        d.iter().map(|(_, _, t)| t.is_some()).collect::<Vec<_>>(),
        [false, false, true, false, true],
        "only the turned ones are transformed"
    );

    /* The quarter turn: the frame's top-left corner goes to the top-right of
    the upright 1 x 2 in box it covers. */
    let (rect, _, t) = &d[2];
    let t = t.expect("turned");
    let covered = t.transform_rect_bbox(*rect);
    assert!(near(covered.width(), FRAME.1) && near(covered.height(), FRAME.0));
    let top_left = t * kurbo::Point::new(rect.x0, rect.y0);
    assert!(near(top_left.x, covered.x1) && near(top_left.y, covered.y0));

    /* Mirrored, then tilted 30 degrees clockwise: the frame's top-LEFT corner
    is painted where a plain tilt puts the top-right one. */
    let (rect, _, t) = &d[4];
    let t = t.expect("tilted");
    let c = rect.center();
    let (sin, cos) = 30_f64.to_radians().sin_cos();
    let (hw, hh) = (FRAME.0 / 2.0, FRAME.1 / 2.0);
    let want = kurbo::Point::new(c.x + hw * cos + hh * sin, c.y + hw * sin - hh * cos);
    let got = t * kurbo::Point::new(rect.x0, rect.y0);
    assert!(
        near(got.x, want.x) && near(got.y, want.y),
        "{got:?} {want:?}"
    );
}

/// A turned inline picture's line is as tall and its place in the line as wide
/// as the bounding box, standing on the baseline; the tilted float aligned
/// right touches the right margin and the text beside it keeps clear.
#[test]
fn layout_reserves_the_turned_frame() {
    let e = open();
    let pages = pages(&e);
    let page = &pages[0];
    let para = |i: usize| page.blocks[i].as_paragraph().expect("paragraph");
    let glyph = |i: usize| {
        para(i).lines[0]
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .find(|g| g.inline_picture.is_some())
            .expect("picture glyph")
    };
    for i in [0, 1, 3] {
        assert_eq!(
            (glyph(i).x_advance, glyph(i).inline_object_height),
            (144.0, 72.0),
            "picture {i}: a crop does not change the frame"
        );
    }
    assert_eq!(
        (glyph(2).x_advance, glyph(2).inline_object_height),
        (72.0, 144.0)
    );
    let (upright, turned) = (para(0).lines[0].height, para(2).lines[0].height);
    assert!(
        (turned - upright - 72.0).abs() < 0.01,
        "{turned} is one inch taller than {upright}"
    );
    /* A whole, upright picture carries nothing extra. */
    assert!(matches!(
        glyph(0).inline_picture,
        Some(layout::InlinePicture::Media(_))
    ));

    let (at, size) = page.floats[0].painted_rect();
    let (bw, bh) = (160.707, 134.354);
    assert!((size.width - bw).abs() < 0.01 && (size.height - bh).abs() < 0.01);
    let right = page.size.width - page.margins.right;
    assert!((at.x + size.width - right).abs() < 0.01, "{at:?} {size:?}");
    let host = para(4);
    let top = page.margins.top + host.origin.y;
    let left = page.margins.left + host.origin.x;
    let doc = e.undo.current();
    let text = &doc
        .paragraph_at_path(&EngineBlockPath::top(4))
        .expect("paragraph")
        .text;
    let mut beside = 0;
    for l in &host.lines {
        let (y0, y1) = (top + l.origin.y, top + l.origin.y + l.height);
        if y0 < at.y + size.height && y1 > at.y {
            beside += 1;
            /* The space a wrapped line ends with hangs (#702): the INK keeps
            clear of the picture. */
            let hang: f32 = l
                .runs
                .iter()
                .rev()
                .flat_map(|r| {
                    let start = r.source_range.start;
                    r.glyphs
                        .iter()
                        .rev()
                        .map(move |g| (start + g.cluster, g.x_advance))
                })
                .take_while(|(at, _)| text[*at as usize..].starts_with(' '))
                .map(|(_, advance)| advance)
                .sum();
            assert!(
                left + l.origin.x + l.width - hang <= at.x - 9.0 + 0.01,
                "a line beside the tilted frame ends 0.125 in before it"
            );
        }
    }
    assert!(beside >= 3, "text runs beside the float: {beside}");
    assert_eq!(
        format!("{:#018x}", layout::geometry_fingerprint(&pages)),
        FRAMED_PICTURES_FINGERPRINT
    );
}

/// Pinned geometry of `framed_pictures_docx`: every line and float, and each
/// framed picture's size, crop, rotation and mirror. Issue #1276 — the glyph of
/// the picture on its side says itself where the frame stands in its box, which
/// is where it stood; was `0xafd78309ab9cc723`.
const FRAMED_PICTURES_FINGERPRINT: &str = "0xf72a5b46b3298af8";

/// Issue #767 - a line is broken by the width a picture COVERS: in a 2.5 in
/// column the 2 x 1 in frame lying on its side (1 in wide) stays beside its
/// first word, the upright one goes to the next line.
#[test]
fn a_turned_picture_is_broken_by_the_width_it_covers() {
    let mut e = open();
    let page_width = pages(&e)[0].size.width;
    let mut doc = e.undo.current().clone();
    doc.blocks.truncate(4);
    e.undo.push(doc);
    apply(
        &mut e,
        Command::SetPageMargins {
            at: Some(bpos_top(0, 0)),
            top_pt: 72.0,
            right_pt: page_width - 72.0 - 180.0,
            bottom_pt: 72.0,
            left_pt: 72.0,
        },
    );
    let pages = pages(&e);
    let line_of_picture = |block: usize| {
        let p = pages[0].blocks[block].as_paragraph().expect("paragraph");
        p.lines
            .iter()
            .position(|l| {
                l.runs
                    .iter()
                    .flat_map(|r| &r.glyphs)
                    .any(|g| g.inline_picture.is_some())
            })
            .expect("picture")
    };
    assert_eq!(line_of_picture(0), 1, "2 in do not fit behind the word");
    assert_eq!(line_of_picture(2), 0, "1 in does");
}

/// `GetImageRects`: the unrotated frame, its rotation, its EMU extent — the
/// resize ratio `emu / px` is the same on both axes for every picture.
#[test]
fn the_reported_rects_are_unrotated_frames() {
    let mut e = open();
    let Event::ImageRects { images } = apply(&mut e, Command::GetImageRects) else {
        panic!("rects");
    };
    assert_eq!(images.len(), 5);
    let scale = e.scale();
    for (im, degrees) in images.iter().zip([0.0, 0.0, 90.0, 0.0, 30.0]) {
        assert_eq!((im.width_emu, im.height_emu), FRAMED_EXTENT);
        assert!((im.rect.w - 144.0 * scale).abs() < 0.01, "{:?}", im.rect);
        assert!((im.rect.h - 72.0 * scale).abs() < 0.01, "{:?}", im.rect);
        assert!((im.rotation_deg - degrees).abs() < 1e-4);
    }
    /* The frame of the turned picture is centred in what the line reserved:
    half its extra width left of the pen, half its missing height below the
    line's top. */
    let turned = &images[2];
    let laid_out = &pages(&e)[0];
    let p = laid_out.blocks[2].as_paragraph().expect("paragraph");
    let line_top = laid_out.margins.top + p.origin.y + p.lines[0].origin.y;
    let baseline = line_top + p.lines[0].baseline;
    let centre_y = (turned.rect.y + turned.rect.h / 2.0) / scale;
    assert!((centre_y - (baseline - 72.0)).abs() < 0.05, "{centre_y}");
}

fn resize(e: &mut Engine, block: u32, at: u32, w: i64, h: i64) {
    apply(
        e,
        Command::ResizeImage {
            path: bridge::BlockPath::top(block),
            at,
            width_emu: w,
            height_emu: h,
            story: Vec::new(),
        },
    );
}

fn saved_document_xml(e: &mut Engine) -> String {
    let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
        panic!("save");
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut out = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("word/document.xml").expect("part"),
        &mut out,
    )
    .expect("utf-8");
    out
}

/// The handles' `ResizeImage` on the cropped and on the turned picture, a drag
/// of the tilted float: crop, rotation and mirror stay — in the model, in the
/// saved file (whose other bytes are the source's) — and undo restores the
/// size.
#[test]
fn resize_and_drag_keep_the_framing_in_the_saved_file() {
    let mut e = open();
    let source = format_docx::test_fixtures::framed_pictures_document_xml();
    let before: Vec<_> = (0..5).map(|b| framing_at(&e, b)).collect();
    resize(&mut e, 1, 8, 914_400, 914_400);
    resize(&mut e, 2, 7, 1_371_600, 685_800);
    apply(
        &mut e,
        Command::MoveImage {
            path: bridge::BlockPath::top(4),
            at: 0,
            offset_h_emu: 635_000,
            offset_v_emu: 0,
            story: Vec::new(),
        },
    );
    assert_eq!(framing_at(&e, 1), ((914_400, 914_400), before[1].1));
    assert_eq!(framing_at(&e, 2), ((1_371_600, 685_800), before[2].1));
    assert_eq!(framing_at(&e, 4), before[4]);

    let xml = saved_document_xml(&mut e);
    let count = |s: &str| xml.matches(s).count();
    assert_eq!(count("<a:srcRect l=\"25000\" r=\"25000\" b=\"15000\"/>"), 1);
    assert_eq!(count("<a:xfrm rot=\"5400000\">"), 1);
    assert_eq!(count("<a:xfrm rot=\"1800000\" flipH=\"1\">"), 1);
    assert_eq!(count("cx=\"914400\" cy=\"914400\""), 2, "both extents");
    assert_eq!(count("cx=\"1371600\" cy=\"685800\""), 2);
    /* On its side it asks for no room past its box (issue #1276). */
    assert!(
        xml.contains(concat!(
            "<wp:extent cx=\"1371600\" cy=\"685800\"/>",
            "<wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>"
        )),
        "{xml}"
    );
    assert_eq!(count("<wp:posOffset>635000</wp:posOffset>"), 1);
    /* Everything else of the three pictures survived. */
    for keep in [
        "descr=\"The middle of the flag\"",
        "descr=\"The flag on its side\"",
        "descr=\"The mirrored flag, tilted\"",
        "{28A0092B-C50C-407E-A947-70E740481C1C}",
        "noChangeAspect=\"1\"",
    ] {
        assert_eq!(count(keep), source.matches(keep).count(), "{keep}");
    }
    let back = format_docx::read_docx(&{
        let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
            panic!("save");
        };
        bytes
    })
    .expect("reopen")
    .document;
    let reopened = crate::tests::test_engine_with_doc(back);
    for b in 0..5 {
        assert_eq!(framing_at(&reopened, b), framing_at(&e, b), "picture {b}");
    }

    for _ in 0..3 {
        apply(&mut e, Command::Undo);
    }
    let restored: Vec<_> = (0..5).map(|b| framing_at(&e, b)).collect();
    assert_eq!(restored, before);
    assert_eq!(saved_document_xml(&mut e), source, "and the file with it");
}

/// A resized turned picture keeps its bounding box in the line.
#[test]
fn a_resized_turned_picture_reserves_its_new_bounding_box() {
    let mut e = open();
    resize(&mut e, 2, 7, 914_400, 457_200);
    let pages = pages(&e);
    let p = pages[0].blocks[2].as_paragraph().expect("paragraph");
    let g = p.lines[0]
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .find(|g| g.inline_picture.is_some())
        .expect("picture");
    assert_eq!((g.x_advance, g.inline_object_height), (36.0, 72.0));
}

/// The PDF paints the same five frames: one clip per cropped / padded picture
/// and one turned matrix per turned one, the picture's bytes embedded once.
#[test]
fn the_pdf_clips_and_turns_the_same_frames() {
    let e = open();
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A2u) else {
        panic!("export");
    };
    let dictionaries = format_pdf::test_support::searchable_text(&bytes);
    assert_eq!(dictionaries.matches("/Subtype /Image").count(), 1);
    let text: String = format_pdf::test_support::content_streams(&bytes)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    let clip = "0 0 1 1 re\nW\nn\n";
    assert_eq!(text.matches(clip).count(), 2, "the crop and the padding");
    let matrices: Vec<[f32; 6]> = text
        .lines()
        .filter_map(|l| l.strip_suffix(" cm"))
        .filter_map(|l| {
            let v: Vec<f32> = l
                .split_whitespace()
                .map(|t| t.parse().ok())
                .collect::<Option<_>>()?;
            v.try_into().ok()
        })
        .collect();
    let has = |a: f32, b: f32, c: f32, d: f32| {
        matrices.iter().any(|m| {
            [a, b, c, d]
                .iter()
                .zip(&m[..4])
                .all(|(w, g)| (w - g).abs() < 0.01)
        })
    };
    let (w, h) = (FRAME.0 as f32, FRAME.1 as f32);
    /* A quarter clockwise in y-up space: right goes down, up goes right. */
    assert!(has(0.0, -w, h, 0.0), "{matrices:?}");
    let (sin, cos) = 30_f32.to_radians().sin_cos();
    assert!(has(-w * cos, w * sin, h * sin, h * cos), "{matrices:?}");
    /* The crop: the whole picture twice the frame's width. */
    assert!(has(2.0, 0.0, 0.0, 1.0 / 0.85), "{matrices:?}");
    /* The padding: two thirds of the frame. */
    assert!(has(2.0 / 3.0, 0.0, 0.0, 2.0 / 3.0), "{matrices:?}");
}

/// The content-keyed layout caches see a crop — which moves no geometry — and
/// a rotation: a warm paint after either equals a cold one. The fixture's float
/// is left out: a wrapping float makes every paragraph of its page lay out
/// again without the paragraph cache, which would hide a key that misses the
/// framing.
#[test]
fn the_layout_caches_are_keyed_by_the_framing() {
    let mut e = open();
    let mut doc = e.undo.current().clone();
    doc.blocks.truncate(4);
    e.undo.push(doc);
    e.invalidate_layout_snapshot();
    let lookups = |e: &Engine| {
        let seen = e.layout_cache.borrow().observed();
        (seen.paragraph_hits, seen.paragraph_misses)
    };
    assert_eq!(draws(&e).len(), 4);
    assert_eq!(lookups(&e), (0, 4));
    let mut edited = |f: ImageFraming| {
        let mut doc = e.undo.current().clone();
        let p = doc.blocks[1].as_paragraph_mut().expect("paragraph");
        if let engine::InlineKind::Image { framing, .. } = &mut p.inline_objects[0].kind {
            *framing = f;
        }
        e.undo.push(doc);
        e.invalidate_layout_snapshot();
        let (hits, misses) = lookups(&e);
        let warm = draws(&e);
        assert_eq!(
            lookups(&e),
            (hits + 3, misses + 1),
            "only the edited paragraph is laid out again"
        );
        let cold = draws(&crate::tests::test_engine_with_doc(
            e.undo.current().clone(),
        ));
        assert_eq!(warm, cold, "{f:?}");
        warm[1]
    };
    let crop = ImageCrop {
        top: 50_000,
        ..Default::default()
    };
    let mut framing = ImageFraming {
        crop,
        ..Default::default()
    };
    let (_, painted, turn) = edited(framing);
    assert_eq!((painted, turn), (crop, None), "a crop-only change repaints");
    framing.rotation = 180 * 60_000;
    let (_, painted, half_turn) = edited(framing);
    assert_eq!(painted, crop);
    assert!(half_turn.is_some(), "a half turn moves no geometry either");
    framing.flip_h = true;
    let (_, _, mirrored) = edited(framing);
    assert!(mirrored.is_some() && mirrored != half_turn);
}

/// Copy the paragraph with the turned picture, paste it at the start: the
/// pasted picture has the same frame, rotation and bytes.
#[test]
fn a_pasted_copy_keeps_its_framing() {
    let mut e = open();
    let select = |e: &mut Engine, block: u32, from: u32, to: u32| {
        apply(
            e,
            Command::SetSelection {
                range: bridge::LogicalRange {
                    start: bridge::LogicalPos {
                        path: bridge::BlockPath::top(block),
                        offset: from,
                    },
                    end: bridge::LogicalPos {
                        path: bridge::BlockPath::top(block),
                        offset: to,
                    },
                },
                caret: bridge::LogicalPos {
                    path: bridge::BlockPath::top(block),
                    offset: to,
                },
            },
        );
    };
    for (block, at) in [(1_u32, 8_u32), (2, 7)] {
        let want = framing_at(&e, block);
        select(&mut e, block, at, at + 3);
        let Event::ClipboardPayload { html, .. } = apply(
            &mut e,
            Command::GetSelectionAsClipboard {
                include_docx: Some(false),
            },
        ) else {
            panic!("clipboard");
        };
        select(&mut e, 0, 0, 0);
        apply(
            &mut e,
            Command::PasteHtml {
                html,
                media: Vec::new(),
            },
        );
        let pasted = e
            .undo
            .current()
            .paragraph_at_path(&EngineBlockPath::top(0))
            .expect("paragraph")
            .inline_objects[0]
            .clone();
        let engine::InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } = &pasted.kind
        else {
            panic!("picture");
        };
        assert_eq!(((*width_emu, *height_emu), *framing), want);
        apply(&mut e, Command::Undo);
    }
}

/// The tilted picture covers 4 pt above its own paragraph. At the editor's
/// text size that pushes the line above onto a second row, which moves the
/// paragraph and the picture down, which frees the line again: no layout is
/// at rest. The picture then stays at the place it had before the text gave
/// way, and every line keeps clear of it; the text used to run beneath it.
#[test]
fn text_keeps_clear_of_a_picture_that_moves_its_own_paragraph() {
    let mut e = open();
    for scale in [1.0, 2.0] {
        {
            let cfg = e.layout_cfg.as_mut().expect("layout config");
            (cfg.px_size, cfg.line_height) = (24.0, 36.0);
            (cfg.scale, cfg.base_scale) = (scale, scale);
        }
        let (pages, _, _, info) = e.build_pages(scale, false, None).expect("layout");
        assert_eq!(
            info.degradations
                .iter()
                .map(|d| d.reason)
                .collect::<Vec<_>>(),
            [LayoutDegradeReason::WrapOscillation]
        );
        let page = &pages[0];
        let float = &page.floats[0];
        let (at, size) = float.painted_rect();
        let mut beside = 0;
        for p in page.blocks.iter().filter_map(|b| b.as_paragraph()) {
            for l in &p.lines {
                let top = page.margins.top + p.origin.y + l.origin.y;
                if top + l.height <= at.y || top >= at.y + size.height {
                    continue;
                }
                beside += 1;
                let left = page.margins.left + p.origin.x + l.origin.x;
                /* A space a wrapped line ends with hangs (#702). */
                let space = 8.0 * scale;
                assert!(
                    left + l.width - space <= at.x,
                    "the line at {top} runs beneath the picture at {at:?}"
                );
            }
        }
        assert!(beside >= 5, "{beside} lines stand beside the picture");
        /* What the document says about its place still holds: 27 pt between
        the paragraph and the unrotated frame. */
        let offset = float.origin.y - float.frame_origin.y;
        assert!((offset - 27.0 * scale).abs() < 0.01, "{offset}");
    }
}
