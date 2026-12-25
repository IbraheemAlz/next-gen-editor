//! Issue #900: letters slanted by us are as smooth as upright ones and have as
//! much ink.

use super::*;

/// Where the ink of each row lies, and how much of it there is.
fn rows(g: &RasterizedGlyph) -> Vec<(f64, f64)> {
    let row = |row: &[u8]| {
        let ink: f64 = row.iter().map(|&a| f64::from(a)).sum();
        let at = row
            .iter()
            .enumerate()
            .map(|(x, &a)| x as f64 * f64::from(a));
        (at.sum::<f64>() / ink + f64::from(g.left), ink)
    };
    g.alpha.chunks(g.width as usize).map(row).collect()
}

#[test]
fn a_slanted_stem_is_no_staircase() {
    /* A stem two pixels wide with a grey one beside it, that goes below the
    baseline. */
    let (w, h, top) = (3u32, 40u32, 28);
    let stem = RasterizedGlyph {
        width: w,
        height: h,
        left: 4,
        top,
        alpha: [255, 255, 90].repeat(h as usize),
    };
    let leaning = slant(&stem);
    assert_eq!((leaning.height, leaning.top), (h, top));
    let (before, after) = (rows(&stem), rows(&leaning));
    for (y, (upright, slanted)) in before.iter().zip(&after).enumerate() {
        let want = (f64::from(top) - y as f64 - 0.5) * f64::from(SHEAR);
        let got = slanted.0 - upright.0;
        assert!((got - want).abs() < 0.01, "row {y}: {got}, {want}");
        assert!((slanted.1 - upright.1).abs() <= 2.0, "row {y}: its ink");
    }
    /* Neighbouring rows part by the same bit everywhere. */
    for pair in after.windows(2) {
        assert!((pair[0].0 - pair[1].0 - f64::from(SHEAR)).abs() < 0.02);
    }
}
