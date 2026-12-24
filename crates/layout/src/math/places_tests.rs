//! Issue #898 — where a caret stands in a set formula, and what a click means.

use super::MathBox;
use super::places::MathPlace;
use super::tests::{PX, set_in, stacks};
use engine::math::MathFormula;
use engine::math_edit::{MathEditor, MathPos, MathSelection};
use format_docx::test_fixtures::formulas as omml;

fn all() -> Vec<String> {
    let run = omml::run;
    let mut all: Vec<String> = [
        run("a=b+1,000"),
        run("sin") + &omml::upright("log") + &omml::words("if so") + &run("x̂"),
        omml::fraction("bar", &run("a"), &run("bcd")),
        omml::fraction("skw", &run("a"), &run("b")),
        omml::sub_sup(&run("x"), &run("i"), &run("2")),
        omml::pre_sub_sup(&run("1"), &run("2"), &run("X")),
        omml::root(&run("3"), &omml::fraction("bar", &run("1"), &run("2"))),
        omml::nary('∑', "undOvr", &run("i=1"), &run("n"), &run("i")),
        omml::delimited("(", ")", &[run("a"), run("b")]),
        omml::matrix(&[&["a", "b"], &["c", "d"]]),
        omml::equations("", &[run("x&=1&,y"), run("&=2")]),
        omml::function(&omml::upright("sin"), &run("x")),
        omml::limit_below(&omml::upright("lim"), &run("n→∞")),
        omml::accent('\u{0303}', &run("x")),
        omml::fraction("bar", "", ""),
        omml::sup("", ""),
        omml::matrix(&[&["", ""], &["", ""]]),
    ]
    .iter()
    .map(|c| omml::inline(&(run("p") + c + &run("q"))))
    .collect();
    all.extend(omml::formula_paragraphs().iter().map(|p| p.1.clone()));
    all
}

fn places(formula: &MathFormula) -> Vec<MathPos> {
    let mut editor = MathEditor::open(formula, &MathSelection::default());
    let mut all = vec![editor.selection().caret.clone()];
    while editor.step(true, false, false) {
        all.push(editor.selection().caret.clone());
    }
    all
}

fn place(set: &MathBox, formula: &MathFormula, at: &MathPos) -> MathPlace {
    let node = formula.row_node(&at.path).expect("a row");
    assert_eq!(formula.row_path(node).as_ref(), Some(&at.path));
    set.place(node, at.at).expect("a place")
}

#[test]
fn every_place_of_every_formula_can_be_clicked() {
    for xml in all() {
        for fonts in stacks() {
            let formula = format_docx::read_formula(xml.as_bytes());
            let set = set_in(fonts, &xml, 1000.0);
            for at in places(&formula) {
                let here = place(&set, &formula, &at);
                assert!(
                    here.x >= -0.01 && here.x <= set.width + 0.1 * PX,
                    "{xml} {at:?}: {here:?}"
                );
                /* A click where a caret stands means that place, or another
                one at the same spot (in front of a script and behind its
                base). */
                let (node, item) = set
                    .place_at(&formula, here.x, here.y - 0.2 * PX * 0.7)
                    .expect("a place");
                let hit = set.place(node, item).unwrap();
                assert!(
                    (hit.x - here.x).abs() < 0.35 * PX,
                    "{xml} {at:?}: {here:?} {hit:?}"
                );
            }
        }
    }
}

#[test]
fn no_caret_is_higher_than_the_frame() {
    let lone = ["-", "_", "."].map(|c| omml::inline(&omml::run(c)));
    for xml in all().into_iter().chain(lone) {
        for fonts in stacks() {
            let formula = format_docx::read_formula(xml.as_bytes());
            let set = set_in(fonts, &xml, 1000.0);
            let (above, below) = set.frame();
            for at in places(&formula) {
                let here = place(&set, &formula, &at);
                let fits = here.ascent - here.y <= above && here.descent + here.y <= below;
                assert!(fits, "{here:?} in {above} + {below}: {xml}");
            }
        }
    }
}

#[test]
fn the_caret_goes_forward_with_the_characters() {
    let xml = omml::inline(&omml::run("a=b"));
    for fonts in stacks() {
        let formula = format_docx::read_formula(xml.as_bytes());
        let set = set_in(fonts, &xml, 1000.0);
        let x: Vec<f32> = places(&formula)
            .iter()
            .map(|at| place(&set, &formula, at).x)
            .collect();
        assert_eq!(x.len(), 4);
        assert_eq!(x[0], 0.0);
        assert!(x.windows(2).all(|w| w[0] < w[1]), "{x:?}");
        assert!((x[3] - set.width).abs() < 0.01);
    }
}

#[test]
fn a_click_goes_into_the_nearest_argument() {
    let run = omml::run;
    let xml = omml::inline(&(run("p") + &omml::fraction("bar", &run("a"), &run("bcd"))));
    for fonts in stacks() {
        let formula = format_docx::read_formula(xml.as_bytes());
        let set = set_in(fonts, &xml, 1000.0);
        let numerator = formula.row_node(&[0, 1, 0]).unwrap();
        let denominator = formula.row_node(&[0, 1, 1]).unwrap();
        let above = set.place(numerator, 0).unwrap();
        let below = set.place(denominator, 1).unwrap();
        assert!(above.y < below.y);
        /* Beside the short numerator, over the long denominator. */
        let at = set.place_at(&formula, below.x, above.y);
        assert_eq!(at, Some((numerator, 0)));
        let at = set.place_at(&formula, below.x + 1.0, below.y);
        assert_eq!(at, Some((denominator, 1)));
        assert_eq!(set.nearest_in(denominator, above.x, below.y), Some(1));
        /* In front of the formula and behind it. */
        let line = formula.row_node(&[0]).unwrap();
        assert_eq!(set.place_at(&formula, -50.0, 0.0), Some((line, 0)));
        assert_eq!(
            set.place_at(&formula, set.width + 50.0, 0.0),
            Some((line, 2))
        );
    }
}

#[test]
fn a_selected_part_covers_its_characters() {
    let xml = omml::inline(&omml::run("a=b"));
    for fonts in stacks() {
        let formula = format_docx::read_formula(xml.as_bytes());
        let set = set_in(fonts, &xml, 1000.0);
        let line = formula.row_node(&[0]).unwrap();
        let [[left, top, width, height]] = set.covered(line, 0..3)[..] else {
            panic!("one stretch");
        };
        assert_eq!(left, 0.0);
        assert!((width - set.width).abs() < 0.01);
        assert!(top < 0.0 && top + height > 0.0);
        let part = set.covered(line, 1..2);
        assert!(part[0][0] > 0.0 && part[0][2] < width);
        assert!(set.covered(line, 1..1).is_empty());
    }
}

/// An argument nobody wrote shows a box, as wide as a letter, and the caret
/// stands in it.
#[test]
fn an_empty_argument_shows_where_to_type() {
    let xml = omml::inline(&omml::fraction("bar", "", &omml::run("b")));
    for fonts in stacks() {
        let formula = format_docx::read_formula(xml.as_bytes());
        let set = set_in(fonts, &xml, 1000.0);
        let numerator = formula.row_node(&[0, 0, 0]).unwrap();
        let caret = set.place(numerator, 0).unwrap();
        let dashes: Vec<_> = set.rules.iter().filter(|r| r.y < caret.y).collect();
        assert_eq!(dashes.len(), 16);
        let left = dashes.iter().map(|r| r.x).fold(f32::MAX, f32::min);
        let right = dashes.iter().map(|r| r.x + r.width).fold(0.0, f32::max);
        assert!(left < caret.x && caret.x < right);
    }
}
