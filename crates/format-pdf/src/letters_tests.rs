//! Issues #1342 / #1208 / #912: lines, boxes, marks and effects of letters in
//! the file, and that a reader still finds each letter once.

use crate::text_map_tests::{Para, export, page, stack};
use crate::{PdfProfile, test_support};
use engine::{EmphasisMark, LetterEffect, UnderlineStyle};
use layout::{LayoutBlock, PageBox, TextAttrs};

const RED: [u8; 4] = [255, 0, 0, 255];

/// One line of text whose runs have `look`, exported.
fn file(para: Para<'_>, profile: PdfProfile, look: impl Fn(&mut TextAttrs)) -> Vec<u8> {
    let (stack, paras) = (stack(), [para]);
    let mut page: PageBox = page(&stack, &paras);
    let LayoutBlock::Paragraph(p) = &mut page.blocks[0] else {
        unreachable!("one paragraph")
    };
    for run in &mut p.lines[0].runs {
        run.attrs.fx.letters.reach = (18.0, 4.0);
        look(&mut run.attrs);
    }
    export(&page, &stack, &paras, profile)
}

/// The operators of the page, each with its numbers.
fn operators(pdf: &[u8]) -> Vec<(String, Vec<f32>)> {
    let stream = test_support::content_streams(pdf).concat();
    let text = String::from_utf8_lossy(&stream).into_owned();
    let of = |line: &str| {
        let (numbers, op) = line.rsplit_once(' ').unwrap_or(("", line));
        let numbers = numbers.split(' ').filter_map(|n| n.parse().ok()).collect();
        (op.to_string(), numbers)
    };
    text.lines().map(of).collect()
}

fn count(ops: &[(String, Vec<f32>)], name: &str) -> usize {
    ops.iter().filter(|(op, _)| op == name).count()
}

#[test]
fn a_wavy_line_is_one_stroke_of_curves() {
    for para in [Para::ltr("wavy line"), Para::arabic("سطر متموج")] {
        for (kind, waves) in [
            (UnderlineStyle::Wavy, 1),
            (UnderlineStyle::WavyHeavy, 1),
            (UnderlineStyle::WavyDouble, 2),
        ] {
            let text = Para { ..para };
            let ops = operators(&file(text, PdfProfile::Plain, |a| a.underline = kind));
            assert_eq!(count(&ops, "S"), waves, "{kind:?}");
            /* Two half waves are 2 pt long. */
            assert!(count(&ops, "c") >= waves * 10, "{kind:?}");
            /* Each curve begins where the one before it ends: between two
            strokes the pen is put down once. */
            assert_eq!(count(&ops, "m"), waves, "{kind:?}: one path each");
            let wide = ops.iter().rfind(|(op, _)| op == "w").expect("a width");
            let want = if kind == UnderlineStyle::WavyHeavy {
                1.0
            } else {
                0.25
            };
            assert!((wide.1[0] - want).abs() < 1e-3, "{kind:?}: {wide:?}");
        }
    }
}

#[test]
fn a_line_under_letters_has_a_colour_of_its_own() {
    let ops = operators(&file(Para::ltr("one"), PdfProfile::Plain, |a| {
        a.underline = UnderlineStyle::Single;
        a.fx.letters.line_color = Some(RED);
    }));
    let at = ops.iter().position(|(op, _)| op == "re").expect("a line");
    let color = ops[..at].iter().rfind(|(op, _)| op == "rg").expect("rg");
    assert_eq!(color.1, [1.0, 0.0, 0.0]);
    let text = ops.iter().position(|(op, _)| op == "Tj").expect("text");
    let color = ops[..text].iter().rfind(|(op, _)| op == "rg").expect("rg");
    assert_eq!(color.1, [0.0, 0.0, 0.0], "the letters keep theirs");
}

#[test]
fn a_double_strike_a_box_and_marks_are_drawn() {
    let ops = operators(&file(Para::ltr("two"), PdfProfile::A1b, |a| {
        a.fx.letters.double_strike = true;
    }));
    assert_eq!(count(&ops, "re"), 2, "{ops:?}");
    let border = |a: &mut TextAttrs| {
        let line = engine::BorderStroke {
            style: engine::BorderStyle::from_token("single"),
            size_eighth_pt: 8,
            color: Some(RED),
            ..Default::default()
        };
        a.fx.letters.border = layout::TextBorder::of(&line, 1.0);
    };
    let ops = operators(&file(Para::arabic("كتاب"), PdfProfile::A1b, border));
    let red = |(op, n): &(String, Vec<f32>)| (op == "rg" || op == "RG") && n[..] == [1.0, 0.0, 0.0];
    assert!(ops.iter().any(red), "the box is red: {ops:?}");
    let bare = operators(&file(Para::arabic("كتاب"), PdfProfile::A1b, |_| {}));
    assert!(!bare.iter().any(red));
    for (mark, shape) in [(EmphasisMark::Dot, "f"), (EmphasisMark::Circle, "S")] {
        let ops = operators(&file(Para::ltr("ab c"), PdfProfile::A1b, |a| {
            a.fx.letters.mark = mark;
        }));
        assert!(count(&ops, "m") >= 3, "{mark:?}: a shape for each letter");
        assert!(count(&ops, shape) >= 1, "{mark:?}: {ops:?}");
    }
}

/// The contour of letters, and copies of them behind, which a reader does not
/// read a second time.
#[test]
fn effects_change_the_letters_and_not_what_is_read() {
    for effect in [
        LetterEffect::Outline,
        LetterEffect::Shadow,
        LetterEffect::OutlineShadow,
        LetterEffect::Emboss,
        LetterEffect::Imprint,
    ] {
        for profile in [PdfProfile::Plain, PdfProfile::A2u, PdfProfile::Ua1] {
            for para in [Para::ltr("Effect"), Para::arabic("كتاب المدرسة")] {
                let (text, rtl) = (para.text, para.rtl);
                let pdf = file(para, profile, |a| a.fx.letters.effect = effect);
                let read = test_support::extracted_text(&pdf).concat();
                let read = read.replace('\n', "");
                let want: String = match rtl {
                    true => text.chars().rev().collect(),
                    false => text.to_string(),
                };
                assert!(
                    read == want || read == text,
                    "{effect:?}, {profile:?}: {read:?} for {text:?}"
                );
                let ops = operators(&pdf);
                let modes: Vec<f32> = ops
                    .iter()
                    .filter(|(op, _)| op == "Tr")
                    .map(|(_, n)| n[0])
                    .collect();
                let contour = matches!(effect, LetterEffect::Outline | LetterEffect::OutlineShadow);
                assert_eq!(modes.contains(&1.0), contour, "{effect:?}: {modes:?}");
                if contour {
                    assert_eq!(modes.last(), Some(&0.0), "the next text is filled");
                }
            }
        }
    }
}

/// Issue #422 — a line under a picture as wide as a document can say stays a
/// few operators.
#[test]
fn a_line_under_a_giant_run_is_one_rectangle() {
    for kind in [
        UnderlineStyle::Wavy,
        UnderlineStyle::DotDotDash,
        UnderlineStyle::DashLongHeavy,
    ] {
        let (stack, paras) = (stack(), [Para::ltr("x")]);
        let mut page = page(&stack, &paras);
        let LayoutBlock::Paragraph(p) = &mut page.blocks[0] else {
            unreachable!("one paragraph")
        };
        let run = &mut p.lines[0].runs[0];
        run.attrs.underline = kind;
        run.glyphs[0].x_advance = 480_547_563.0;
        let ops = operators(&export(&page, &stack, &paras, PdfProfile::Plain));
        assert!(ops.len() < 60, "{kind:?}: {} operators", ops.len());
        assert_eq!(count(&ops, "re"), 1, "{kind:?}");
    }
}

/// Firefox reads whatever a page shows as text, and Chrome some of it, also under
/// an empty `/ActualText`: what lies behind the letters is drawn.
#[test]
fn a_shadow_and_a_relief_are_shapes_and_no_text() {
    let shown = |ops: &[(String, Vec<f32>)]| count(ops, "Tj") + count(ops, "TJ");
    for profile in [PdfProfile::Plain, PdfProfile::A1b, PdfProfile::Ua1] {
        /* Six letters of five kinds; the vowel sign is one more. */
        for (text, letters, kinds) in [("Effect", 6, 5), ("كِتاب", 5, 5)] {
            let para = || match text.is_ascii() {
                true => Para::ltr(text),
                false => Para::arabic(text),
            };
            let plain = operators(&file(para(), profile, |_| {}));
            for (effect, copies) in [
                (LetterEffect::Plain, 0),
                (LetterEffect::Outline, 0),
                (LetterEffect::Shadow, 1),
                (LetterEffect::OutlineShadow, 2),
                (LetterEffect::Emboss, 2),
                (LetterEffect::Imprint, 2),
            ] {
                for bold in [false, true] {
                    let pdf = file(para(), profile, |a| {
                        (a.fx.letters.effect, a.faux_bold) = (effect, bold);
                    });
                    let what = format!("{text:?}, {effect:?}, {profile:?}, bold: {bold}");
                    let ops = operators(&pdf);
                    assert_eq!(shown(&ops), shown(&plain), "{what}");
                    assert_eq!(count(&ops, "Do"), copies * letters, "{what}");
                    /* Each letter is in the file once. */
                    let whole = test_support::searchable_text(&pdf);
                    let forms = whole.matches("/Subtype /Form").count();
                    assert_eq!(forms, if copies > 0 { kinds } else { 0 }, "{what}");
                }
            }
        }
    }
}
