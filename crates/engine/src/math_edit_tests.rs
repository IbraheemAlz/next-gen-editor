//! Issue #898 — typing a formula, walking through one, taking one apart.
//!
//! [`show`] writes a formula out with its structure: `frac[a|b]`,
//! `scr[x|^2]`, and `‸` where the caret is (`‹` `›` around a selection).

use super::*;
use crate::math::{FractionKind, MAX_MATH_DEPTH, MathAlphabet};

fn name(kind: &MathKind) -> String {
    match kind {
        MathKind::Fraction(FractionKind::Bar) => "frac".into(),
        MathKind::Fraction(FractionKind::NoBar) => "stack".into(),
        MathKind::Fraction(FractionKind::Skewed) => "skew".into(),
        MathKind::Fraction(FractionKind::Linear) => "slash".into(),
        MathKind::Scripts => "scr".into(),
        MathKind::PreScripts => "pre".into(),
        MathKind::Radical => "root".into(),
        MathKind::Nary { operator, .. } => format!("nary{}", operator.unwrap_or('?')),
        MathKind::Delimiters { open, close, .. } => {
            format!("{}..{}", open.unwrap_or('.'), close.unwrap_or('.'))
        }
        MathKind::Matrix { .. } => "matrix".into(),
        MathKind::EquationArray { .. } => "rows".into(),
        MathKind::Function => "func".into(),
        MathKind::Limit { above: true } => "over".into(),
        MathKind::Limit { above: false } => "under".into(),
        MathKind::Accent { mark } => format!("acc{:x}", mark.unwrap_or('?') as u32),
        MathKind::Bar { above: true } => "overbar".into(),
        MathKind::Bar { above: false } => "underbar".into(),
        MathKind::Box { .. } => "box".into(),
        MathKind::BorderBox(_) => "frame".into(),
        MathKind::GroupCharacter { mark, .. } => format!("group{}", mark.unwrap_or('?')),
        MathKind::Phantom { .. } => "phantom".into(),
        MathKind::Line | MathKind::Arg(_) | MathKind::Run(_) | MathKind::MatrixRow => {
            unreachable!()
        }
    }
}

fn show_row(row: &Row, path: &[u32], selection: &MathSelection, out: &mut String) {
    let mark = |at: usize, out: &mut String| {
        let here = |p: &MathPos| p.path == path && p.at as usize == at;
        let (anchor, caret) = (here(&selection.anchor), here(&selection.caret));
        match (anchor, caret) {
            _ if selection.is_caret() && caret => out.push('‸'),
            _ if selection.is_caret() => {}
            (true, _) => out.push('‹'),
            (_, true) => out.push('›'),
            _ => {}
        }
    };
    for (i, item) in row.iter().enumerate() {
        mark(i, out);
        match item {
            Item::Char(c, look) if look.run.normal_text => {
                out.push('\'');
                out.push(*c);
            }
            Item::Char(c, _) => out.push(*c),
            Item::Hole => out.push('⬚'),
            Item::Object(object) => {
                out.push_str(&name(&object.kind));
                out.push('[');
                for (j, slot) in object.slots.iter().enumerate() {
                    if j > 0 {
                        out.push(match object.cell(j) {
                            Some((_, 0)) => '/',
                            _ => '|',
                        });
                    }
                    out.push_str(match slot.arg {
                        MathArg::Sub => "_",
                        MathArg::Sup => "^",
                        MathArg::Degree => "°",
                        _ => "",
                    });
                    let mut inner = path.to_vec();
                    inner.extend([i as u32, j as u32]);
                    show_row(&slot.row, &inner, selection, out);
                }
                out.push(']');
            }
        }
    }
    mark(row.len(), out);
}

fn show(editor: &MathEditor) -> String {
    let mut out = String::new();
    for (i, line) in editor.tree.lines.iter().enumerate() {
        if i > 0 {
            out.push('⏎');
        }
        show_row(&line.row, &[i as u32], &editor.selection, &mut out);
    }
    out
}

/// A new formula typed key by key.
fn typed(text: &str) -> MathEditor {
    let mut editor = MathEditor::new(false, MathJustify::default());
    for c in text.chars() {
        editor.type_text(&c.to_string()).expect("fits");
    }
    editor
}

fn after(text: &str) -> String {
    show(&typed(text))
}

/// `linear` built up at once, without the caret.
fn built(linear: &str) -> String {
    let mut editor = MathEditor::new(false, MathJustify::default());
    editor.insert_linear(linear).expect("fits");
    show(&editor).replace('‸', "")
}

#[test]
fn a_space_builds_what_was_typed() {
    assert_eq!(after("x^2 "), "scr[x|^2]‸");
    assert_eq!(after("a_1 "), "scr[a|_1]‸");
    assert_eq!(after("(a+b)/c "), "frac[a+b|c]‸");
    assert_eq!(after("a+b/c "), "a+frac[b|c]‸");
    assert_eq!(after("ab/c "), "frac[ab|c]‸");
    assert_eq!(after("1/2/3 "), "frac[frac[1|2]|3]‸");
    assert_eq!(after("x_i^2 "), "scr[x|_i|^2]‸");
    assert_eq!(after("x^2_i "), "scr[x|_i|^2]‸");
    assert_eq!(after("a_b_c "), "scr[a|_scr[b|_c]]‸");
    assert_eq!(after("2^-1 "), "scr[2|^-1]‸");
    assert_eq!(after("x "), "x ‸");
}

#[test]
fn an_operator_builds_what_stands_before_it() {
    assert_eq!(after("x^2+y^2="), "scr[x|^2]+scr[y|^2]=‸");
    assert_eq!(after("(1/2)"), "(frac[1|2])‸");
    assert_eq!(after("(1/2) "), "(..)[frac[1|2]]‸");
    assert_eq!(after("E=mc^2 "), "E=mscr[c|^2]‸");
}

#[test]
fn a_name_becomes_its_character() {
    assert_eq!(after("\\alpha "), "α‸");
    assert_eq!(after("\\alpha+"), "α+‸");
    assert_eq!(after("2\\pi r"), "2πr‸");
    assert_eq!(after("\\nothing "), "\\nothing ‸");
    assert_eq!(after("\\sqrt(x) "), "root[x]‸");
    assert_eq!(after("\\sqrt(x+1) "), "root[x+1]‸");
    assert_eq!(after("\\sqrt x "), "root[x]‸");
    assert_eq!(after("\\sqrt(n&x) "), "root[°n|x]‸");
    assert_eq!(after("\\cbrt(x) "), "root[°3|x]‸");
    assert_eq!(after("\\{a"), "{a‸");
}

#[test]
fn an_operator_with_limits_asks_for_its_operand() {
    assert_eq!(after("\\sum_(i=1)^n "), "nary∑[_i=1|^n|‸]");
    assert_eq!(after("\\sum_(i=1)^n a_i "), "nary∑[_i=1|^n|scr[a|_i]‸]");
    assert_eq!(after("\\int  "), "nary∫[‸]");
    assert_eq!(after("\\int_0^1 x"), "nary∫[_0|^1|x‸]");
    assert_eq!(after("sin "), "func[sin|‸]");
    assert_eq!(after("sin x"), "func[sin|x‸]");
    assert_eq!(after("sin(x) "), "func[sin|(..)[x]]‸");
    assert_eq!(after("sin^2 "), "func[scr[sin|^2]|‸]");
    assert_eq!(after("lim_(n\\to\\infty) "), "func[under[lim|n→∞]|‸]");
    assert_eq!(after("log_2 8"), "func[scr[log|_2]|8‸]");
    assert_eq!(after("max+"), "max+‸");
}

#[test]
fn two_signs_make_a_third() {
    assert_eq!(after("a<=b"), "a≤b‸");
    assert_eq!(after("a+-b"), "a±b‸");
    assert_eq!(after("a->b"), "a→b‸");
    assert_eq!(after("a/=b"), "a≠b‸");
}

#[test]
fn quoted_words_are_ordinary_text() {
    assert_eq!(after("\"if x\""), "'i'f' 'x‸");
    assert_eq!(after("\"if \"x"), "'i'f' x‸");
}

/// Quotes and invisible brackets with nothing in them say nothing, wherever
/// they stand; what is around them is read as if they were not there.
#[test]
fn nothing_in_quotes_is_nothing() {
    for nothing in ["\"\"", "〖〗"] {
        let with = |before: &str, behind: &str| built(&format!("{before}{nothing}{behind}"));
        assert_eq!(with("", ""), "");
        assert_eq!(with("a+", ""), "a+");
        assert_eq!(with("", "a/b"), "frac[a|b]");
        assert_eq!(with("(", ")"), "(..)[]");
        assert_eq!(with("√", ""), "√");
        assert_eq!(with("x^", ""), "x^");
        assert_eq!(with("x/", ""), "x/");
        assert_eq!(with("lim_", "x"), "lim_x");
    }
    assert_eq!(after("\"\""), "‸");
    assert_eq!(after("a\"\"/b "), "frac[a|b]‸");
}

#[test]
fn text_built_up_at_once_is_word_s() {
    /* The ready equations of Word's own gallery, in its spelling. */
    assert_eq!(
        built("x=(-b±√(b^2-4ac))/2a"),
        "x=frac[-b±root[scr[b|^2]-4ac]|2a]"
    );
    assert_eq!(
        built("(x+a)^n=∑_(k=0)^n▒〖(n¦k) x^k a^(n-k)〗"),
        "scr[(..)[x+a]|^n]=nary∑[_k=0|^n|(..)[stack[n|k]]scr[x|^k]scr[a|^n-k]]"
    );
    assert_eq!(
        built("(1+x)^n=1+nx/1!+(n(n-1) x^2)/2!+⋯"),
        "scr[(..)[1+x]|^n]=1+frac[nx|1!]+frac[n(..)[n-1]scr[x|^2]|2!]+⋯"
    );
    assert_eq!(
        built("f(x)=a_0+∑_(n=1)^∞▒(a_n cos〖nπx/L〗+b_n sin〖nπx/L〗)"),
        "f(..)[x]=scr[a|_0]+nary∑[_n=1|^∞|(..)[scr[a|_n]func[cos|frac[nπx|L]]\
         +scr[b|_n]func[sin|frac[nπx|L]]]]"
    );
    assert_eq!(built("a^2+b^2=c^2"), "scr[a|^2]+scr[b|^2]=scr[c|^2]");
    assert_eq!(built("A=πr^2"), "A=πscr[r|^2]");
    assert_eq!(
        built("cos⁡α+cos⁡β=2 cos⁡〖1/2 (α+β)〗"),
        "func[cos|α]+func[cos|β]=2func[cos|frac[1|2](..)[α+β]]"
    );
}

/// What the ribbon offers: `(name, linear)`, the `\\u` escapes of the file read.
fn gallery() -> Vec<(String, String)> {
    let file = include_str!("../../../packages/ui/src/equations.json");
    let value = |entry: &str, key: &str| {
        let text = entry.split_once(key)?.1.split('"').next()?;
        let mut parts = text.split("\\u");
        let mut out = parts.next()?.to_owned();
        for part in parts {
            let code = u32::from_str_radix(part.get(..4)?, 16).ok()?;
            out.push(char::from_u32(code)?);
            out.push_str(part.get(4..)?);
        }
        Some(out)
    };
    file.split("{ \"name\": \"")
        .skip(1)
        .map(|entry| {
            let name = entry.split('"').next().expect("a name").to_owned();
            (name, value(entry, "\"linear\": \"").expect("a linear form"))
        })
        .collect()
}

#[test]
fn every_equation_of_the_ribbon_builds_up_whole() {
    /// Empty places, and signs that should have become a structure.
    fn count(row: &Row, places: &mut usize, left: &mut String) {
        for item in row {
            match item {
                Item::Char(c, _) if "_^▒█■┬┴√¦⁄∕┤〖〗&@\u{2061}".contains(*c) => {
                    left.push(*c)
                }
                Item::Char(..) => {}
                Item::Hole => left.push('⬚'),
                Item::Object(object) => {
                    for slot in &object.slots {
                        *places += usize::from(slot.row.is_empty());
                        count(&slot.row, places, left);
                    }
                }
            }
        }
    }
    let gallery = gallery();
    assert!(gallery.len() > 70, "{} entries read", gallery.len());
    for (name, linear) in gallery {
        let mut editor = MathEditor::new(false, MathJustify::default());
        editor.insert_linear(&linear).expect("fits");
        let (mut places, mut left) = (0, String::new());
        for line in &editor.tree.lines {
            count(&line.row, &mut places, &mut left);
        }
        assert_eq!(left, "", "{name}: {linear} is {}", show(&editor));
        assert_eq!(
            places,
            linear.matches('⬚').count(),
            "{name}: {}",
            show(&editor)
        );
        if places > 0 {
            let row = &editor.tree.lines[0].row;
            assert!(
                matches!(row[..], [Item::Object(_)]),
                "{name}: {}",
                show(&editor)
            );
        }
    }
}

#[test]
fn the_structures_of_the_gallery_have_empty_slots() {
    let place = |linear: &str| {
        let mut editor = MathEditor::new(false, MathJustify::default());
        editor.insert_linear(linear).expect("fits");
        show(&editor)
    };
    assert_eq!(place("⬚/⬚"), "frac[‸|]");
    assert_eq!(place("⬚^⬚"), "scr[‸|^]");
    assert_eq!(place("⬚_⬚^⬚"), "scr[‸|_|^]");
    assert_eq!(place("(_⬚^⬚)⬚"), "pre[_‸|^|]");
    assert_eq!(place("√⬚"), "root[‸]");
    assert_eq!(place("√(⬚&⬚)"), "root[°‸|]");
    assert_eq!(place("∫▒⬚"), "nary∫[‸]");
    assert_eq!(place("∑_⬚^⬚▒⬚"), "nary∑[_‸|^|]");
    assert_eq!(place("(⬚)"), "(..)[‸]");
    assert_eq!(place("{⬚┤"), "{...[‸]");
    assert_eq!(place("|⬚|"), "|..|[‸]");
    assert_eq!(place("■(⬚&⬚@⬚&⬚)"), "matrix[‸|/|]");
    assert_eq!(place("(■(⬚&⬚@⬚&⬚))"), "(..)[matrix[‸|/|]]");
    assert_eq!(place("{█(⬚@⬚)┤"), "{...[rows[‸|]]");
    assert_eq!(place("lim┬⬚⁡⬚"), "func[under[lim|‸]|]");
    assert_eq!(place("⏞⬚^⬚"), "over[group⏞[‸]|]");
    assert_eq!(place("⬚\u{0302}"), "acc302[‸]");
    assert_eq!(place("¯⬚"), "overbar[‸]");
}

#[test]
fn a_structure_takes_the_selection_into_its_first_slot() {
    let mut editor = typed("a+b");
    editor.select_all();
    editor.insert_linear("⬚/⬚").unwrap();
    assert_eq!(show(&editor), "frac[a+b|‸]");
    let mut editor = typed("a+b");
    editor.select_all();
    editor.insert_linear("√⬚").unwrap();
    assert_eq!(show(&editor), "root[a+b]‸");
}

#[test]
fn the_arrows_walk_through_every_slot_and_out() {
    let mut editor = typed("a/b+x^2 ");
    let mut seen = vec![show(&editor)];
    while editor.step(false, false, false) {
        seen.push(show(&editor));
    }
    assert_eq!(
        seen,
        [
            "frac[a|b]+scr[x|^2]‸",
            "frac[a|b]+scr[x|^2‸]",
            "frac[a|b]+scr[x|^‸2]",
            "frac[a|b]+scr[x‸|^2]",
            "frac[a|b]+scr[‸x|^2]",
            "frac[a|b]+‸scr[x|^2]",
            "frac[a|b]‸+scr[x|^2]",
            "frac[a|b‸]+scr[x|^2]",
            "frac[a|‸b]+scr[x|^2]",
            "frac[a‸|b]+scr[x|^2]",
            "frac[‸a|b]+scr[x|^2]",
            "‸frac[a|b]+scr[x|^2]",
        ]
    );
    let mut back = 1;
    while editor.step(true, false, false) {
        back += 1;
        assert_eq!(show(&editor), seen[seen.len() - back]);
    }
    assert_eq!(back, seen.len());
}

#[test]
fn shift_takes_an_object_whole() {
    let mut editor = typed("a/b+c");
    assert!(editor.step(false, true, false));
    assert!(editor.step(false, true, false));
    assert!(editor.step(false, true, false));
    assert_eq!(show(&editor), "›frac[a|b]+c‹");
    assert!(!editor.step(false, true, false));
    /* An arrow without Shift goes to that end of the selection. */
    assert!(editor.step(true, false, false));
    assert_eq!(show(&editor), "frac[a|b]+c‸");
}

#[test]
fn tab_goes_from_slot_to_slot() {
    let mut editor = MathEditor::new(false, MathJustify::default());
    editor.insert_linear("∑_⬚^⬚▒⬚").unwrap();
    assert!(editor.next_slot(true));
    assert_eq!(show(&editor), "nary∑[_|^‸|]");
    assert!(editor.next_slot(true));
    assert_eq!(show(&editor), "nary∑[_|^|‸]");
    assert!(!editor.next_slot(true));
    assert!(editor.next_slot(false));
    assert_eq!(show(&editor), "nary∑[_|^‸|]");
}

#[test]
fn up_and_down_find_the_row_over_and_under() {
    let mut editor = MathEditor::new(false, MathJustify::default());
    editor.insert_linear("■(⬚&b@c&d)").unwrap();
    assert_eq!(editor.row_beside(false), Some(vec![0, 0, 2]));
    assert_eq!(editor.row_beside(true), None);
    let mut editor = typed("x/y");
    editor.type_text(" ").unwrap();
    editor.step(false, false, false);
    assert_eq!(show(&editor), "frac[x|y‸]");
    assert_eq!(editor.row_beside(true), Some(vec![0, 0, 0]));
}

#[test]
fn backspace_selects_an_object_and_then_takes_it() {
    let mut editor = typed("1+a/b ");
    assert_eq!(editor.delete(false, false), MathDeletion::Selected);
    assert_eq!(show(&editor), "1+›frac[a|b]‹");
    assert_eq!(editor.delete(false, false), MathDeletion::Changed);
    assert_eq!(show(&editor), "1+‸");
    assert_eq!(editor.delete(false, false), MathDeletion::Changed);
    assert_eq!(editor.delete(false, false), MathDeletion::Changed);
    assert_eq!(show(&editor), "‸");
    assert_eq!(editor.delete(false, false), MathDeletion::Formula);
}

#[test]
fn backspace_at_the_start_of_a_slot_takes_the_structure_away() {
    let mut editor = typed("a/b ");
    editor.step(false, false, false);
    editor.step(false, false, false);
    assert_eq!(show(&editor), "frac[a|‸b]");
    assert_eq!(editor.delete(false, false), MathDeletion::Changed);
    assert_eq!(show(&editor), "a‸b");

    let mut editor = typed("x_1^2 ");
    editor.step(false, false, false);
    editor.step(false, false, false);
    assert_eq!(show(&editor), "scr[x|_1|^‸2]");
    editor.delete(false, false);
    assert_eq!(show(&editor), "scr[x|_1]‸2");

    /* An empty structure goes at once. */
    let mut editor = MathEditor::new(false, MathJustify::default());
    editor.insert_linear("⬚/⬚").unwrap();
    assert_eq!(editor.delete(false, false), MathDeletion::Changed);
    assert_eq!(show(&editor), "‸");
}

#[test]
fn an_empty_row_of_a_matrix_goes_and_a_written_one_does_not() {
    let mut editor = MathEditor::new(false, MathJustify::default());
    editor.insert_linear("■(a&b@⬚&⬚)").unwrap();
    assert_eq!(show(&editor), "matrix[a|b/‸|]");
    assert_eq!(editor.delete(false, false), MathDeletion::Changed);
    assert_eq!(show(&editor), "matrix[a‸|b]");
    editor.step(false, false, false);
    assert_eq!(editor.delete(false, false), MathDeletion::Selected);
}

#[test]
fn enter_adds_a_row_to_an_equation_array() {
    let mut editor = MathEditor::new(true, MathJustify::default());
    editor.insert_linear("█(a@⬚)").unwrap();
    editor.type_text("bc").unwrap();
    editor.step(false, false, false);
    assert!(editor.break_row(false));
    assert_eq!(show(&editor), "rows[a|b|‸c]");
    assert_eq!(editor.delete(false, false), MathDeletion::Changed);
    assert_eq!(show(&editor), "rows[a|b‸c]");
}

#[test]
fn a_display_formula_has_lines() {
    let mut editor = MathEditor::new(true, MathJustify::default());
    editor.type_text("a=b").unwrap();
    assert!(!editor.break_row(false));
    assert!(editor.break_row(true));
    editor.type_text("=c").unwrap();
    assert_eq!(show(&editor), "a=b⏎=c‸");
    editor.select_all();
    assert_eq!(editor.selected().unwrap().linear_text(), "a=b\n=c");
    editor.type_text("x").unwrap();
    assert_eq!(show(&editor), "x‸");
}

#[test]
fn an_empty_formula_says_so_and_the_first_letter_takes_its_place() {
    let (formula, selection) = MathEditor::new(true, MathJustify::default())
        .close()
        .unwrap();
    assert_eq!(formula.linear_text(), PLACEHOLDER);
    let mut editor = MathEditor::open(&formula, &selection);
    assert!(editor.is_empty());
    assert_eq!(show(&editor), format!("‹{PLACEHOLDER}›"));
    assert!(!editor.clone().step(true, false, false));
    assert_eq!(editor.clone().delete(false, false), MathDeletion::Formula);
    editor.type_text("x").unwrap();
    assert_eq!(show(&editor), "x‸");
    let (formula, _) = editor.close().unwrap();
    assert_eq!(formula.linear_text(), "x");
}

#[test]
fn a_place_that_is_gone_settles_on_the_nearest_one() {
    let (formula, _) = typed("a/b+c").close().unwrap();
    let at = |path: &[u32], at: u32| {
        MathSelection::caret(MathPos {
            path: path.to_vec(),
            at,
        })
    };
    let settled = |s| show(&MathEditor::open(&formula, &s));
    assert_eq!(settled(at(&[0, 0, 1], 9)), "frac[a|b‸]+c");
    assert_eq!(settled(at(&[0, 0, 7], 0)), "‸frac[a|b]+c");
    assert_eq!(settled(at(&[0, 2, 0], 0)), "frac[a|b]+‸c");
    assert_eq!(settled(at(&[7], 9)), "frac[a|b]+c‸");
    assert_eq!(settled(at(&[], 0)), "‸frac[a|b]+c");
    let far = MathSelection::caret(MathPos {
        path: vec![0; 100_001],
        at: 3,
    });
    assert!(
        MathEditor::open(&formula, &far)
            .selection()
            .caret
            .path
            .len()
            <= 3
    );
}

#[test]
fn a_formula_is_the_same_after_it_was_opened_and_closed() {
    for text in [
        "x^2+y_1 ",
        "\\sum_(i=1)^n a_i ",
        "\\matrix(a&b@c&d) ",
        "\\sqrt(n&x+1) ",
        "sin x",
        "\"if \"x",
    ] {
        let (formula, selection) = typed(text).close().unwrap();
        let again = MathEditor::open(&formula, &selection).close().unwrap();
        assert_eq!(again, (formula, selection), "{text}");
    }
}

#[test]
fn what_is_typed_looks_like_what_stands_beside_it() {
    let mut editor = typed("ab");
    let bold = Rc::new(Look {
        run: MathRun {
            bold: true,
            alphabet: MathAlphabet::Script,
            ..MathRun::default()
        },
        ..Look::default()
    });
    editor.tree.lines[0].row = characters("ab", &bold);
    editor.type_text("c").unwrap();
    let Item::Char('c', look) = &editor.tree.lines[0].row[2] else {
        panic!("a letter");
    };
    assert_eq!(look.run, bold.run);
}

#[test]
fn text_nested_past_the_bound_is_refused() {
    let mut editor = MathEditor::new(false, MathJustify::default());
    let deep = "√(".repeat(MAX_MATH_DEPTH + 40) + "x" + &")".repeat(MAX_MATH_DEPTH + 40);
    assert_eq!(editor.insert_linear(&deep), Err(MathTooLarge));
    for line in [
        "(".repeat(60_000),
        "|".repeat(60_000),
        "_".repeat(60_000),
        "√".repeat(60_000),
        "x_".repeat(30_000),
        "x^x_".repeat(15_000),
        "\"".repeat(60_001),
        "\\".repeat(60_000),
        "sin ".repeat(15_000),
        "∑_".repeat(30_000),
        "a/".repeat(30_000),
        "((|".repeat(20_000),
        "(_".repeat(30_000),
    ] {
        let mut editor = MathEditor::new(false, MathJustify::default());
        let _ = editor.insert_linear(&line);
        let _ = editor.close();
    }
}

/// What [`MathFormula::linear_text`] writes is read back as a formula that
/// says the same.
#[test]
fn the_linear_text_is_read_back_as_the_same_formula() {
    let mut wrong = Vec::new();
    for linear in [
        "a/b",
        "x 1/2",
        "(a+b)/(c-d)",
        "(1/2)/3",
        "x^2+y_i^2",
        "a_(b_c)",
        "x^(1/2)",
        "(x^2)^3",
        "√x",
        "√(x+1)",
        "∛(x+1)",
        "√(n&x+1)",
        "√x y",
        "∑_(i=1)^n a_i",
        "∫_0^1 f(x)dx",
        "∬f(x)dx",
        "(a|b)",
        "[0,1)",
        "|x|",
        "‖x‖",
        "sin x+cos y",
        "2 sin x",
        "sin(x)y",
        "log_2 8",
        "lim_(n→∞) a_n",
        "x̂+y⃗",
        "¯(x+y)",
        "⏞(x+y)",
        "(_a^b)x",
        "(n!)/(k!(n-k)!)",
        "f'(x)",
        "3.14r^2",
        "a≤b",
        "ℝ^n",
        "e^iπ+1=0",
        "a¦b",
        "x^∞",
    ] {
        let mut editor = MathEditor::new(false, MathJustify::default());
        editor.insert_linear(linear).unwrap();
        let (formula, _) = editor.close().unwrap();
        if formula.linear_text() != linear {
            wrong.push((linear, formula.linear_text()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The examples of Word's own help, "Linear format equations using UnicodeMath
/// and LaTeX in Word", key by key.
#[test]
fn the_examples_of_word_s_help_are_typed() {
    for (keys, wanted) in [
        ("(abc)\\vec  ", "acc20d7[abc]‸"),
        ("(abc)\\hat  ", "acc302[abc]‸"),
        ("\\rect(a/b) ", "frame[frac[a|b]]‸"),
        ("(a+b/c) ", "(..)[a+frac[b|c]]‸"),
        ("{a+b/c} ", "{..}[a+frac[b|c]]‸"),
        ("{a/b\\vbar x+y\\vbar } ", "{..}[frac[a|b]|x+y|]‸"),
        ("a/(b+c) ", "frac[a|b+c]‸"),
        ("_a^b x ", "pre[_a|^b|x]‸"),
        ("lim_(n->\\infty) n", "func[under[lim|n→∞]|n‸]"),
        ("(\\matrix(a&b@c&d)) ", "(..)[matrix[a|b/c|d]]‸"),
        ("\\iint_(a=0)^\\infty  a", "nary∬[_a=0|^∞|a‸]"),
        ("\\overbar(abc) ", "overbar[abc]‸"),
        ("\\overbrace(a+b) ", "group⏞[a+b]‸"),
        ("\\sqrt(5&a^2) ", "root[°5|scr[a|^2]]‸"),
    ] {
        assert_eq!(after(keys), wanted, "{keys}");
    }
}

/// A space beside an operator, where the page sets one itself, is taken away;
/// one that says something stays.
#[test]
fn spaces_beside_an_operator_are_the_page_s() {
    assert_eq!(after("a + b"), "a+b‸");
    assert_eq!(after("a^2 + b^2 = c^2 "), "scr[a|^2]+scr[b|^2]=scr[c|^2]‸");
    assert_eq!(after("x  =  1"), "x=1‸");
    assert_eq!(after("a >= b"), "a≥b‸");
    assert_eq!(after("f(x, y)"), "f(x,y)‸");
    assert_eq!(after("sin x + 1"), "func[sin|x+1‸]");
    assert_eq!(after("10, 100"), "10, 100‸");
    assert_eq!(after("a b"), "a b‸");
    assert_eq!(after("= - b"), "=- b‸");
    assert_eq!(after("\"if \"a + \"b + c\""), "'i'f' a+'b' '+' 'c‸");
    /* In front of what stands there already. */
    let mut editor = typed("a+b");
    editor.step(false, false, false);
    editor.step(false, false, false);
    assert_eq!(editor.type_text(" "), Ok(false));
    assert_eq!(show(&editor), "a‸+b");
    /* In a line that comes as a whole. */
    assert_eq!(built("E = mc^2"), "E=mscr[c|^2]");
    assert_eq!(built("a  +  b, c"), "a+b,c");
    assert_eq!(built("\"a = b\"x"), "'a' '=' 'bx");
    assert_eq!(built("a \\+b"), "a +b");
}

/// The bracket in front of a function, a sum or a root closes behind it.
#[test]
fn a_bracket_closes_behind_the_object_it_was_opened_in_front_of() {
    assert_eq!(after("(sin x)"), "(func[sin|x])‸");
    assert_eq!(after("(sin x)/x "), "frac[func[sin|x]|x]‸");
    assert_eq!(after("(1+cos x)^2 "), "scr[(..)[1+func[cos|x]]|^2]‸");
    assert_eq!(
        after("(∑_(i=1)^n x_i)/n "),
        "frac[nary∑[_i=1|^n|scr[x|_i]]|n]‸"
    );
    assert_eq!(after("(ln sin x)+1"), "(..)[func[ln|func[sin|x]]]+1‸");
    /* One of the slot itself closes there, one of nobody is typed. */
    assert_eq!(after("(sin (x)"), "(func[sin|(x)‸]");
    assert_eq!(after("sin x)"), "func[sin|x)‸]");
    /* With text behind the caret it belongs to the slot. */
    let mut editor = typed("(sin xy");
    editor.step(false, false, false);
    assert_eq!(editor.type_text(")"), Ok(false));
    assert_eq!(show(&editor), "(func[sin|x)‸y]");
}

/// Dictated, or sent by a script: the same formula as from the keys, and a
/// refusal at once for one that would be too large.
#[test]
fn a_long_text_in_one_piece_is_read_as_a_whole() {
    let text = "a/2+x^2+".repeat(40) + "1";
    let mut whole = MathEditor::new(false, MathJustify::CenterGroup);
    assert_eq!(whole.type_text(&text), Ok(true));
    let (whole, _) = whole.close().expect("a formula");
    let mut keys = MathEditor::new(false, MathJustify::CenterGroup);
    for c in text.chars() {
        keys.type_text(&c.to_string()).expect("typed");
    }
    let (keys, _) = keys.close().expect("a formula");
    assert_eq!(whole.linear_text(), keys.linear_text());
    assert_eq!(whole.linear_text().matches("x^2").count(), 40);

    let mut huge = MathEditor::new(false, MathJustify::CenterGroup);
    assert_eq!(huge.type_text(&"(".repeat(200_000)), Err(MathTooLarge));
}

/// A short text can ask for very many cells: in one matrix, in all of them.
#[test]
fn a_matrix_of_too_many_cells_is_refused_before_it_is_made() {
    let mut editor = MathEditor::new(false, MathJustify::CenterGroup);
    let (cells, rows) = ("&".repeat(30_000), "@".repeat(30_000));
    let one = format!("■({cells}{rows})");
    assert_eq!(editor.insert_linear(&one), Err(MathTooLarge));
    let some = format!("■({}{})", "&".repeat(100), "@".repeat(100)).repeat(200);
    assert_eq!(editor.insert_linear(&some), Err(MathTooLarge));
    assert_eq!(editor.insert_linear("■(&&@@)"), Ok(()));
}

/// Any keys in any order: nothing stops the editor, the selection stands at
/// places the formula has, and a formula that is opened and closed again is
/// the same one, so a key that does nothing is no undo step. After a change to
/// the parser let it run longer: `NGE_KEY_ROUNDS=20000`.
#[test]
fn any_keys_leave_a_formula_that_opens_as_it_was() {
    let rounds = std::env::var("NGE_KEY_ROUNDS").map_or(160, |n| n.parse().expect("a number"));
    const KEYS: [&str; 64] = [
        "a",
        "x",
        "n",
        "1",
        "2",
        " ",
        " ",
        " ",
        "+",
        "-",
        "=",
        "<",
        ",",
        ".",
        "!",
        "'",
        "^",
        "^",
        "_",
        "_",
        "/",
        "/",
        "\\",
        "(",
        ")",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        "|",
        "\"",
        "&",
        "@",
        "√",
        "∛",
        "∑",
        "∫",
        "■",
        "█",
        "Ⓒ",
        "▒",
        "⬚",
        "┬",
        "┴",
        "¯",
        "▭",
        "〖",
        "〗",
        "├",
        "┤",
        "\u{302}",
        "\u{2061}",
        "\u{2062}",
        "س",
        "é",
        "😀",
        "sin ",
        "lim",
        "\\sqrt",
        "\\alpha ",
        "\\matrix(",
        "\\below ",
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for round in 0..rounds {
        let mut editor = MathEditor::new(round % 2 == 0, MathJustify::CenterGroup);
        let mut did = Vec::new();
        for _ in 0..50 {
            let (forward, extend) = (below(2) == 0, below(4) == 0);
            let what = below(24);
            did.push(match what {
                0..=11 => {
                    let key = KEYS[below(KEYS.len())];
                    let _ = editor.type_text(key);
                    key.to_owned()
                }
                12 | 13 => {
                    let text: String = (0..below(9)).map(|_| KEYS[below(KEYS.len())]).collect();
                    let _ = editor.insert_linear(&text);
                    format!("<{text}>")
                }
                14 => {
                    let key = KEYS[below(KEYS.len())];
                    let count = editor.type_plain(key);
                    editor.select_before(count);
                    format!("plain {key}")
                }
                15 | 16 => format!("delete {:?}", editor.delete(forward, extend)),
                17 | 18 => format!("step {}", editor.step(forward, extend, below(5) == 0)),
                19 => format!("slot {}", editor.next_slot(forward)),
                20 => format!("edge {}", editor.to_line_edge(forward, extend)),
                21 => format!("break {}", editor.break_row(forward)),
                22 => {
                    editor.select_word();
                    "word".to_owned()
                }
                _ => {
                    editor.select_all();
                    if let Some(copy) = editor.selected() {
                        editor.step(forward, false, false);
                        editor.insert_formula(&copy);
                    }
                    "double".to_owned()
                }
            });
            let Ok((formula, selection)) = editor.clone().close() else {
                break;
            };
            let again = MathEditor::open(&formula, &selection);
            for at in [&selection.anchor, &selection.caret] {
                let row = again.tree.row(&at.path);
                assert!(row.is_some_and(|r| at.at as usize <= r.len()), "{did:?}");
            }
            assert_eq!(again.close(), Ok((formula.clone(), selection)), "{did:?}");
            let mut read = MathEditor::new(false, MathJustify::CenterGroup);
            let _ = read.insert_linear(&formula.linear_text());
        }
    }
}

/// A number has its point, and a value may stand between bars: that is the
/// operand of the script and nothing behind it.
#[test]
fn numbers_with_a_point_and_bars_stand_in_prescripts() {
    assert_eq!(built("(_1^2)x"), "pre[_1|^2|x]");
    assert_eq!(built("(_1.5^2)x"), "pre[_1.5|^2|x]");
    assert_eq!(built("(^-1,000_b)x"), "pre[_b|^-1,000|x]");
    assert_eq!(built("(_|a|^2)x"), "pre[_|..|[a]|^2|x]");
    /* No digit behind the point: it ends the sentence. */
    assert!(!built("(_1.^2)x").contains("pre["));
}

/// L6 of the night review of 2026-12-24 - parentheses that begin with a script
/// were read as prescripts whatever stood behind it, and that was lost.
#[test]
fn a_bracket_with_more_than_scripts_in_it_loses_nothing() {
    for linear in [
        "(^13 C)O",
        "(^2 H+^3 H)n",
        "(_a^b_c)x",
        "(_a+b^c)x",
        "(_^b)x",
    ] {
        let mut editor = MathEditor::new(false, MathJustify::CenterGroup);
        assert!(editor.insert_linear(linear).is_ok(), "{linear}");
        let (formula, _) = editor.close().unwrap();
        let text = formula.linear_text();
        for c in linear.chars().filter(|c| c.is_alphanumeric()) {
            assert!(text.contains(c), "{linear}: {text}");
        }
    }
}
