use super::*;
use crate::PatternBudget;
use crate::vector::PathSeg;

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

fn shade(set: LineSet, thin: bool) -> Shade {
    let (ink, paper) = (BLACK, WHITE);
    let lines = ShadeLines {
        set,
        thin,
        ink,
        paper,
    };
    Shade {
        rgba: [128, 128, 128, 255],
        lines: Some(lines),
    }
}

/// The shapes of `fill`, each as its corners.
fn shapes(fill: &ShadeFill) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    for seg in fill.lines.as_ref().expect("lines").path.segs() {
        match seg {
            PathSeg::MoveTo(p) => out.push(vec![[p.x, p.y]]),
            PathSeg::LineTo(p) => out.last_mut().unwrap().push([p.x, p.y]),
            PathSeg::Close => {}
            curve => panic!("{curve:?}"),
        }
    }
    out
}

/// From where to where the shapes of `fill` reach along one axis.
fn reach(fill: &ShadeFill, axis: usize) -> Vec<(f32, f32)> {
    let one = |s: &Vec<[f32; 2]>| {
        s.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
            (lo.min(p[axis]), hi.max(p[axis]))
        })
    };
    shapes(fill).iter().map(one).collect()
}

fn area_of(shape: &[[f32; 2]]) -> f32 {
    let next = |i: usize| shape[(i + 1) % shape.len()];
    let cross = |i: usize| shape[i][0] * next(i)[1] - next(i)[0] * shape[i][1];
    (0..shape.len()).map(cross).sum::<f32>() / 2.0
}

#[test]
fn stripes_stand_on_the_page_and_end_at_the_area() {
    let fill = shade_fill(
        [10.0, 7.0, 40.0, 20.0],
        shade(LineSet::Horizontal, false),
        BorderUnits::PDF,
    );
    assert_eq!(fill.rgba, WHITE, "the paper lies under the lines");
    /* Every 3 pt from the top of the page, 1.5 pt high. */
    assert_eq!(
        reach(&fill, 1),
        [
            (7.0, 7.5),
            (9.0, 10.5),
            (12.0, 13.5),
            (15.0, 16.5),
            (18.0, 19.5)
        ]
    );
    assert_eq!(reach(&fill, 0), [(10.0, 40.0); 5]);
}

#[test]
fn every_set_covers_its_share() {
    let area = [0.0, 0.0, 60.0, 60.0];
    for (set, thin, share) in [
        (LineSet::Horizontal, false, 0.5),
        (LineSet::Vertical, true, 0.25),
        (LineSet::Rising, false, 0.5),
        (LineSet::Falling, true, 0.25),
    ] {
        let fill = shade_fill(area, shade(set, thin), BorderUnits::PDF);
        let ink: f32 = shapes(&fill).iter().map(|s| area_of(s)).sum();
        assert!((ink / 3600.0 - share).abs() < 0.01, "{set:?}: {ink}");
        let inside = |v: f32| (-0.01..=60.01).contains(&v);
        assert!(shapes(&fill).iter().flatten().flatten().all(|v| inside(*v)));
    }
    /* Both sets of a cross turn the same way round: where they meet, the ink
    is ink once. */
    let fill = shade_fill(area, shade(LineSet::DiagonalCross, false), BorderUnits::PDF);
    assert!(shapes(&fill).iter().all(|s| area_of(s) > 0.0));
}

#[test]
fn a_rising_line_goes_up_to_the_right() {
    let area = [0.0, 0.0, 30.0, 30.0];
    let fill = shade_fill(area, shade(LineSet::Rising, true), BorderUnits::PDF);
    for s in shapes(&fill) {
        /* On x + y = constant: right means up. */
        let (min, max) = s.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
            (lo.min(p[0] + p[1]), hi.max(p[0] + p[1]))
        });
        assert!(max - min <= 0.76, "{s:?}");
    }
}

#[test]
fn on_a_screen_the_lines_are_whole_pixels_or_one_colour() {
    /* 100 %: a line of 2 px, every 4. */
    let at = |scale: f32| {
        shade_fill(
            [0.0, 0.0, 40.0, 40.0],
            shade(LineSet::Horizontal, false),
            BorderUnits::screen(scale),
        )
    };
    let fill = at(4.0 / 3.0);
    assert_eq!(reach(&fill, 1)[..2], [(0.0, 2.0), (4.0, 6.0)]);
    /* 50 %: nobody can tell them apart. */
    let fill = at(2.0 / 3.0);
    assert_eq!((fill.rgba, fill.lines), ([128, 128, 128, 255], None));
}

#[test]
fn a_giant_area_takes_the_even_colour() {
    let cross = shade(LineSet::DiagonalCross, false);
    for area in [
        [0.0, 0.0, 1.0e9, 20.0],
        [0.0, 0.0, f64::INFINITY, 20.0],
        [0.0, f64::NAN, 10.0, 20.0],
        [10.0, 10.0, 10.0, 20.0],
    ] {
        assert_eq!(
            shade_fill(area, cross, BorderUnits::PDF).lines,
            None,
            "{area:?}"
        );
    }
    /* And so do areas past what a page may cut into pieces. */
    let budget = PatternBudget::page();
    let units = BorderUnits::PDF.within(&budget);
    let cell = [0.0, 0.0, 5000.0, 500.0];
    let lines = |_: usize| shade_fill(cell, cross, units).lines.is_some();
    assert!(lines(0));
    assert!((0..200).any(|i| !lines(i)) && budget.ran_out());
}
