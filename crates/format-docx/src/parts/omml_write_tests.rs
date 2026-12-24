//! Issue #898 — the bytes of a changed formula.

use super::*;
use crate::parts::omml::{NS_MATH, read_formula};
use crate::test_fixtures::formulas as f;
use engine::math::MathBuilder;
use engine::math_edit::{MathEditor, MathPos, MathSelection};

fn is_well_formed(formula: &str) -> bool {
    let part = format!("<w:p xmlns:w=\"urn:w\" xmlns:m=\"{NS_MATH}\">{formula}</w:p>");
    crate::opc::well_formed::defects(part.as_bytes()).is_none()
}

fn inline(content: &str) -> String {
    format!("<m:oMath>{content}</m:oMath>")
}

/// One of every element, in the spelling of the fixtures and of Word.
fn formulas() -> Vec<String> {
    let mut all: Vec<String> = [
        f::run("a=b"),
        f::fraction("bar", &f::run("a"), &f::run("b")),
        f::fraction("noBar", &f::run("n"), &f::run("k")),
        f::sup(&f::run("x"), &f::run("2")),
        f::sub(&f::run("x"), &f::run("i")),
        f::sub_sup(&f::run("x"), &f::run("i"), &f::run("2")),
        f::pre_sub_sup(&f::run("2"), &f::run("3"), &f::run("X")),
        f::root("", &f::run("x+1")),
        f::root(&f::run("3"), &f::run("x")),
        f::nary('∑', "undOvr", &f::run("i=1"), &f::run("n"), &f::run("i")),
        f::delimited("[", "", &[f::run("a"), f::run("b")]),
        f::matrix(&[&["a", "b"], &["c", "d"]]),
        f::equations("", &[f::run("a&=b"), f::run("c&=d")]),
        f::function(&f::upright("sin"), &f::run("x")),
        f::limit_below(&f::upright("lim"), &f::run("n→∞")),
        f::limit_above(&f::run("x"), &f::run("y")),
        f::accent('\u{0303}', &f::run("x")),
        f::words("if "),
        f::alphabet("double-struck", "p", "R"),
        "<m:nary><m:naryPr><m:limLoc m:val=\"subSup\"/><m:subHide m:val=\"1\"/>\
         <m:supHide m:val=\"1\"/><m:ctrlPr><w:rPr><w:i/><w:color w:val=\"FF0000\"/></w:rPr>\
         </m:ctrlPr></m:naryPr><m:sub/><m:sup/><m:e/></m:nary>"
            .to_owned(),
        "<m:groupChr><m:groupChrPr><m:chr m:val=\"⏞\"/><m:pos m:val=\"top\"/>\
         <m:vertJc m:val=\"bot\"/></m:groupChrPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:groupChr>"
            .to_owned(),
        "<m:r w:rsidR=\"00AA11BB\"><w:rPr/><m:t>x</m:t></m:r><w:bookmarkStart w:id=\"1\" \
         w:name=\"b\"/><m:r><m:rPr><m:aln/></m:rPr><m:t>=y </m:t></m:r><w:bookmarkEnd \
         w:id=\"1\"/>"
            .to_owned(),
        "<w:ins w:id=\"3\" w:author=\"A\"><m:r><m:t>a</m:t></m:r><m:r><m:t>b</m:t></m:r></w:ins>\
         <m:r><m:t>c</m:t></m:r><w:del w:id=\"4\" w:author=\"A\"><m:r><m:t>d</m:t></m:r></w:del>"
            .to_owned(),
        "\n  <m:r>\n    <m:t>x</m:t>\n  </m:r>\n".to_owned(),
        "<m:r><w:rPr><w:vanish/></w:rPr><m:t>h</m:t></m:r><m:r><m:t>x</m:t></m:r>".to_owned(),
    ]
    .iter()
    .map(|c| inline(c))
    .collect();
    let line = |c: &str| format!("<m:oMath>{c}</m:oMath>");
    let br = "<m:r><w:br/></m:r>";
    all.extend([
        format!("<m:oMathPara>{}</m:oMathPara>", line(&f::run("x"))),
        format!(
            "<m:oMathPara><m:oMathParaPr><m:jc m:val=\"left\"/></m:oMathParaPr>{}{}</m:oMathPara>",
            line(&(f::run("a=b") + br)),
            line(&f::run("=c"))
        ),
        format!(
            "<m:oMathPara>{}</m:oMathPara>",
            line(&(f::run("a=b") + br + &f::run("=c")))
        ),
        format!(
            "<m:oMathPara>{}</m:oMathPara>",
            line(&(f::run("a=b") + "<m:r><m:rPr><m:brk/></m:rPr><m:t>=c</m:t></m:r>"))
        ),
        line(&(f::run("a") + br + &f::run("b"))),
    ]);
    all
}

#[test]
fn a_formula_nobody_changed_keeps_every_byte() {
    for xml in formulas() {
        /* Several lines made by breaks in one element are spelled as Word
        spells lines: the tests below read them back. */
        if xml.contains("<w:br/></m:r><m:r>") {
            continue;
        }
        let open = open_formula(xml.as_bytes()).expect("whole");
        let kept = Writer::new(Some(&open), &open.formula).spell();
        assert_eq!(String::from_utf8(kept).unwrap(), xml);
    }
}

#[test]
fn a_formula_written_anew_reads_back_the_same() {
    for xml in formulas() {
        let formula = read_formula(xml.as_bytes());
        let new = new_formula(&formula);
        let text = String::from_utf8(new.clone()).unwrap();
        assert_eq!(read_formula(&new), formula, "{text}");
        assert!(is_well_formed(&text), "{text}");
        assert!(text.contains(NS_MATH));
    }
}

/// Every element with values no fixture has.
#[test]
fn every_property_is_written() {
    let run = |b: &mut MathBuilder, text: &str| {
        b.run(
            MathRun {
                text: text.into(),
                ..MathRun::default()
            },
            MathFormat::default(),
        );
    };
    let mut kinds = Vec::new();
    for (open, close, grow) in [(Some('{'), None, true), (None, Some('⟩'), false)] {
        kinds.push(MathKind::Delimiters {
            open,
            separator: Some('/'),
            close,
            grow,
        });
    }
    for mark in ['→', '⏟', '⏞'] {
        for above in [false, true] {
            for mark_on_line in [false, true] {
                kinds.push(MathKind::GroupCharacter {
                    mark: Some(mark),
                    above,
                    mark_on_line,
                });
            }
        }
    }
    for on in [false, true] {
        kinds.extend([
            MathKind::Bar { above: on },
            MathKind::Box {
                operator: on,
                differential: !on,
            },
            MathKind::Phantom {
                show: on,
                zero_width: !on,
                zero_ascent: on,
                zero_descent: !on,
            },
            MathKind::Accent {
                mark: on.then_some('\u{0307}'),
            },
        ]);
    }
    kinds.push(MathKind::BorderBox(engine::math::BoxLines {
        top: false,
        strike_rising: true,
        ..Default::default()
    }));
    for gap in [
        MathGap::Percent(100),
        MathGap::Percent(150),
        MathGap::Percent(200),
        MathGap::Percent(250),
        MathGap::Twips(240),
    ] {
        kinds.push(MathKind::EquationArray {
            align: MathBlockAlign::Bottom,
            row_gap: gap,
            full_width: true,
        });
    }
    for kind in kinds {
        let mut b = MathBuilder::new();
        b.open(MathKind::Line, MathFormat::default());
        let format = MathFormat {
            color: Some([0x12, 0xAB, 0, 255]),
            half_points: Some(41),
            size_step: 0,
        };
        b.open(kind.clone(), format);
        b.open(
            MathKind::Arg(MathArg::Base),
            MathFormat {
                size_step: -1,
                ..MathFormat::default()
            },
        );
        run(&mut b, "a<b&\"c\"");
        b.close();
        b.close();
        let formula = b.finish(true, MathJustify::Right);
        let new = new_formula(&formula);
        assert_eq!(
            read_formula(&new),
            formula,
            "{kind:?}\n{}",
            String::from_utf8_lossy(&new)
        );
    }
}

fn places(formula: &MathFormula) -> Vec<MathPos> {
    let mut editor = MathEditor::open(formula, &MathSelection::default());
    let mut all = vec![editor.selection().caret.clone()];
    while editor.step(true, false, false) {
        all.push(editor.selection().caret.clone());
    }
    all
}

/// A letter typed at any place of any formula changes the bytes there and
/// nowhere else, and the bytes say what the editor holds.
#[test]
fn a_letter_typed_anywhere_is_an_insertion() {
    for xml in formulas() {
        let open = open_formula(xml.as_bytes()).expect("whole");
        for place in places(&open.formula) {
            let mut editor = MathEditor::open(&open.formula, &MathSelection::caret(place.clone()));
            editor.type_text("z").unwrap();
            let (formula, _) = editor.close().unwrap();
            let kept = Writer::new(Some(&open), &formula).spell();
            let text = String::from_utf8(kept.clone()).unwrap();
            assert_eq!(read_formula(&kept), formula, "{xml}\n{text}\n{place:?}");
            assert!(is_well_formed(&text), "{text}");
            if xml.contains("<w:br/></m:r><m:r>") {
                continue;
            }
            let common = xml
                .bytes()
                .zip(text.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let rest = xml.len() - common;
            /* An element that was one tag (`<m:e/>`) is opened, and an
            alignment mark stays at the front of its run. */
            let slack = 12;
            assert!(
                text.len() > xml.len()
                    && text.as_bytes()[text.len() + slack.min(rest) - rest..]
                        == xml.as_bytes()[common + slack.min(rest)..],
                "{xml}\n{text}\n{place:?}"
            );
        }
    }
}

#[test]
fn taking_things_out_leaves_a_formula_that_reads_back() {
    for xml in formulas() {
        let open = open_formula(xml.as_bytes()).expect("whole");
        for place in places(&open.formula) {
            for forward in [false, true] {
                let mut editor =
                    MathEditor::open(&open.formula, &MathSelection::caret(place.clone()));
                editor.delete(forward, false);
                editor.delete(forward, false);
                let (formula, _) = editor.close().unwrap();
                let kept = Writer::new(Some(&open), &formula).spell();
                let text = String::from_utf8(kept.clone()).unwrap();
                assert_eq!(read_formula(&kept), formula, "{xml}\n{text}\n{place:?}");
                assert!(is_well_formed(&text), "{text}");
            }
        }
    }
}

#[test]
fn an_empty_formula_is_words_placeholder() {
    let (formula, _) = MathEditor::new(false, MathJustify::default())
        .close()
        .unwrap();
    let xml = String::from_utf8(new_formula(&formula)).unwrap();
    assert!(
        xml.contains("<w:rStyle w:val=\"PlaceholderText\"/>"),
        "{xml}"
    );
    let again = read_formula(xml.as_bytes());
    assert_eq!(again, formula);
    assert!(MathEditor::open(&again, &MathSelection::default()).is_empty());
}

#[test]
fn a_formula_on_its_own_line_goes_into_the_text_and_back() {
    let xml = format!(
        "<m:oMathPara xmlns:m=\"{NS_MATH}\"><m:oMathParaPr><m:jc m:val=\"left\"/>\
         </m:oMathParaPr><m:oMath>{}</m:oMath></m:oMathPara>",
        f::run("a=b")
    );
    let open = open_formula(xml.as_bytes()).unwrap();
    let inline = open.write(&open.formula.placed(false, MathJustify::default()));
    assert_eq!(
        String::from_utf8(inline.clone()).unwrap(),
        format!("<m:oMath xmlns:m=\"{NS_MATH}\">{}</m:oMath>", f::run("a=b"))
    );
    let open = open_formula(&inline).unwrap();
    let display = open.write(&open.formula.placed(true, MathJustify::Right));
    let read = read_formula(&display);
    assert!(read.is_display());
    assert_eq!(read.justify(), MathJustify::Right);
    assert_eq!(read.linear_text(), "a=b");
}

#[test]
fn a_formula_the_model_holds_only_in_part_is_not_opened() {
    let deep = "<m:rad><m:e>".repeat(80) + &f::run("x") + &"</m:e></m:rad>".repeat(80);
    assert!(open_formula(inline(&deep).as_bytes()).is_none());
    let long = f::run(&"x".repeat(70_000));
    assert!(open_formula(inline(&long).as_bytes()).is_none());
    assert!(open_formula(b"<m:oMath><m:t>x</m:t></m:oMath>").is_none());
    assert!(open_formula(b"<w:p/>").is_none());
}
