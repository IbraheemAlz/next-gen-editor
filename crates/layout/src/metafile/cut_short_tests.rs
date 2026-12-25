//! Issue #1408 — a picture of which only a part is kept says so
//! ([`Metafile::cut_short`]): the page looks complete, and is not.

use super::*;

fn is_cut_short(file: &[u8]) -> bool {
    read(file).expect("a picture").cut_short
}

fn rect(file: Emf, right: i32) -> Emf {
    file.call(43, &[0, 0, right, 10])
}

#[test]
fn a_picture_that_shows_whole_says_nothing() {
    for file in rich_files() {
        assert!(!is_cut_short(&file));
    }
    let lines = |n: usize| {
        let file = Wmf::new(100, 100);
        (0..n).fold(file, |f, _| f.text(b"a", 4, 4)).finish()
    };
    assert!(!is_cut_short(&lines(MAX_WORDS)), "as many as are kept");
    assert!(is_cut_short(&lines(MAX_WORDS + 1)));
}

#[test]
fn every_limit_says_so() {
    let marks = (0..=MAX_MARKS as i32).fold(Emf::new(100, 100), |f, i| rect(f, i % 90 + 1));
    assert!(is_cut_short(&marks.finish()), "marks");

    let page = || Wmf::new(1_000, 1_000);
    let long = page().text(&[b'a'; 5_000], 10, 10);
    assert!(is_cut_short(&long.finish()), "the letters of a line");
    let lines = (0..51).fold(page(), |f, _| f.text(&[b'a'; 4_000], 10, 10));
    assert!(is_cut_short(&lines.finish()), "the letters of all lines");

    /* A page scanned with 300 points an inch: 1 bit a point, 1 MB. */
    let bits = vec![0; 2_480usize.div_ceil(32) * 4 * 3_508];
    let scan = bitmap::file(2_480, 3_508, 1, 0, &[RED, BLUE], &bits);
    let frame = |f: Emf| rect(f, 9).bitmap(&scan, (2_480, 3_508), [0, 0, 100, 100], COPY);
    let m = read(&frame(Emf::new(100, 100)).finish()).expect("its frame");
    assert!(
        m.cut_short && placed(&m).is_empty(),
        "the points of a bitmap"
    );

    let dot = bitmap::file(1, 1, 24, 0, &[], &[0; 4]);
    let dots = (0..=MAX_BITMAPS).fold(Emf::new(100, 100), |f, _| {
        f.bitmap(&dot, (1, 1), [0, 0, 9, 9], COPY)
    });
    assert!(is_cut_short(&dots.finish()), "bitmaps");

    let corners: Vec<(i16, i16)> = (0..16_000).map(|i| (i % 90, i % 70)).collect();
    let curves = (0..30).fold(Emf::new(100, 100), |f, _| f.points(87, &corners));
    assert!(is_cut_short(&curves.finish()), "corners");
}
