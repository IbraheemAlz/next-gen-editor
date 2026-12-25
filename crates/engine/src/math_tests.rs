//! Issue #858 — the formula tree's bounds and its linear text.

use super::*;
use crate::{Block, DocumentTree, InlineKind, InlineObject, ObjectText, Paragraph};
use std::sync::Arc;

/// A formula spelled in code: `t` builds the content of a row.
type Row<'a> = &'a dyn Fn(&mut MathBuilder);

const PLAIN: MathFormat = MathFormat {
    color: None,
    half_points: None,
    size_step: 0,
};

fn text(b: &mut MathBuilder, text: &str) {
    b.run(
        MathRun {
            text: text.into(),
            ..MathRun::default()
        },
        PLAIN,
    );
}

fn upright(b: &mut MathBuilder, text: &str) {
    b.run(
        MathRun {
            text: text.into(),
            italic: false,
            ..MathRun::default()
        },
        PLAIN,
    );
}

fn object(b: &mut MathBuilder, kind: MathKind, args: &[(MathArg, Row)]) {
    b.open(kind, PLAIN);
    for (arg, content) in args {
        b.open(MathKind::Arg(*arg), PLAIN);
        content(b);
        b.close();
    }
    b.close();
}

fn formula(content: Row) -> MathFormula {
    let mut b = MathBuilder::new();
    b.open(MathKind::Line, PLAIN);
    content(&mut b);
    b.close();
    b.finish(false, MathJustify::default())
}

fn t(s: &'static str) -> impl Fn(&mut MathBuilder) {
    move |b| text(b, s)
}

fn fraction(num: Row<'_>, den: Row<'_>) -> impl Fn(&mut MathBuilder) {
    move |b| {
        object(
            b,
            MathKind::Fraction(FractionKind::Bar),
            &[(MathArg::Numerator, num), (MathArg::Denominator, den)],
        )
    }
}

fn parens(b: &mut MathBuilder, content: Row) {
    object(
        b,
        MathKind::Delimiters {
            open: Some('('),
            separator: Some('|'),
            close: Some(')'),
            grow: true,
        },
        &[(MathArg::Base, content)],
    );
}

#[test]
fn the_tree_answers_its_lines_children_and_arguments() {
    let f = formula(&|b| {
        text(b, "x=");
        fraction(&t("a"), &|b| fraction(&t("b"), &t("c"))(b))(b);
        text(b, "+1");
    });
    let line: Vec<usize> = f.lines().collect();
    assert_eq!(line, [0]);
    let row: Vec<usize> = f.children(0).collect();
    assert_eq!(row.len(), 3, "a run, the fraction, a run");
    let frac = row[1];
    assert_eq!(f.node(frac).kind, MathKind::Fraction(FractionKind::Bar));
    let num = f.arg(frac, MathArg::Numerator).expect("a numerator");
    let den = f.arg(frac, MathArg::Denominator).expect("a denominator");
    assert!(num < den);
    assert_eq!(f.arg(frac, MathArg::Base), None);
    assert_eq!(f.children(den).count(), 1, "the nested fraction");
    assert!(f.is_sound());
    assert!(!f.is_blank());
    assert!(formula(&|_| {}).is_blank());
}

#[test]
fn every_object_has_a_linear_spelling() {
    let nary = |operator, limits| MathKind::Nary {
        operator: Some(operator),
        limits,
        grow: false,
    };
    let delimiters = |open, separator, close| MathKind::Delimiters {
        open,
        separator,
        close,
        grow: true,
    };
    use MathArg::*;
    type Case<'a> = (&'a str, Row<'a>);
    let cases: &[Case] = &[
        ("x=1/2", &|b| {
            text(b, "x=");
            fraction(&t("1"), &t("2"))(b)
        }),
        ("x=(-b±√(b^2-4ac))/2a", &|b| {
            text(b, "x=");
            fraction(
                &|b| {
                    text(b, "-b±");
                    object(
                        b,
                        MathKind::Radical,
                        &[(Base, &|b| {
                            object(b, MathKind::Scripts, &[(Base, &t("b")), (Sup, &t("2"))]);
                            text(b, "-4ac");
                        })],
                    );
                },
                &t("2a"),
            )(b)
        }),
        /* A letter behind an operand without parentheses needs a space. */
        ("1/2 x", &|b| {
            fraction(&t("1"), &t("2"))(b);
            text(b, "x");
        }),
        ("a/b+c", &|b| {
            fraction(&t("a"), &t("b"))(b);
            text(b, "+c");
        }),
        ("n¦k", &|b| {
            object(
                b,
                MathKind::Fraction(FractionKind::NoBar),
                &[(Numerator, &t("n")), (Denominator, &t("k"))],
            )
        }),
        ("a_ij", &|b| {
            object(b, MathKind::Scripts, &[(Base, &t("a")), (Sub, &t("ij"))])
        }),
        ("x_i^2", &|b| {
            object(
                b,
                MathKind::Scripts,
                &[(Base, &t("x")), (Sub, &t("i")), (Sup, &t("2"))],
            )
        }),
        ("x^(n+1)", &|b| {
            object(b, MathKind::Scripts, &[(Base, &t("x")), (Sup, &t("n+1"))])
        }),
        ("(x+y)^2", &|b| {
            object(b, MathKind::Scripts, &[(Base, &t("x+y")), (Sup, &t("2"))])
        }),
        ("(_a^b)X", &|b| {
            object(
                b,
                MathKind::PreScripts,
                &[(Sub, &t("a")), (Sup, &t("b")), (Base, &t("X"))],
            )
        }),
        ("√2", &|b| {
            object(b, MathKind::Radical, &[(Base, &t("2"))])
        }),
        ("∛(x+y)", &|b| {
            object(
                b,
                MathKind::Radical,
                &[(Degree, &t("3")), (Base, &t("x+y"))],
            )
        }),
        ("√(n&x+1)", &|b| {
            object(
                b,
                MathKind::Radical,
                &[(Degree, &t("n")), (Base, &t("x+1"))],
            )
        }),
        ("∑_(i=1)^n i^2", &|b| {
            object(
                b,
                nary('∑', None),
                &[
                    (Sub, &t("i=1")),
                    (Sup, &t("n")),
                    (Base, &|b| {
                        object(b, MathKind::Scripts, &[(Base, &t("i")), (Sup, &t("2"))])
                    }),
                ],
            )
        }),
        ("∫f(x)dx", &|b| {
            object(b, nary('∫', None), &[(Base, &t("f(x)dx"))])
        }),
        ("(a+b)", &|b| parens(b, &t("a+b"))),
        ("{x│y}", &|b| {
            object(
                b,
                delimiters(Some('{'), Some('│'), Some('}')),
                &[(Base, &t("x")), (Base, &t("y"))],
            )
        }),
        ("[a, b; c, d]", &|b| {
            object(
                b,
                delimiters(Some('['), None, Some(']')),
                &[(Base, &|b| {
                    b.open(
                        MathKind::Matrix {
                            columns: Vec::new(),
                            align: MathBlockAlign::Center,
                            row_gap: MathGap::default(),
                            column_gap: MathGap::default(),
                        },
                        PLAIN,
                    );
                    for row in [["a", "b"], ["c", "d"]] {
                        b.open(MathKind::MatrixRow, PLAIN);
                        for cell in row {
                            b.open(MathKind::Arg(Base), PLAIN);
                            text(b, cell);
                            b.close();
                        }
                        b.close();
                    }
                    b.close();
                })],
            )
        }),
        ("{x, if x≥0; -x, else", &|b| {
            object(
                b,
                delimiters(Some('{'), None, None),
                &[(Base, &|b| {
                    object(
                        b,
                        MathKind::EquationArray {
                            align: MathBlockAlign::Center,
                            row_gap: MathGap::default(),
                            full_width: false,
                        },
                        &[(Base, &t("&x, if x≥0")), (Base, &t("&-x, else"))],
                    )
                })],
            )
        }),
        ("E=m, (1)", &|b| {
            object(
                b,
                MathKind::EquationArray {
                    align: MathBlockAlign::Center,
                    row_gap: MathGap::default(),
                    full_width: true,
                },
                &[(Base, &t("E=m,#(1)"))],
            )
        }),
        ("sin x", &|b| {
            object(
                b,
                MathKind::Function,
                &[(FunctionName, &|b| upright(b, "sin")), (Base, &t("x"))],
            )
        }),
        ("2 sin(x)", &|b| {
            text(b, "2");
            object(
                b,
                MathKind::Function,
                &[
                    (FunctionName, &|b| upright(b, "sin")),
                    (Base, &|b| parens(b, &t("x"))),
                ],
            )
        }),
        ("lim_(n→∞) 1/n", &|b| {
            object(
                b,
                MathKind::Function,
                &[
                    (FunctionName, &|b| {
                        object(
                            b,
                            MathKind::Limit { above: false },
                            &[(Base, &|b| upright(b, "lim")), (Limit, &t("n→∞"))],
                        )
                    }),
                    (Base, &|b| fraction(&t("1"), &t("n"))(b)),
                ],
            )
        }),
        ("x\u{302}", &|b| {
            object(
                b,
                MathKind::Accent {
                    mark: Some('\u{302}'),
                },
                &[(Base, &t("x"))],
            )
        }),
        ("(x+y)\u{302}", &|b| {
            object(
                b,
                MathKind::Accent {
                    mark: Some('\u{302}'),
                },
                &[(Base, &t("x+y"))],
            )
        }),
        ("¯(x+y)", &|b| {
            object(b, MathKind::Bar { above: true }, &[(Base, &t("x+y"))])
        }),
        ("⏟(x+y)", &|b| {
            object(
                b,
                MathKind::GroupCharacter {
                    mark: Some('⏟'),
                    above: false,
                    mark_on_line: false,
                },
                &[(Base, &t("x+y"))],
            )
        }),
        ("a+b", &|b| {
            object(
                b,
                MathKind::BorderBox(BoxLines::default()),
                &[(Base, &t("a+b"))],
            )
        }),
        ("x", &|b| {
            text(b, "x");
            object(
                b,
                MathKind::Phantom {
                    show: false,
                    zero_width: false,
                    zero_ascent: false,
                    zero_descent: false,
                },
                &[(Base, &t("hidden"))],
            )
        }),
        /* Structure-only characters are not read. */
        ("fx", &|b| text(b, "f\u{2061}x")),
    ];
    for (want, content) in cases {
        let f = formula(*content);
        assert!(f.is_sound(), "{want}");
        assert_eq!(f.linear_text(), *want);
    }
}

#[test]
fn a_formula_of_several_lines_reads_line_by_line() {
    let mut b = MathBuilder::new();
    for line in ["a=b", "c=d"] {
        b.open(MathKind::Line, PLAIN);
        text(&mut b, line);
        b.close();
    }
    let f = b.finish(true, MathJustify::Left);
    assert_eq!(f.linear_text(), "a=b\nc=d");
    assert!(f.is_display());
    assert_eq!(f.justify(), MathJustify::Left);
}

/// A hostile nesting loses its structure past the bound, never its text.
#[test]
fn an_object_past_the_depth_bound_keeps_its_text() {
    let mut b = MathBuilder::new();
    b.open(MathKind::Line, PLAIN);
    for i in 0..10_000 {
        b.open(MathKind::Radical, PLAIN);
        b.open(MathKind::Arg(MathArg::Base), PLAIN);
        if i == 200 {
            text(&mut b, "deep");
        }
    }
    text(&mut b, "x");
    /* Every opening closed again, then text back in the line. */
    for _ in 0..10_000 {
        b.close();
        b.close();
    }
    text(&mut b, "after");
    b.close();
    let f = b.finish(false, MathJustify::default());
    assert!(f.is_sound());
    let objects = f
        .nodes()
        .iter()
        .filter(|n| n.kind == MathKind::Radical)
        .count();
    assert_eq!(objects, MAX_MATH_DEPTH);
    let linear = f.linear_text();
    assert!(linear.contains("deepx"), "{linear}");
    assert!(linear.ends_with(")after"), "{linear}");
    let last = f.children(0).last().expect("the line's last child");
    assert_eq!(
        f.node(last).kind,
        MathKind::Run(MathRun {
            text: "after".into(),
            ..MathRun::default()
        }),
        "closing the refused objects came back to the line"
    );
}

#[test]
fn nodes_and_text_past_the_bounds_stay_readable() {
    let mut b = MathBuilder::new();
    b.open(MathKind::Line, PLAIN);
    for _ in 0..MAX_MATH_NODES + 5_000 {
        text(&mut b, "xy");
    }
    b.close();
    let f = b.finish(false, MathJustify::default());
    assert!(f.is_sound());
    assert!(f.nodes().len() <= MAX_MATH_NODES + 2);
    assert_eq!(f.linear_text().len(), 2 * (MAX_MATH_NODES + 5_000));

    let mut b = MathBuilder::new();
    b.open(MathKind::Line, PLAIN);
    text(&mut b, &"é".repeat(MAX_MATH_TEXT));
    text(&mut b, "tail");
    b.close();
    let f = b.finish(false, MathJustify::default());
    assert!(f.is_sound());
    let linear = f.linear_text();
    assert!(linear.len() <= MAX_MATH_TEXT + 3, "{}", linear.len());
    assert!(linear.ends_with('…'));
}

/// Text in a place the schema has no row for (straight in a fraction, a
/// second numerator, a numerator of a radical) is read at the end.
#[test]
fn misplaced_content_is_kept_as_text() {
    let mut b = MathBuilder::new();
    b.open(MathKind::Line, PLAIN);
    b.open(MathKind::Fraction(FractionKind::Bar), PLAIN);
    text(&mut b, "stray");
    for (arg, content) in [
        (MathArg::Numerator, "a"),
        (MathArg::Numerator, "again"),
        (MathArg::Degree, "deg"),
        (MathArg::Denominator, "b"),
    ] {
        b.open(MathKind::Arg(arg), PLAIN);
        text(&mut b, content);
        b.close();
    }
    b.close();
    b.close();
    let f = b.finish(false, MathJustify::default());
    assert!(f.is_sound());
    assert_eq!(f.linear_text(), "a/b strayagaindeg");
}

#[test]
fn sizes_and_distances_are_brought_into_range() {
    let mut b = MathBuilder::new();
    b.open(MathKind::Line, PLAIN);
    b.run(
        MathRun {
            text: "x".into(),
            ..MathRun::default()
        },
        MathFormat {
            color: None,
            half_points: Some(u16::MAX),
            size_step: i8::MIN,
        },
    );
    b.open(
        MathKind::EquationArray {
            align: MathBlockAlign::Top,
            row_gap: MathGap::Twips(u16::MAX),
            full_width: false,
        },
        PLAIN,
    );
    b.close();
    b.close();
    let f = b.finish(false, MathJustify::default());
    assert_eq!(f.node(1).format.half_points, Some(3276), "1638 pt");
    assert_eq!(f.node(1).format.size_step, -2);
    assert_eq!(
        f.node(2).kind,
        MathKind::EquationArray {
            align: MathBlockAlign::Top,
            row_gap: MathGap::Twips(MAX_GAP_TWIPS),
            full_width: false,
        }
    );
}

fn reread(f: &MathFormula) -> MathFormula {
    let bytes = rmp_serde::to_vec_named(f).expect("a formula serializes");
    rmp_serde::from_slice(&bytes).expect("a formula deserializes")
}

/// A snapshot holds the tree; one whose tree lies about its shape restores
/// as a plain row, so nothing that walks it can run away.
#[test]
fn a_restored_formula_is_checked() {
    let f = formula(&|b| {
        fraction(&t("a+b"), &t("c"))(b);
        text(b, "=d");
    });
    assert_eq!(reread(&f), f);

    let deep = {
        let mut nodes = Vec::new();
        let depth = 5_000u32;
        nodes.push(MathNode {
            kind: MathKind::Line,
            format: PLAIN,
            len: 2 * depth + 2,
            origin: MathOrigin::default(),
        });
        for i in 0..depth {
            let below = 2 * (depth - i) + 1;
            nodes.push(MathNode {
                kind: MathKind::Radical,
                format: PLAIN,
                len: below,
                origin: MathOrigin::default(),
            });
            nodes.push(MathNode {
                kind: MathKind::Arg(MathArg::Base),
                format: PLAIN,
                len: below - 1,
                origin: MathOrigin::default(),
            });
        }
        nodes.push(MathNode {
            kind: MathKind::Run(MathRun {
                text: "x".into(),
                ..MathRun::default()
            }),
            format: PLAIN,
            len: 1,
            origin: MathOrigin::default(),
        });
        MathFormula {
            display: true,
            justify: MathJustify::Right,
            nodes,
            spelled: Spelled::default(),
        }
    };
    let mut lying = vec![deep];
    /* A subtree longer than the formula, an empty one, a run at the top. */
    for len in [0, 9, u32::MAX] {
        let mut broken = f.clone();
        broken.nodes[1].len = len;
        lying.push(broken);
    }
    let mut no_line = f.clone();
    no_line.nodes.remove(0);
    lying.push(no_line);
    for broken in lying {
        assert!(!broken.is_sound());
        let restored = reread(&broken);
        assert!(restored.is_sound());
        assert_eq!(restored.is_display(), broken.is_display());
        let runs: String = broken
            .nodes
            .iter()
            .filter_map(|n| match &n.kind {
                MathKind::Run(r) => Some(r.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(restored.linear_text(), runs);
    }
}

/// A formula's text is spelled once, and that it was is no difference between
/// two formulas: the layout cache compares and hashes them, a snapshot writes
/// them, and the fuzzer's fingerprint prints them.
#[test]
fn a_formula_spells_its_text_once() {
    let fresh = formula(&fraction(&t("a+b"), &t("c")));
    let asked = fresh.clone();
    assert_eq!(asked.linear_text(), "(a+b)/c");
    let kept = asked.spelled.0.get().expect("kept").as_ptr();
    assert_eq!(asked.linear_text(), "(a+b)/c");
    assert_eq!(asked.spelled.0.get().expect("kept").as_ptr(), kept);
    assert!(fresh.spelled.0.get().is_none());

    let hash = |f: &MathFormula| {
        let mut h = std::hash::DefaultHasher::new();
        f.hash(&mut h);
        h.finish()
    };
    let bytes = |f: &MathFormula| rmp_serde::to_vec_named(f).expect("a formula serializes");
    assert_eq!(asked, fresh);
    assert_eq!(hash(&asked), hash(&fresh));
    assert_eq!(bytes(&asked), bytes(&fresh));
    assert_eq!(format!("{asked:?}"), format!("{fresh:?}"));
}

fn paragraph_with(f: MathFormula) -> Paragraph {
    let Some(Block::Paragraph(mut p)) = DocumentTree::from_text("a \u{FFFC} b").blocks.pop_front()
    else {
        unreachable!("one paragraph");
    };
    p.inline_objects.push(InlineObject {
        at: 2,
        kind: InlineKind::Math {
            formula: Arc::new(f),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    p
}

/// A copy's plain text holds the formula's linear form, whatever part of
/// the paragraph it covers.
#[test]
fn a_formula_reads_as_its_linear_text() {
    let p = paragraph_with(formula(&|b| fraction(&t("1"), &t("2"))(b)));
    let doc = DocumentTree::from_text("");
    let read = |lo, hi, objects| {
        let look = doc.hidden_text();
        look.displayed_with_objects(&p, lo, hi, objects)
            .into_owned()
    };
    assert_eq!(read(0, 7, ObjectText::Left), "a 1/2 b");
    assert_eq!(read(2, 5, ObjectText::Stored), "1/2");
    assert_eq!(read(0, 2, ObjectText::Left), "a ");
    let snapshot = rmp_serde::to_vec_named(&p).expect("a paragraph serializes");
    let back: Paragraph = rmp_serde::from_slice(&snapshot).expect("and deserializes");
    assert_eq!(back.inline_objects, p.inline_objects);
}
