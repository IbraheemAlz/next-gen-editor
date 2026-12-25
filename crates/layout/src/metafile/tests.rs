//! The player, record by record: a file is written, played, and what it paints
//! compared with what the calls of the same name draw.

use super::*;
use crate::vector::{PathSeg, VectorPaint};

#[path = "test_files.rs"]
mod test_files;
use test_files::{Emf, Wmf, dib as bitmap};

#[path = "cut_short_tests.rs"]
mod cut_short_tests;

const RED: [u8; 3] = [0xC0, 0, 0];
const BLUE: [u8; 3] = [0, 0, 0xFF];

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

fn paths(m: &Metafile) -> Vec<&PathItem> {
    let of = |m: &'_ Mark| matches!(m.what, What::Path(_));
    m.marks
        .iter()
        .filter(|m| of(m))
        .map(|m| match &m.what {
            What::Path(item) => item,
            _ => unreachable!(),
        })
        .collect()
}

fn words(m: &Metafile) -> Vec<&Words> {
    m.marks
        .iter()
        .filter_map(|m| match &m.what {
            What::Words(w) => Some(&**w),
            _ => None,
        })
        .collect()
}

fn placed(m: &Metafile) -> Vec<&Placed> {
    m.marks
        .iter()
        .filter_map(|m| match &m.what {
            What::Bitmap(b) => Some(b),
            _ => None,
        })
        .collect()
}

fn bounds(item: &PathItem) -> [f32; 4] {
    item.path.bounds().expect("a path")
}

#[track_caller]
fn near(a: &[f32], b: &[f32]) {
    let all = a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02);
    assert!(all, "{a:?} is not {b:?}");
}

/// Where a path ends, in whole units.
fn end(item: &PathItem) -> (i32, i32) {
    let p = item.path.pen();
    (p.x.round() as i32, p.y.round() as i32)
}

// --- WMF ---------------------------------------------------------------------

#[test]
fn a_shape_has_its_pen_its_brush_and_its_place() {
    let file = Wmf::new(200, 100)
        .brush(0, RED)
        .pen(1, 4, BLUE)
        .call(0x041B, &[60, 90, 20, 10])
        .call(0x0418, &[100, 200, 0, 100])
        .finish();
    let m = read(&file).expect("a picture");
    assert_eq!((m.size.width, m.size.height), (200.0, 100.0));
    let [rect, ellipse] = paths(&m)[..] else {
        panic!("{:?}", m.marks);
    };
    near(&bounds(rect), &[10.0, 20.0, 90.0, 60.0]);
    assert_eq!(rect.fill, Some(VectorPaint::Solid(opaque(RED))));
    let stroke = rect.stroke.as_ref().expect("a line");
    assert_eq!(stroke.paint, VectorPaint::Solid(opaque(BLUE)));
    near(&[stroke.width], &[4.0]);
    near(&bounds(ellipse), &[100.0, 0.0, 200.0, 100.0]);
}

/// The window of the calls fills the picture, wherever it lies, however large
/// its units are and whichever way they count.
#[test]
fn the_window_is_the_picture() {
    let drawn = |window: &[(u16, [i16; 2])]| {
        let mut f = Wmf::new(100, 100);
        for (function, v) in window {
            f = f.call(*function, v);
        }
        let file = f.call(0x041B, &[50, 50, 0, 0]).finish();
        bounds(paths(&read(&file).expect("a picture"))[0])
    };
    near(&drawn(&[]), &[0.0, 0.0, 50.0, 50.0]);
    near(&drawn(&[(0x020C, [1000, 1000])]), &[0.0, 0.0, 5.0, 5.0]);
    near(&drawn(&[(0x020B, [-50, -20])]), &[20.0, 50.0, 70.0, 100.0]);
    /* Up the page. */
    near(
        &drawn(&[(0x020B, [100, 0]), (0x020C, [-100, 100])]),
        &[0.0, 50.0, 50.0, 100.0],
    );
}

#[test]
fn without_a_size_of_its_own_a_file_is_as_large_as_its_window() {
    let file = Wmf::bare()
        .call(0x020C, &[300, 400])
        .call(0x0325, &[3, 0, 0, 10, 20, 30, 40])
        .finish();
    let m = read(&file).expect("a picture");
    assert_eq!((m.size.width, m.size.height), (400.0, 300.0));
    let line = paths(&m)[0];
    assert!(line.fill.is_none());
    assert_eq!(line.path.segs().len(), 3);
    assert_eq!(end(line), (30, 40));
    /* Nothing says how large this one is. */
    assert!(read(&Wmf::bare().call(0x041B, &[9, 9, 0, 0]).finish()).is_none());
}

/// Objects take the first free number; a deleted one stays in use until the
/// next is selected.
#[test]
fn a_number_that_is_free_is_used_again() {
    let square = [10, 10, 0, 0];
    let file = Wmf::new(100, 100)
        .brush(0, RED)
        .call(0x01F0, &[0])
        .call(0x041B, &square)
        .brush(0, BLUE)
        .call(0x041B, &square)
        .call(0x012D, &[7])
        .call(0x041B, &square)
        .finish();
    let m = read(&file).expect("a picture");
    let fills: Vec<_> = paths(&m).iter().map(|p| p.fill.clone()).collect();
    let solid = |c| Some(VectorPaint::Solid(opaque(c)));
    assert_eq!(fills, [solid(RED), solid(BLUE), solid(BLUE)]);
}

#[test]
fn what_is_put_aside_comes_back() {
    let square = [10, 10, 0, 0];
    let file = Wmf::new(100, 100)
        .brush(0, RED)
        .call(0x001E, &[])
        .call(0x0416, &[50, 60, 10, 20])
        .brush(1, BLUE)
        .call(0x041B, &square)
        .call(0x0127, &[-1])
        .call(0x041B, &square)
        /* There is nothing left to go back to. */
        .call(0x0127, &[-1])
        .call(0x041B, &square)
        .finish();
    let m = read(&file).expect("a picture");
    let clips: Vec<_> = m.marks.iter().map(|m| m.clip).collect();
    assert_eq!(clips, [Some([20.0, 10.0, 60.0, 50.0]), None, None]);
    assert_eq!(
        paths(&m)[2].fill,
        Some(VectorPaint::Solid(opaque(RED))),
        "the brush came back too"
    );
}

/// Letters are bytes of the font's own alphabet.
#[test]
fn text_is_read_in_the_alphabet_of_its_font() {
    let file = Wmf::new(400, 100)
        .font(0, -20, 178, "Traditional Arabic")
        .call(0x012E, &[24])
        .text(&[0xE3, 0xD1, 0xCD, 0xC8, 0xC7], 200, 50)
        .font(1, 23, 0, "Arial")
        .call(0x0102, &[1])
        .text(b"100 \x80", 10, 20)
        .font(2, -20, 2, "Symbol")
        .text(b"ab", 10, 80)
        .finish();
    let m = read(&file).expect("a picture");
    let [arabic, euro, greek] = words(&m)[..] else {
        panic!("{:?}", m.marks);
    };
    assert_eq!(arabic.text, "مرحبا");
    assert_eq!(arabic.family, "Traditional Arabic");
    assert_eq!((arabic.em, arabic.at.x, arabic.at.y), (20.0, 200.0, 50.0));
    assert_eq!((arabic.across, arabic.down), (Across::Left, Down::Baseline));
    assert_eq!(arabic.ground, Some([255; 4]), "letters cover their ground");
    assert_eq!((euro.text.as_str(), euro.ground), ("100 €", None));
    near(&[euro.em], &[20.0]);
    assert_eq!(greek.text, "\u{F061}\u{F062}");
}

#[test]
fn every_code_page_is_whole() {
    for charset in 0..=255u8 {
        let all: Vec<u8> = (1..=255).collect();
        let text = code_pages::text(&all, charset);
        assert_eq!(text.chars().count(), 255, "{charset}");
        if charset != code_pages::SYMBOL {
            assert!(text.starts_with("\u{1}\u{2}\u{3}"), "{charset}");
        }
    }
    let letters = |bytes: &[u8], charset| code_pages::text(bytes, charset);
    assert_eq!(letters(b"\xC0\xFF\xB8", 204), "Аяё");
    assert_eq!(letters(b"\xE9\xDF", 0), "éß");
    assert_eq!(letters(b"\xC1\xE1\xFE", 161), "Αα\u{3CE}");
    assert_eq!(letters(b"\xE0\xFA", 177), "את");
    assert_eq!(letters(b"\xFD\xDD", 162), "ıİ");
    assert_eq!(letters(b"\xF8\xB3", 238), "řł");
}

// --- EMF ---------------------------------------------------------------------

#[test]
fn the_frame_of_an_emf_is_the_picture() {
    let mut file = Emf::new(300, 200)
        .brush(1, RED)
        .points(86, &[(0, 0), (300, 0), (300, 200)])
        .finish();
    let m = read(&file).expect("a picture");
    near(&[m.size.width, m.size.height], &[300.0, 200.0]);
    near(&bounds(paths(&m)[0]), &[0.0, 0.0, 300.0, 200.0]);
    /* A frame that begins elsewhere: 0.01 mm, 4 pixels a millimetre. */
    file[24..28].copy_from_slice(&2_500i32.to_le_bytes());
    let m = read(&file).expect("a picture");
    near(&[m.size.width], &[200.0]);
    near(&bounds(paths(&m)[0]), &[-100.0, 0.0, 200.0, 200.0]);
    /* Without one, what is painted. */
    file[24..40].fill(0);
    near(&[read(&file).expect("a picture").size.width], &[300.0]);
}

#[test]
fn window_viewport_and_world_are_one_map() {
    let square = [0, 0, 10, 10];
    let world = |v: [f32; 6]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let file = Emf::new(100, 100)
        .call(17, &[8])
        .call(9, &[1000, 1000])
        .call(11, &[100, -100])
        .call(12, &[0, 100])
        .call(43, &[0, 0, 500, 200])
        .call(17, &[1])
        .call(12, &[0, 0])
        /* Turned by a right angle, then moved. */
        .record(35, &world([0.0, 1.0, -1.0, 0.0, 50.0, 20.0]))
        .call(43, &square)
        .call(36, &[0, 0, 0, 0, 0, 0, 1])
        .call(43, &square)
        /* Two millimetres up, in steps of a tenth. */
        .call(17, &[2])
        .call(12, &[0, 50])
        .call(43, &[0, 0, 20, 20])
        .finish();
    let m = read(&file).expect("a picture");
    let boxes: Vec<_> = paths(&m).iter().map(|p| bounds(p)).collect();
    near(&boxes[0], &[0.0, 80.0, 50.0, 100.0]);
    near(&boxes[1], &[40.0, 20.0, 50.0, 30.0]);
    near(&boxes[2], &[0.0, 0.0, 10.0, 10.0]);
    near(&boxes[3], &[0.0, 42.0, 8.0, 50.0]);
}

/// Against the clock on the page: from the right end of the circle to its top
/// is a quarter, the other way round three.
#[test]
fn arcs_run_against_the_clock() {
    let circle = [0, 0, 100, 100];
    let quarter = [0, 0, 100, 100, 200, 50, 50, -100];
    let file = Emf::new(100, 100)
        .call(45, &quarter)
        .call(57, &[2])
        .call(45, &quarter)
        .call(57, &[1])
        .call(47, &quarter)
        .call(46, &quarter)
        .call(45, &[circle.as_slice(), &[100, 50, 100, 50]].concat())
        .finish();
    let m = read(&file).expect("a picture");
    let p = paths(&m);
    near(&bounds(p[0]), &[50.0, 0.0, 100.0, 50.0]);
    assert_eq!(end(p[0]), (50, 0));
    assert!(p[0].fill.is_none(), "an arc is a line");
    near(&bounds(p[1]), &[0.0, 0.0, 100.0, 100.0]);
    assert_eq!(end(p[1]), (50, 0));
    /* A piece of a pie, with its middle, and a chord. */
    assert_eq!(end(p[2]), (50, 50));
    assert_eq!(p[2].path.segs().len(), 4);
    assert_eq!(end(p[3]), (100, 50));
    assert!(p[2].fill.is_some() && p[3].fill.is_some());
    /* From a point to the same point is all of it. */
    near(&bounds(p[4]), &[0.0, 0.0, 100.0, 100.0]);
}

#[test]
fn lines_go_on_from_the_current_position() {
    let file = Emf::new(100, 100)
        .call(27, &[10, 10])
        .call(54, &[50, 10])
        .call(54, &[50, 60])
        .points(89, &[(20, 60), (20, 20)])
        .points(88, &[(20, 30), (30, 40), (40, 40)])
        .call(27, &[0, 0])
        .call(54, &[5, 5])
        .pen(1, 3, RED)
        .call(54, &[9, 9])
        .finish();
    let m = read(&file).expect("a picture");
    let p = paths(&m);
    assert_eq!(p.len(), 3, "one pen, one line: {:?}", m.marks);
    assert_eq!(p[0].path.segs().len(), 6);
    assert_eq!(end(p[0]), (40, 40));
    assert!(matches!(p[0].path.segs()[5], PathSeg::CubicTo(..)));
    assert_eq!((end(p[1]), end(p[2])), ((5, 5), (9, 9)));
}

/// BEGINPATH … ENDPATH: nothing shows until the path is painted, as a whole.
#[test]
fn a_path_is_painted_when_it_is_complete() {
    let circle = |f: Emf| {
        f.call(59, &[])
            .call(27, &[10, 10])
            .call(54, &[90, 10])
            .call(54, &[90, 90])
            .call(61, &[])
            .points(86, &[(20, 20), (30, 20), (30, 30)])
            .call(60, &[])
    };
    let f = circle(Emf::new(100, 100).brush(1, BLUE)).call(62, &[0, 0, 0, 0]);
    let f = circle(f).call(63, &[0, 0, 0, 0]);
    let f = circle(f)
        .call(67, &[5])
        .call(43, &[0, 0, 100, 100])
        .call(75, &[0, 5])
        .call(43, &[0, 0, 100, 100]);
    let file = circle(f).call(68, &[]).call(64, &[0, 0, 0, 0]).finish();
    let m = read(&file).expect("a picture");
    let p = paths(&m);
    assert_eq!(p.len(), 4, "{:?}", m.marks);
    assert_eq!(p[0].path.segs().len(), 8, "two figures");
    assert!(p[0].fill.is_some() && p[0].stroke.is_none());
    assert!(p[1].fill.is_some() && p[1].stroke.is_some());
    assert_eq!(m.marks[2].clip, Some([10.0, 10.0, 90.0, 90.0]));
    assert_eq!(m.marks[3].clip, None);
}

#[test]
fn stock_objects_need_no_record() {
    let square = [0, 0, 10, 10];
    let stock = |n: u32| (0x8000_0000 | n) as i32;
    let file = Emf::new(100, 100)
        .call(37, &[stock(4)])
        .call(37, &[stock(8)])
        .call(43, &square)
        .call(37, &[stock(5)])
        .call(37, &[stock(7)])
        .call(43, &square)
        /* No brush and no pen: nothing. */
        .call(37, &[stock(8)])
        .call(43, &square)
        .finish();
    let m = read(&file).expect("a picture");
    let p = paths(&m);
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].fill, Some(VectorPaint::Solid([0, 0, 0, 255])));
    assert!(p[0].stroke.is_none() && p[1].fill.is_none() && p[1].stroke.is_some());
}

#[test]
fn a_text_knows_its_length_its_turn_and_its_ground() {
    let mut font = vec![0; 332];
    font[0] = 1;
    font[4..8].copy_from_slice(&(-12i32).to_le_bytes());
    font[12..16].copy_from_slice(&900i32.to_le_bytes());
    font[20..24].copy_from_slice(&700i32.to_le_bytes());
    font[24] = 1;
    for (i, u) in "Calibri".encode_utf16().enumerate() {
        font[32 + 2 * i..34 + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    let file = Emf::new(100, 100)
        .record(82, &font)
        .call(37, &[1])
        .call(24, &[0x0000_00C0])
        .call(25, &[0x00FF_0000])
        .call(22, &[6])
        .text("مجموع", 30, 40, 0, Some(5))
        .call(22, &[1])
        .call(18, &[1])
        .call(27, &[7, 8])
        .text("ab", 0, 0, 0, Some(6))
        .text("cd", 0, 0, 0, None)
        /* Letters by number say nothing we could show. */
        .text("ef", 0, 0, 0x10, None)
        .finish();
    let m = read(&file).expect("a picture");
    let [sum, ab, cd] = words(&m)[..] else {
        panic!("{:?}", m.marks);
    };
    assert_eq!(
        (sum.text.as_str(), sum.family.as_str()),
        ("مجموع", "Calibri")
    );
    assert!(sum.bold && sum.italic && !sum.underline);
    assert_eq!((sum.em, sum.width), (12.0, Some(25.0)));
    near(&[sum.turn.to_degrees()], &[-90.0]);
    assert_eq!((sum.across, sum.down), (Across::Centre, Down::Top));
    assert_eq!(sum.color, opaque(RED));
    assert_eq!(sum.ground, Some(opaque(BLUE)));
    assert_eq!(((ab.at.x, ab.at.y), ab.ground), ((7.0, 8.0), None));
    assert_eq!((cd.at.x, cd.at.y), (19.0, 8.0), "behind the one before");
}

#[test]
fn an_area_goes_from_one_colour_to_another() {
    let vertex = |x: i32, y: i32, [r, g, b]: [u8; 3]| {
        let mut v = [x.to_le_bytes(), y.to_le_bytes()].concat();
        v.extend([0, r, 0, g, 0, b, 0, 0]);
        v
    };
    let record = |mode: i32, last: &[i32]| {
        let mut p: Vec<u8> = [0, 0, 0, 0, 3, 1, mode]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        p.extend(vertex(0, 0, RED));
        p.extend(vertex(50, 40, BLUE));
        p.extend(vertex(0, 40, [0, 0, 0]));
        p.extend(last.iter().flat_map(|v| v.to_le_bytes()));
        p
    };
    let file = Emf::new(100, 100)
        .record(118, &record(1, &[0, 1]))
        .record(118, &record(2, &[0, 1, 2]))
        .finish();
    let m = read(&file).expect("a picture");
    let p = paths(&m);
    let Some(VectorPaint::Linear { from, to, stops }) = &p[0].fill else {
        panic!("{:?}", p[0].fill);
    };
    assert_eq!((from.y, to.y), (0.0, 40.0));
    assert_eq!(
        (stops[0].color, stops[1].color),
        (opaque(RED), opaque(BLUE))
    );
    assert_eq!(
        p[1].fill,
        Some(VectorPaint::Solid([0xC0 / 3, 0, 0xFF / 3, 255]))
    );
}

// --- bitmaps -----------------------------------------------------------------

/// Two lines of two pixels, the lowest first: blue green / red white.
const PIXELS: [u8; 16] = [
    0xFF, 0, 0, 0, 0xFF, 0, 0, 0, /* */ 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0,
];
const COPY: i32 = 0x00CC_0020;

fn png(w: u32, h: u32, channels: usize, samples: &[u8]) -> Option<Vec<u8>> {
    engine::png_file(w, h, channels, samples)
}

#[test]
fn a_bitmap_is_a_picture_of_its_own() {
    let dib = bitmap::file(2, 2, 24, 0, &[], &PIXELS);
    let file = Emf::new(100, 100)
        .bitmap(&dib, (2, 2), [10, 20, 40, 30], COPY)
        /* Upside down, and only its right half. */
        .bitmap(&dib, (2, 2), [10, 60, 40, -30], COPY)
        .finish();
    let m = read(&file).expect("a picture");
    assert_eq!((m.bitmaps(), placed(&m).len()), (2, 2));
    near(&placed(&m)[0].rect, &[10.0, 20.0, 50.0, 50.0]);
    assert!(!placed(&m)[0].flip_v && placed(&m)[1].flip_v);
    near(&placed(&m)[1].rect, &[10.0, 30.0, 50.0, 60.0]);
    let seen = [0xFF, 0, 0, 0xFF, 0xFF, 0xFF, 0, 0, 0xFF, 0, 0xFF, 0];
    assert_eq!(m.bitmap(&file, 0), png(2, 2, 3, &seen));
    assert_eq!(m.bitmap(&file, 2), None);
}

#[test]
fn every_kind_of_bitmap_shows_its_colours() {
    let table = [[0, 0, 0], [255, 255, 255], [192, 0, 0], [0, 0, 255]];
    let all = |depth, packing, rows: &[u8]| {
        let dib = bitmap::file(2, -2, depth, packing, &table, rows);
        let file = Emf::new(9, 9)
            .bitmap(&dib, (2, 2), [0, 0, 9, 9], COPY)
            .finish();
        read(&file)?.bitmap(&file, 0)
    };
    let seen = |colors: [usize; 4]| png(2, 2, 3, &colors.map(|c| table[c]).concat());
    assert_eq!(
        all(1, 0, &[0x40, 0, 0, 0, 0x80, 0, 0, 0]),
        seen([0, 1, 1, 0])
    );
    assert_eq!(
        all(4, 0, &[0x23, 0, 0, 0, 0x10, 0, 0, 0]),
        seen([2, 3, 1, 0])
    );
    assert_eq!(all(8, 0, &[2, 3, 0, 0, 1, 0, 0, 0]), seen([2, 3, 1, 0]));
    /* Runs: two of colour 2; one, then one by itself. */
    let runs = [2, 2, 0, 0, 1, 1, 1, 3, 0, 1];
    assert_eq!(all(8, 1, &runs), seen([2, 2, 1, 3]));
    let raw = [0, 4, 1, 2, 3, 1, 0, 1];
    assert_eq!(all(8, 1, &raw), seen([1, 2, 0, 0]), "a line at a time");
    assert_eq!(
        all(4, 2, &[2, 0x23, 0, 0, 2, 0x11, 0, 1]),
        seen([2, 3, 1, 1])
    );
    /* Five bits a channel. */
    let rows = [0x00, 0x7C, 0x1F, 0x00, 0xFF, 0x7F, 0x00, 0x00];
    let full = [[255, 0, 0], [0, 0, 255], [255, 255, 255], [0, 0, 0]].concat();
    assert_eq!(all(16, 0, &rows), png(2, 2, 3, &full));
    let rows = [0, 0, 0xFF, 7, 0xFF, 0, 0, 7].repeat(2);
    let full = [[255, 0, 0], [0, 0, 255]].concat().repeat(2);
    assert_eq!(all(32, 0, &rows), png(2, 2, 3, &full));
    /* Kinds nobody writes, and pixels that are not there. */
    assert_eq!(all(7, 0, &[0; 64]), None);
    assert_eq!(all(24, 0, &[0; 12]), None);
}

/// A picture with a hole: its outline is laid over the page, then the picture
/// into the outline. The page has to show through the hole.
#[test]
fn a_masked_bitmap_lets_the_page_through() {
    let mask = bitmap::file(2, 1, 1, 0, &[[0; 3], [255; 3]], &[0x40, 0, 0, 0]);
    let picture = bitmap::file(2, 1, 24, 0, &[], &[0, 0, 0xFF, 0, 0, 0, 0, 0]);
    let file = Emf::new(100, 100)
        .bitmap(&mask, (2, 1), [0, 0, 20, 10], 0x0088_00C6)
        .bitmap(&picture, (2, 1), [0, 0, 20, 10], 0x00EE_0086)
        .finish();
    let m = read(&file).expect("a picture");
    let outline = [0, 0, 0, 255, 255, 255, 255, 0];
    assert_eq!(m.bitmap(&file, 0), png(2, 1, 4, &outline));
    let inside = [255, 0, 0, 255, 0, 0, 0, 0];
    assert_eq!(m.bitmap(&file, 1), png(2, 1, 4, &inside));
}

#[test]
fn a_brush_made_of_a_picture_is_its_mean_colour() {
    let dib = bitmap::file(2, 1, 24, 0, &[], &[0, 0, 0xFF, 0xFF, 0, 0, 0, 0]);
    let mut p: Vec<u8> = vec![5, 0, 0, 0];
    p.extend(&dib);
    let file = Wmf::new(10, 10)
        .record(0x0142, &p)
        .call(0x012D, &[0])
        .call(0x041B, &[10, 10, 0, 0])
        .finish();
    let m = read(&file).expect("a picture");
    let mean = VectorPaint::Solid([127, 0, 127, 255]);
    assert_eq!(paths(&m)[0].fill, Some(mean));
}

// --- what a file may do ------------------------------------------------------

#[test]
fn a_file_that_shows_nothing_is_no_picture() {
    assert!(read(&Emf::new(100, 100).finish()).is_none());
    assert!(read(&Wmf::new(100, 100).finish()).is_none());
    let flat = Wmf::new(0, 100).call(0x041B, &[9, 9, 0, 0]);
    assert!(read(&flat.finish()).is_none());
    assert!(read(b"").is_none());
    assert!(read(&[0; 200]).is_none());
    assert!(read(b"\x89PNG\r\n\x1a\n and more of the same").is_none());
}

fn rich_files() -> [Vec<u8>; 2] {
    let dib = bitmap::file(2, 2, 24, 0, &[], &PIXELS);
    let runs = bitmap::file(2, 2, 8, 1, &[RED; 4], &[2, 2, 0, 0, 0, 2, 1, 1, 0, 1]);
    let emf = Emf::new(300, 200)
        .brush(1, RED)
        .pen(2, 3, BLUE)
        .call(33, &[])
        .points(91, &[(3, 3), (3, 0), (9, 9), (30, 40), (50, 60), (70, 80)])
        .points(85, &[(0, 0), (30, 20), (40, 20), (50, 50)])
        .call(44, &[0, 0, 80, 60, 10, 10])
        .call(41, &[50, 50, 20, 0, 0x4370_0000])
        .call(55, &[0, 0, 80, 60, 5, 5, 70, 70])
        .call(59, &[])
        .call(54, &[10, 10])
        .call(60, &[])
        .call(67, &[1])
        .text("abc د", 5, 5, 6, Some(7))
        .bitmap(&dib, (2, 2), [0, 0, 40, 30], COPY)
        .bitmap(&runs, (2, 2), [0, 0, 40, 30], COPY)
        .call(34, &[-1])
        .call(43, &[0, 0, 10, 10])
        .finish();
    let mut stretched: Vec<u8> = [0x0020i16, 0x00CC, 0, 2, 2, 0, 0, 30, 40, 0, 0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    stretched.extend(&dib);
    let wmf = Wmf::new(300, 200)
        .brush(0, RED)
        .pen(1, 3, BLUE)
        .font(2, -12, 178, "Arial")
        .call(0x0538, &[2, 3, 3, 0, 0, 9, 9, 0, 9, 1, 1, 8, 8, 1, 8])
        .call(0x0817, &[0, 0, 50, 50, 60, 80, 0, 0])
        .call(0x061C, &[10, 10, 60, 80, 0, 0])
        .text(b"abc", 4, 4)
        .call(0x0A32, &[9, 9, 2, 0, 0x4141, 5, 5])
        .record(0x0F43, &stretched)
        .finish();
    [emf, wmf]
}

/// Cut anywhere, or with any byte changed, a file is played as far as it goes:
/// no panic, no endless loop, only finite numbers.
#[test]
fn broken_files_are_played_as_far_as_they_go() {
    for file in rich_files() {
        let whole = read(&file).expect("a picture");
        assert!(whole.marks.len() >= 6, "{:?}", whole.marks);
        for len in 0..file.len() {
            read(&file[..len]);
        }
        /* A fixed sequence (Knuth's MMIX generator), so a failure repeats. */
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        for _ in 0..4_000 {
            let mut broken = file.clone();
            for _ in 0..=next(3) {
                let at = next(broken.len());
                broken[at] = [0, 1, 0x7F, 0x80, 0xFF, next(256) as u8][next(6)];
            }
            let Some(m) = read(&broken) else { continue };
            for i in 0..m.bitmaps() {
                m.bitmap(&broken, i);
            }
            assert!(paths(&m).iter().all(|p| p.is_finite()));
            assert!(words(&m).iter().all(|w| w.em > 0.0 && w.em.is_finite()));
            let clips = m.marks.iter().filter_map(|mark| mark.clip);
            assert!(clips.flatten().all(f32::is_finite));
        }
    }
}

/// Found by the nightly fuzzer: a map so large that a frame has no end and a
/// line no length. What is drawn in the frame shows, the line is as long as its
/// letters.
#[test]
fn numbers_without_an_end_stay_numbers() {
    let map = |by: f32| [by, 0.0, 0.0, by, 0.0, 0.0].map(|v| v.to_bits() as i32);
    let file = Emf::new(100, 100)
        .brush(1, RED)
        .call(35, &map(1e38))
        .text("ab", 0, 0, 0, Some(100))
        .call(30, &[-100, -100, 100, 100])
        .call(35, &map(1.0))
        .call(43, &[10, 10, 20, 20])
        .finish();
    let m = read(&file).expect("a picture");
    assert_eq!(words(&m).first().map(|w| w.width), Some(None));
    let [x0, y0, x1, y1] = m.marks.last().and_then(|mark| mark.clip).expect("a frame");
    assert!(matches!(
        m.marks.last(),
        Some(Mark {
            what: What::Path(_),
            ..
        })
    ));
    assert!(x0 < -1e9 && y0 < -1e9 && x1 > 1e9 && y1 > 1e9);
    assert!((x1 - x0).is_finite() && (y1 - y0).is_finite());
}

/// A bitmap of which less than nothing is painted.
#[test]
fn a_bitmap_painted_backwards_from_its_edge_shows_nothing() {
    let dib = bitmap::file(2, 2, 24, 0, &[], &[0; 16]);
    let file = Emf::new(9, 9).bitmap(&dib, (-1, 2), [0, 0, 9, 9], COPY);
    let mut file = file.finish();
    /* `xSrc`, the seventh number of the record behind the header. */
    let at = 88 + 8 + 4 * 6;
    file[at..at + 4].copy_from_slice(&2i32.to_le_bytes());
    assert!(read(&file).is_none());
}

/// A few bytes may claim any number of anything.
#[test]
fn what_a_file_claims_is_not_believed() {
    let huge = i32::MAX;
    let f = Emf::new(100, 100)
        .call(43, &[0, 0, 10, 10])
        .call(4, &[0, 0, 0, 0, huge, 1, 1, 2, 2])
        .call(8, &[0, 0, 0, 0, huge, huge, 3, 3])
        .call(8, &[0, 0, 0, 0, 1, huge, huge, 1, 1, 2, 2, 3, 3])
        .call(38, &[huge, 0, 1, 0, 0])
        .call(34, &[i32::MIN])
        .call(71, &[0, 0, 0, 0, huge, 1, 32, 1, huge, huge, 0, 0, 9, 9]);
    let mut p = [0i32; 17];
    (p[9], p[10], p[16]) = (huge, 76, huge);
    let m = read(&f.call(84, &p).finish()).expect("a picture");
    assert!((1..=4).contains(&m.marks.len()), "{:?}", m.marks);
    /* A bitmap of four thousand million pixels. */
    let dib = bitmap::file(65_536, 65_536, 24, 0, &[], &[0; 16]);
    let file = Emf::new(9, 9).bitmap(&dib, (9, 9), [0, 0, 9, 9], COPY);
    assert!(read(&file.finish()).is_none());
}

#[test]
fn one_picture_paints_a_bounded_number_of_marks() {
    let mut f = Emf::new(100, 100);
    for i in 0..MAX_MARKS as i32 + 100 {
        f = f.call(43, &[0, 0, i % 90 + 1, 10]);
    }
    let m = read(&f.finish()).expect("a picture");
    assert_eq!(m.marks.len(), MAX_MARKS);
    let mut f = Wmf::new(100, 100);
    for _ in 0..MAX_WORDS + 100 {
        f = f.text(b"a", 4, 4);
    }
    assert_eq!(read(&f.finish()).expect("a picture").marks.len(), MAX_WORDS);
    /* What is put aside, too: this ends, that is all. */
    let mut f = Wmf::new(100, 100);
    for _ in 0..100_000 {
        f = f.call(0x001E, &[]);
    }
    read(&f.call(0x041B, &[9, 9, 0, 0]).finish()).expect("a picture");
}

/// The memo answers for the bytes, not for the place they stand in.
#[test]
fn a_file_is_played_once() {
    let [emf, wmf] = rich_files();
    let first = played(&emf).expect("a picture");
    assert!(Arc::ptr_eq(&first, &played(&emf).expect("a picture")));
    assert_ne!(first.key, played(&wmf).expect("a picture").key);
    assert_eq!(played(&emf.clone()).expect("a picture").key, first.key);
    assert!(played(b"nothing").is_none());

    let mut media = HashMap::new();
    let key = bitmap_key("word/media/image1.emf", 1);
    assert_eq!(bitmap_file(&media, &key), None);
    let blob = ImageBlob {
        content_type: "image/x-emf".to_string(),
        data: emf.clone().into(),
    };
    media.insert("word/media/image1.emf".to_string(), blob);
    assert_eq!(bitmap_file(&media, &key), first.bitmap(&emf, 1));
    assert!(bitmap_file(&media, &key).is_some());
    assert_eq!(bitmap_file(&media, "word/media/image1.emf"), None);
    assert_eq!(bitmap_file(&media, "word/media/image1.emf#99"), None);
}

/// Issue #1408 — the letters of all lines together have a bound, not only
/// those of each line.
#[test]
fn a_picture_shows_a_limited_number_of_letters() {
    let line = [b'a'; 4_000];
    let lines = (0..100).fold(Wmf::new(1_000, 1_000), |file, _| file.text(&line, 10, 10));
    let m = read(&lines.finish()).expect("a picture");
    let words = words(&m);
    let letters = words.iter().map(|w| w.text.chars().count());
    assert_eq!(letters.sum::<usize>(), MAX_LETTERS);
}
