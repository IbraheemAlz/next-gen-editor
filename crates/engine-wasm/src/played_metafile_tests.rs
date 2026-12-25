//! Issue #1082 - what a metafile draws, in the frame of its picture: on the
//! page, in the PDF and for the browser that makes the bitmaps in it.

use super::*;
use crate::foreign_pictures::tests::{painted, scene, swap};
use crate::picture_command_tests::{apply, every_place, text_doc, the_picture};
use layout::metafile::read;
use render::scene::DisplayCmd;

/* The player's own tests use the rest of it. */
#[allow(dead_code)]
#[path = "../../layout/src/metafile/test_files.rs"]
pub(crate) mod test_files;
use test_files::{Emf, Wmf, dib};

const RED: [u8; 3] = [0xC0, 0, 0];
const BLUE: [u8; 3] = [0, 0, 0xFF];
const COPY: i32 = 0x00CC_0020;

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

/// Twice as wide as high, like the pictures of [`every_place`]: red on its
/// left half, a word at the top of the right one, a bitmap under it.
fn letterhead() -> engine::ImageBlob {
    let pixels = dib::file(1, 1, 24, 0, &[], &[0, 0xB0, 0, 0]);
    let data = Emf::new(200, 100)
        .brush(1, RED)
        .call(37, &[i32::MIN | 8])
        .call(43, &[0, 0, 100, 100])
        .call(18, &[1])
        .call(24, &[i32::from_le_bytes([0, 0, 0xFF, 0])])
        .text("Invoice", 110, 10, 0, Some(10))
        .bitmap(&pixels, (1, 1), [110, 60, 80, 30], COPY)
        .finish();
    engine::ImageBlob {
        content_type: "image/x-emf".to_string(),
        data: data.into(),
    }
}

/// The runs of glyphs in `color`: where they stand and how large.
fn letters(cmds: &[DisplayCmd], color: [u8; 4]) -> Vec<(kurbo::Affine, f32, usize)> {
    let mut within = vec![kurbo::Affine::IDENTITY];
    let mut out = Vec::new();
    for c in cmds {
        match c {
            DisplayCmd::PushTransform(t) => within.push(*within.last().unwrap() * *t),
            DisplayCmd::PopTransform => {
                within.pop();
            }
            DisplayCmd::DrawGlyphRun(run) if run.paint.solid_rgba8() == Some(color) => {
                out.push((*within.last().unwrap(), run.px_size, run.glyphs.len()));
            }
            _ => {}
        }
    }
    out
}

#[test]
fn a_metafile_is_drawn_wherever_its_picture_stands() {
    for (place, mut e) in every_place() {
        swap(&mut e, &letterhead());
        let cmds = scene(&e);
        let [half] = painted(&cmds, opaque(RED))[..] else {
            panic!("{place}: {cmds:?}");
        };
        /* The frame is 144 x 72 points. */
        let near = |a: f64, b: f64| (a - b).abs() < 0.2;
        assert!(
            near(half.width(), 72.0) && near(half.height(), 72.0),
            "{place}: {half:?}"
        );
        let [(_, size, count)] = letters(&cmds, opaque(BLUE))[..] else {
            panic!("{place}: {cmds:?}");
        };
        assert_eq!(count, "Invoice".len(), "{place}");
        assert!(size > 1.0, "{place}");
        let key = the_picture(&mut e).media_key;
        let bitmaps: Vec<_> = cmds
            .iter()
            .filter_map(|c| match c {
                DisplayCmd::DrawImage {
                    rect, media_key, ..
                } => Some((*rect, media_key.clone())),
                _ => None,
            })
            .collect();
        let [(rect, name)] = &bitmaps[..] else {
            panic!("{place}: {bitmaps:?}");
        };
        assert_eq!(*name, bitmap_key(&key, 0), "{place}");
        assert!(
            near(rect.width(), 57.6) && near(rect.height(), 21.6),
            "{place}: {rect:?}"
        );
        /* The browser is asked for that bitmap and for nothing else. */
        let media = &e.undo.current().media;
        let names = crate::foreign_pictures::bitmaps(&key, &media[&key]);
        assert!(names.iter().eq([name]), "{place}: {names:?}");
        let (kind, png) = crate::foreign_pictures::browser_file(media, name).expect("a bitmap");
        assert_eq!(kind, "image/png");
        assert_eq!(
            Some(png.into_owned()),
            engine::png_file(1, 1, 3, &[0, 0xB0, 0])
        );
        assert!(crate::foreign_pictures::browser_file(media, &key).is_none());
        assert!(std::ptr::eq(
            crate::foreign_pictures::file_of(media, name).expect("the metafile"),
            &media[&key]
        ));
    }
}

#[test]
fn the_pdf_draws_it_too_and_misses_nothing() {
    for (place, mut e) in every_place() {
        swap(&mut e, &letterhead());
        let pdf = Command::ExportPdf {
            conformance: PdfConformance::A1b,
            page_background: None,
        };
        let Event::PdfExported { bytes, notes, .. } = apply(&mut e, pdf) else {
            panic!("{place}: no PDF");
        };
        assert!(notes.is_empty(), "{place}: {notes:?}");
        let text = format_pdf::test_support::extracted_text(&bytes).concat();
        assert!(text.contains("Invoice"), "{place}: {text}");
        let images = bytes
            .windows(15)
            .filter(|w| w == b"/Subtype /Image")
            .count();
        assert_eq!(images, 1, "{place}");
    }
}

fn fonts() -> FontStack {
    let e = crate::tests::test_engine_with_doc(text_doc());
    e.build_pages(1.0, false, None).expect("layout").1
}

/// One px per point, in its own colours.
const PLAIN: (f32, bool) = (1.0, false);

fn drawn(file: Vec<u8>, width: f32, height: f32) -> Arc<DrawingBox> {
    let played = read(&file).expect("a picture");
    drawing(&played, "p", Size { width, height }, PLAIN, &fonts())
}

/// The corners of the first line of a text, from where it begins.
fn line(item: &DrawingItem) -> [Point; 2] {
    let DrawingItem::Text(text) = item else {
        panic!("{item:?}");
    };
    let LayoutBlock::Paragraph(p) = &text.blocks[0] else {
        panic!("{item:?}");
    };
    let advance = |r: &layout::VisualRun| r.glyphs.iter().map(|g| g.x_advance).sum::<f32>();
    let width: f32 = p.lines[0].runs.iter().map(advance).sum();
    let base = p.lines[0].origin.y + p.lines[0].baseline;
    let x = p.lines[0].origin.x;
    [
        Point { x, y: base },
        Point {
            x: x + width,
            y: base,
        },
    ]
    .map(|p| text.transform.apply(p))
}

#[track_caller]
fn at(p: Point, x: f32, y: f32) {
    assert!(
        (p.x - x).abs() < 0.1 && (p.y - y).abs() < 0.1,
        "{p:?}, not {x} {y}"
    );
}

/// As long as the file says, whatever face stands in; on its reference point,
/// as it is aligned; turned about it.
#[test]
fn words_take_the_room_the_file_gives_them() {
    let wide = |f: Emf, step| f.text("Wide", 50, 50, 0, step);
    let f = Emf::new(100, 100).call(18, &[1]).call(22, &[24]);
    let f = wide(f, Some(10)).call(22, &[24 | 6]);
    let f = wide(f, Some(10)).call(22, &[24 | 2]);
    let d = drawn(wide(f, Some(10)).finish(), 200.0, 100.0);
    let texts = d.items.iter().filter(|i| matches!(i, DrawingItem::Text(_)));
    let ends: Vec<_> = texts.map(line).collect();
    /* The picture is shown twice as wide as it was drawn. */
    for ([a, b], x) in ends.iter().zip([100.0, 60.0, 20.0]) {
        at(*a, x, 50.0);
        at(*b, x + 80.0, 50.0);
    }

    /* A quarter up, 90 degrees against the clock. */
    let mut font = vec![0; 332];
    font[0] = 1;
    font[4..8].copy_from_slice(&(-12i32).to_le_bytes());
    font[12..16].copy_from_slice(&900i32.to_le_bytes());
    let f = Emf::new(100, 100).record(82, &font).call(37, &[1]);
    let f = f
        .call(18, &[1])
        .call(22, &[24])
        .text("Wide", 50, 50, 0, Some(10));
    let d = drawn(f.finish(), 200.0, 100.0);
    let [a, b] = line(
        d.items
            .iter()
            .find(|i| matches!(i, DrawingItem::Text(_)))
            .unwrap(),
    );
    at(a, 100.0, 50.0);
    at(b, 100.0, 10.0);
}

#[test]
fn a_line_can_be_seen_and_a_dash_goes_with_it() {
    let file = Emf::new(1_000, 1_000)
        .call(43, &[0, 0, 500, 500])
        .call(38, &[1, 1, 40, 0, 0])
        .call(37, &[1])
        .call(43, &[0, 0, 500, 500])
        .finish();
    let d = drawn(file, 100.0, 100.0);
    let strokes: Vec<_> = d
        .items
        .iter()
        .filter_map(|i| match i {
            DrawingItem::Path(p) => p.stroke.as_ref(),
            _ => None,
        })
        .collect();
    let [hairline, dashed] = strokes[..] else {
        panic!("{:?}", d.items);
    };
    assert_eq!(hairline.width, HAIRLINE);
    assert!((dashed.width - 4.0).abs() < 0.01 && hairline.dash.is_empty());
    assert!(dashed.dash.len() >= 2 && dashed.dash.iter().all(|len| *len >= 4.0));
}

/// Every clip that is opened is closed, and what lies outside stays outside.
#[test]
fn clips_are_paired() {
    let file = Wmf::new(100, 100)
        .call(0x0416, &[50, 50, 0, 0])
        .brush(0, RED)
        .call(0x041B, &[90, 90, 10, 10])
        .call(0x0416, &[40, 40, 0, 0])
        .call(0x041B, &[90, 90, 10, 10])
        .finish();
    let d = drawn(file, 200.0, 200.0);
    let mut open = Vec::new();
    let mut seen = Vec::new();
    for item in &d.items {
        match item {
            DrawingItem::Clip(r) => open.push(*r),
            DrawingItem::Unclip => {
                open.pop().expect("an open one");
            }
            _ => seen.push(open.clone()),
        }
    }
    assert!(open.is_empty());
    let frame = [-1.0, -1.0, 201.0, 201.0];
    assert_eq!(seen[0], [frame, [0.0, 0.0, 100.0, 100.0]]);
    assert_eq!(seen[1], [frame, [0.0, 0.0, 80.0, 80.0]]);
}

/// The same file, picture, size and faces are one drawing; anything else is
/// another one, by its key too: a cached paragraph asks for it.
#[test]
fn a_drawing_is_made_once() {
    let file = read(&letterhead().data).expect("a picture");
    let other = read(&Wmf::new(9, 9).call(0x041B, &[9, 9, 0, 0]).finish()).expect("a picture");
    let size = Size {
        width: 144.0,
        height: 72.0,
    };
    let half = Size {
        width: 72.0,
        height: 72.0,
    };
    let fonts = fonts();
    let first = drawing(&file, "p", size, PLAIN, &fonts);
    assert!(Arc::ptr_eq(
        &first,
        &drawing(&file, "p", size, PLAIN, &fonts)
    ));
    let others = [
        drawing(&other, "p", size, PLAIN, &fonts),
        drawing(&file, "q", size, PLAIN, &fonts),
        drawing(&file, "p", half, PLAIN, &fonts),
        drawing(&file, "p", size, (2.0, false), &fonts),
        drawing(&file, "p", size, (1.0, true), &fonts),
        drawing(
            &file,
            "p",
            size,
            PLAIN,
            &FontStack::from_faces(HashMap::new(), "none"),
        ),
    ];
    assert!(others.iter().all(|d| d.key != first.key));
}
