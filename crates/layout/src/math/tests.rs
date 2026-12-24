//! Issue #858 — where the parts of a formula stand. Every test runs in the
//! shipped math face and in a face without a `MATH` table: a formula is set
//! before the math face has loaded, too.

use super::*;
use format_docx::test_fixtures::formulas as omml;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use text_pipeline::LoadedFont;

const PX: f32 = 100.0;

fn face(id: &str, bytes: &[u8]) -> (String, Arc<LoadedFont>) {
    let font = LoadedFont::parse(id.to_owned(), bytes.to_vec()).expect("font");
    (id.to_owned(), Arc::new(font))
}

fn stacks() -> &'static [FontStack; 2] {
    static STACKS: OnceLock<[FontStack; 2]> = OnceLock::new();
    STACKS.get_or_init(|| {
        let text = HashMap::from([
            face(
                "liberation",
                include_bytes!("../../../../ts/public/fonts/LiberationSans-Regular.ttf"),
            ),
            face(
                "naskh",
                include_bytes!("../../../../ts/public/fonts/NotoNaskhArabic-Regular.ttf"),
            ),
        ]);
        let mut math = text.clone();
        math.extend([face(
            "math",
            include_bytes!("../../../../ts/public/fonts/DejaVuMathTeXGyre.ttf"),
        )]);
        [math, text].map(|faces| FontStack::from_faces(faces, "liberation"))
    })
}

fn set_in(fonts: &FontStack, xml: &str, width: f32) -> MathBox {
    let formula = format_docx::read_formula(xml.as_bytes());
    let base = MathBase {
        px_size: PX,
        color: [0, 0, 0, 255],
        family: None,
        family_cs: None,
        scale: 1.0,
        width,
    };
    layout_formula(&formula, fonts, &base)
}

/// The formula in both font stacks.
fn each(content: &str, check: impl Fn(&MathBox)) {
    for fonts in stacks() {
        check(&set_in(fonts, &omml::inline(content), 1000.0));
    }
}

fn each_display(jc: &str, content: &str, check: impl Fn(&MathBox)) {
    for fonts in stacks() {
        check(&set_in(fonts, &omml::display(jc, content), 1000.0));
    }
}

/// Every glyph that stands for `c`: position and size.
fn all(b: &MathBox, c: char) -> Vec<(f32, f32, f32)> {
    let is = |g: &MathGlyph| {
        g.ch.is_some_and(|ch| {
            ch == c || engine::math_letters::styled_letter(Default::default(), false, true, c) == ch
        })
    };
    b.runs
        .iter()
        .flat_map(|r| {
            r.glyphs
                .iter()
                .filter(|g| is(g))
                .map(|g| (g.x, g.y, r.px_size))
        })
        .collect()
}

fn one(b: &MathBox, c: char) -> (f32, f32, f32) {
    let found = all(b, c);
    assert_eq!(found.len(), 1, "{c} in {b:?}");
    found[0]
}

#[test]
fn a_row_stands_on_its_baseline_and_operators_have_room() {
    each(&omml::run("a=b+c"), |b| {
        let at: Vec<_> = "a=b+c"
            .chars()
            .map(|c| one(b, if c == '+' { '+' } else { c }))
            .collect();
        assert!(at.windows(2).all(|w| w[0].0 < w[1].0), "{at:?}");
        assert!(at.iter().all(|g| g.1 == 0.0 && g.2 == PX));
        assert!(b.width > at[4].0 && b.ascent > 0.4 * PX && b.descent < 0.4 * PX);
    });
    /* A sign has none: "-b" is narrower than "a-b" without its "a". */
    let gap = |text: &str| {
        let b = set_in(&stacks()[0], &omml::inline(&omml::run(text)), 0.0);
        one(&b, 'b').0 - one(&b, '−').0
    };
    assert!(gap("-b") < gap("a-b") - 0.2 * PX);
}

#[test]
fn a_fraction_stands_on_the_axis() {
    let content = omml::fraction("bar", &omml::run("n"), &omml::run("dd"));
    let check = |b: &MathBox, script: bool| {
        let (n, d, rule) = (one(b, 'n'), all(b, 'd'), b.rules[0]);
        let middle = rule.y + rule.height / 2.0;
        assert!(
            middle < -0.15 * PX && middle > -0.35 * PX,
            "the axis: {rule:?}"
        );
        assert!(n.1 < rule.y, "the numerator stands above the rule");
        assert!(d[0].1 > rule.y + rule.height + 0.2 * PX);
        assert_eq!(n.2 < PX, script);
        assert!(rule.x <= d[0].0 && rule.x + rule.width >= d[1].0);
        let centre = rule.x + rule.width / 2.0;
        assert!((n.0 - centre).abs() < 0.5 * PX && n.0 < centre, "centred");
    };
    each(&content, |b| check(b, true));
    each_display("", &content, |b| check(b, false));
}

#[test]
fn scripts_are_smaller_and_stand_beside_their_base() {
    let content = omml::sub_sup(&omml::run("x"), &omml::run("i"), &omml::run("2"));
    each(&content, |b| {
        let (x, i, two) = (one(b, 'x'), one(b, 'i'), one(b, '2'));
        assert!(two.1 < -0.2 * PX && i.1 > 0.1 * PX, "{two:?} {i:?}");
        assert!(two.2 < 0.85 * PX && i.2 == two.2);
        assert!(two.0 > x.0 + 0.3 * PX && i.0 > x.0 + 0.3 * PX);
    });
    let nested = omml::sup(
        &omml::run("e"),
        &omml::sup(&omml::run("x"), &omml::run("2")),
    );
    each(&nested, |b| {
        let (x, two) = (one(b, 'x'), one(b, '2'));
        assert!(two.1 < x.1 && two.2 < x.2 && x.2 < PX);
    });
    let before = omml::pre_sub_sup(&omml::run("2"), &omml::run("4"), &omml::run("C"));
    each(&before, |b| {
        let (c, two, four) = (one(b, 'C'), one(b, '2'), one(b, '4'));
        assert!(two.0 < c.0 && four.0 < c.0 && four.1 < 0.0 && two.1 > 0.0);
    });
}

#[test]
fn a_radical_covers_its_content() {
    let content = omml::root(
        &omml::run("3"),
        &omml::fraction("bar", &omml::run("a"), &omml::run("b")),
    );
    each_display("", &content, |b| {
        let (sign, a) = (one(b, '√'), one(b, 'a'));
        let top = b
            .rules
            .iter()
            .min_by(|x, y| x.y.total_cmp(&y.y))
            .expect("the rule over the content");
        assert!(top.y < a.1 - 0.4 * PX, "{top:?} over {a:?}");
        assert!(
            top.x > sign.0 && top.x + top.width >= b.width - b.slack / 2.0 - 1.0,
            "{sign:?} {top:?} {} {}",
            b.width,
            b.slack
        );
        let three = one(b, '3');
        assert!(three.0 < top.x && three.1 < 0.0 && three.2 < 0.7 * PX);
    });
}

#[test]
fn limits_stand_above_and_below_in_a_display_formula_only() {
    let sum = |place: &str| {
        omml::nary(
            '∑',
            place,
            &omml::run("k"),
            &omml::run("n"),
            &omml::run("x"),
        )
    };
    each_display("", &sum("undOvr"), |b| {
        let (s, k, n, x) = (one(b, '∑'), one(b, 'k'), one(b, 'n'), one(b, 'x'));
        assert!(k.0 < x.0 && n.0 < x.0 && k.1 > 0.3 * PX && n.1 < -0.7 * PX);
        assert!((k.0 - n.0).abs() < 0.3 * PX && n.0 > s.0 - 0.2 * PX);
    });
    each(&sum("undOvr"), |b| {
        let (s, k, n) = (one(b, '∑'), one(b, 'k'), one(b, 'n'));
        assert!(k.0 > s.0 + 0.5 * PX && n.0 > s.0 + 0.5 * PX, "beside it");
    });
    /* A limit of a function is below it in both. */
    let lim = omml::limit_below(&omml::upright("lim"), &omml::run("n"));
    each(&lim, |b| {
        let (l, n) = (one(b, 'l'), one(b, 'n'));
        assert!(n.1 > 0.3 * PX && n.0 > l.0 && n.0 < b.width);
    });
}

#[test]
fn brackets_grow_with_their_content() {
    let tall = omml::fraction("bar", &omml::run("a"), &omml::run("b"));
    let around = |content: &str| omml::delimited("(", ")", &[content.to_owned()]);
    for fonts in stacks() {
        let set = |c: &str| set_in(fonts, &omml::display("", c), 0.0);
        let (small, large) = (set(&around(&omml::run("a"))), set(&around(&tall)));
        assert!(large.ascent > 1.2 * small.ascent && large.descent > small.descent);
        let inside = set(&tall);
        assert!(large.ascent + large.descent >= 0.85 * (inside.ascent + inside.descent));
    }
    /* The right side of a case distinction is open. */
    let open = omml::delimited("{", "", &[omml::run("x")]);
    each(&open, |b| assert_eq!(all(b, '}').len(), 0));
}

#[test]
fn a_matrix_keeps_its_columns() {
    let m = omml::matrix(&[&["a", "bbbb"], &["cccc", "d"]]);
    each(&m, |b| {
        let (a, d) = (one(b, 'a'), one(b, 'd'));
        let (bs, cs) = (all(b, 'b'), all(b, 'c'));
        assert!(a.1 < 0.0 && d.1 > 0.0 && a.1 == bs[0].1 && d.1 == cs[0].1);
        assert!(cs[0].0 < a.0 && a.0 < cs[3].0, "centred in its column");
        assert!(bs[0].0 > cs[3].0 + PX, "a column gap of an em");
    });
}

#[test]
fn rows_align_at_their_marks() {
    let rows = [omml::run("a&=b"), omml::run("aaa&=c")];
    each(&omml::equations("", &rows), |b| {
        let signs = all(b, '=');
        assert!((signs[0].0 - signs[1].0).abs() < 0.01 && signs[0].1 < signs[1].1);
        assert!(all(b, '&').is_empty());
    });
    let numbered = omml::equations("<m:maxDist m:val=\"1\"/>", &[omml::run("E#(1)")]);
    each_display("", &numbered, |b| {
        assert_eq!(b.width, 1000.0);
        let (e, close) = (one(b, 'E'), one(b, ')'));
        assert!(
            e.0 > 400.0 && e.0 < 500.0 && close.0 > 940.0,
            "{e:?} {close:?}"
        );
    });
}

#[test]
fn a_display_formula_takes_its_line() {
    let x = omml::run("x");
    let at = |jc: &str| {
        let b = set_in(&stacks()[0], &omml::display(jc, &x), 1000.0);
        assert_eq!(b.width, 1000.0);
        one(&b, 'x').0
    };
    assert_eq!(at("left"), 0.0);
    assert!(at("") > 400.0 && at("") < 500.0 && at("center") == at(""));
    assert!(at("right") > 900.0);
    let inline = set_in(&stacks()[0], &omml::inline(&x), 1000.0);
    assert!(inline.width < PX && inline.slack == 0.0);
}

/// Arabic letters join, right to left, in a face that has them.
#[test]
fn arabic_is_shaped() {
    for fonts in stacks() {
        let b = set_in(fonts, &omml::inline(&omml::run("سطح=x")), 0.0);
        let arabic: Vec<_> = b.runs.iter().filter(|r| r.font == "naskh").collect();
        assert_eq!(arabic.len(), 1);
        let glyphs = &arabic[0].glyphs;
        assert_eq!(glyphs[0].ch, Some('ح'), "the last letter stands leftmost");
        let font = fonts.face("naskh").expect("face");
        assert_ne!(Some(glyphs[0].id), font.glyph_id('ح'), "in its joined form");
        assert!(one(&b, '=').0 > glyphs[2].x);
    }
}

/// Every element of the fixture is drawn, whichever face is there, and stays
/// inside its box.
#[test]
fn every_element_is_drawn_inside_its_box() {
    for fonts in stacks() {
        for (_, formula, _, says) in omml::formula_paragraphs() {
            let b = set_in(fonts, &formula, 3000.0);
            assert_eq!(b.text, says);
            assert!(b.width > 0.0 && b.ascent > 0.0, "{says}");
            let glyphs = b.runs.iter().flat_map(|r| &r.glyphs);
            for g in glyphs.clone() {
                assert!(
                    g.x > -0.3 * PX && g.x <= b.width + 0.1 * PX,
                    "{says}: {g:?}"
                );
                assert!(
                    g.y >= -b.ascent && g.y <= b.descent + 8.0 * PX,
                    "{says}: {g:?}"
                );
            }
            let missing = glyphs.filter(|g| g.ch == Some('□')).count();
            let math = fonts.math_face().is_some();
            assert!(missing == 0 || !math, "{says}");
        }
    }
}

/// Brackets around something far too tall are put together from dozens of
/// parts each; a small file must not become millions of glyphs.
#[test]
fn grown_brackets_do_not_multiply_without_end() {
    let tall = r#"<m:r><w:rPr><w:sz w:val="3276"/></w:rPr><m:t>x</m:t></m:r>"#;
    let one = omml::delimited("(", ")", &[tall.to_string()]);
    let glyphs = |b: &MathBox| b.runs.iter().map(|r| r.glyphs.len()).sum::<usize>();
    let set = |n: usize| set_in(&stacks()[0], &omml::display("", &one.repeat(n)), 1000.0);
    let (few, many) = (set(1), set(5_000));
    assert!(glyphs(&few) > 60, "built from parts: {}", glyphs(&few));
    assert!(glyphs(&many) < 32_000, "{}", glyphs(&many));
    assert!(many.width > 5_000.0 * PX);
}

/// A hostile formula: 200 levels, ten thousand objects in a row, a pile of
/// accents on one letter.
#[test]
fn a_huge_formula_is_set_quickly_on_a_small_stack() {
    let mut deep = omml::run("x");
    for i in 0..200 {
        deep = match i % 4 {
            0 => omml::root("", &deep),
            1 => omml::fraction("bar", &omml::run("1"), &deep),
            2 => omml::delimited("(", ")", &[deep]),
            _ => omml::sup(&deep, &omml::run("2")),
        };
    }
    let wide = omml::sub_sup(&omml::run("x"), &omml::run("i"), &omml::run("2")).repeat(10_000);
    let accents = omml::run(&format!("x{}", "\u{301}".repeat(30_000)));
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || {
            for content in [&deep, &wide, &accents] {
                let b = set_in(&stacks()[0], &omml::display("", content), 1000.0);
                assert!(b.width.is_finite() && b.ascent.is_finite());
                assert!(!b.runs.is_empty());
            }
        })
        .expect("thread")
        .join()
        .expect("no overflow");
    assert!(started.elapsed().as_secs() < 30);
}
