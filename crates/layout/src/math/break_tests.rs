//! Issue #899 — a formula that is wider than its column goes over several
//! lines, and a caret finds its way in them.

use super::tests::{PX, one, set_in, stacks};
use super::{MathBox, MathGlyph};
use format_docx::test_fixtures::formulas as omml;

const SUM: &str = "y=a+b+c+d+e+f+g+h";

/// The characters of `set`, a string for every baseline from the top down.
/// Math letters read as the letters they are.
fn lines(set: &MathBox) -> Vec<(f32, String)> {
    let mut glyphs: Vec<MathGlyph> = set.runs.iter().flat_map(|r| r.glyphs.clone()).collect();
    glyphs.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut out: Vec<(f32, String)> = Vec::new();
    for g in glyphs {
        let plain = |c: char| {
            let italic = |l: &char| {
                engine::math_letters::styled_letter(Default::default(), false, true, *l) == c
            };
            ('a'..='z').find(italic).unwrap_or(c)
        };
        let Some(c) = g.ch.map(plain) else { continue };
        match out.last_mut().filter(|l| l.0 == g.y) {
            Some(line) => line.1.push(c),
            None => out.push((g.y, c.to_string())),
        }
    }
    out
}

fn texts(set: &MathBox) -> Vec<String> {
    lines(set).into_iter().map(|l| l.1).collect()
}

#[test]
fn a_formula_too_wide_for_its_column_breaks_in_front_of_operators() {
    for fonts in stacks() {
        for xml in [
            omml::inline(&omml::run(SUM)),
            omml::display("", &omml::run(SUM)),
        ] {
            let whole = set_in(fonts, &xml, 5000.0);
            assert_eq!(texts(&whole), [SUM]);
            /* As wide as the column: it stays on its line. */
            assert_eq!(set_in(fonts, &xml, whole.width), whole);
            /* A width nobody knows breaks nothing. */
            assert_eq!(set_in(fonts, &xml, 0.0), whole);

            let set = set_in(fonts, &xml, 0.6 * whole.width);
            let broken = lines(&set);
            assert_eq!(broken.len(), 2, "{broken:?}");
            assert_eq!(broken[0].0, 0.0);
            assert!(broken[1].0 > 0.8 * PX, "one under the other: {broken:?}");
            assert_eq!(texts(&set).concat(), SUM);
            assert!(broken[1].1.starts_with('+'), "{broken:?}");
            assert!(set.width <= 0.6 * whole.width + 0.01);
            assert!(set.descent > whole.descent + 0.8 * PX);
        }
    }
}

/// An inch in a formula of its own line, and never most of a narrow column.
#[test]
fn the_further_lines_of_a_display_formula_stand_in() {
    let start = |set: &MathBox| {
        let below = set
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .filter(|g| g.y > 0.0);
        below.map(|g| g.x).fold(f32::MAX, f32::min)
    };
    for fonts in stacks() {
        let [inline, display] = [
            omml::inline(&omml::run(SUM)),
            omml::display("left", &omml::run(SUM)),
        ];
        assert_eq!(start(&set_in(fonts, &inline, 600.0)), 0.0);
        assert_eq!(start(&set_in(fonts, &display, 600.0)), 72.0);
        assert_eq!(start(&set_in(fonts, &display, 240.0)), 60.0);
    }
}

#[test]
fn a_line_ends_rather_at_a_relation_than_at_a_sum() {
    for fonts in stacks() {
        let set =
            |text: &str, width: f32| texts(&set_in(fonts, &omml::inline(&omml::run(text)), width));
        let width = |text: &str| set_in(fonts, &omml::inline(&omml::run(text)), 0.0).width;
        assert_eq!(
            set("a+b+c+d=e+f+g", width("a+b+c+d=e+f")),
            ["a+b+c+d", "=e+f+g"]
        );
        /* One that would leave the line nearly empty is no better. */
        assert_eq!(
            set("a=b+c+d+e+f+g", width("a=b+c+d+e+f")),
            ["a=b+c+d+e+f", "+g"]
        );
        /* A sign belongs to what follows it. */
        assert_eq!(set("a+b+c=−d", width("a+b+c=−")), ["a+b+c", "=−d"]);
    }
}

/// Nothing is cut in two that has no operator of its own line: a bracket, a
/// fraction, a word. It stays as wide as it is.
#[test]
fn an_object_never_breaks_inside() {
    let long = omml::run("a+b+c+d+e+f");
    for fonts in stacks() {
        for object in [
            omml::delimited("(", ")", std::slice::from_ref(&long)),
            omml::fraction("bar", &long, &omml::run("2")),
            omml::run("abcdefghijk"),
        ] {
            let alone = omml::inline(&object);
            assert_eq!(set_in(fonts, &alone, 200.0), set_in(fonts, &alone, 0.0));
            /* What stands beside it goes to a line of its own. */
            let more = omml::inline(&(omml::run("x=") + &object + &omml::run("+y")));
            let set = set_in(fonts, &more, 200.0);
            let (x, y) = (one(&set, 'x'), one(&set, 'y'));
            assert!(x.1 < y.1 && y.0 < 200.0, "{:?}", lines(&set));
        }
    }
}

#[test]
fn a_caret_stands_on_every_line_of_a_broken_formula() {
    for fonts in stacks() {
        let xml = omml::inline(&omml::run(SUM));
        let formula = format_docx::read_formula(xml.as_bytes());
        let row = formula.row_node(&[0]).expect("a line");
        let set = set_in(fonts, &xml, 0.6 * set_in(fonts, &xml, 0.0).width);
        let texts = texts(&set);
        assert_eq!(texts.len(), 2, "{texts:?}");
        let first = texts[0].chars().count() as u32;
        let all = SUM.chars().count() as u32;
        let place = |item| set.place(row, item).expect("a place");

        /* In front of the operator the second line begins with, a typed
        character goes to the end of the first. */
        assert!((0..=first).all(|i| place(i).y == 0.0));
        assert!(place(first).x > place(first - 1).x);
        let below = place(first + 1).y;
        assert!((first + 1..=all).all(|i| place(i).y == below) && below > PX * 0.8);
        /* A click finds the line it is on. */
        for item in 0..=all {
            let at = place(item);
            assert_eq!(set.place_at(&formula, at.x, at.y), Some((row, item)));
        }
        assert_eq!(set.place_at(&formula, -5.0, below), Some((row, first + 1)));
        /* Up and down, and no further. */
        let beside = |item, up| set.line_beside(row, item, place(item).x, up);
        assert_eq!(beside(0, false), Some(first + 1));
        assert!(beside(first + 1, true).is_some_and(|i| i < first));
        assert_eq!((beside(1, true), beside(all, false)), (None, None));
        /* What is selected over the break is one stretch on each line. */
        let [upper, lower] = set.covered(row, first - 1..first + 1)[..] else {
            panic!("two stretches");
        };
        assert!(upper[0] > 0.0 && lower[0] == 0.0 && lower[1] > upper[1] + 0.8 * PX);
        assert_eq!(set.covered(row, 0..first).len(), 1);
    }
}
