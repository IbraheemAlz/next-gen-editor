//! Issue #1027 — a formula has the size and the colour of the text it is in:
//! on the page, in the file, in one undo step with the text.

use super::formula_tests::{open, with_fonts};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use format_docx::test_fixtures::formulas as omml;

const RED: [u8; 4] = [255, 0, 0, 255];
const PICKED: bridge::Color = bridge::Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn attrs(e: &mut Engine, attrs: TextAttrsPatch) {
    let evt = apply(e, Command::ApplyFormatting { range: None, attrs });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn size(e: &mut Engine, pt: f32) {
    attrs(
        e,
        TextAttrsPatch {
            font_size: Some(pt),
            ..Default::default()
        },
    );
}

fn select(e: &mut Engine, from: u32, to: u32) {
    let (start, end) = (bpos_top(0, from), bpos_top(0, to));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    let evt = apply(e, Command::SetSelection { range, caret });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn equation(e: &mut Engine, linear: &str) {
    let (linear, replace) = (linear.to_owned(), false);
    let evt = apply(e, Command::InsertEquation { linear, replace });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// The sizes (px at 1:1) and colours the only formula of the page is drawn in,
/// each once, the largest first.
fn drawn(e: &Engine) -> (Vec<f32>, Vec<[u8; 4]>) {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("lays out");
    let mut sizes = Vec::new();
    let mut colors = Vec::new();
    for block in pages.iter().flat_map(|p| &p.blocks) {
        let LayoutBlock::Paragraph(p) = block else {
            continue;
        };
        for math in p
            .lines
            .iter()
            .flat_map(|l| &l.runs)
            .filter_map(|r| r.math.as_deref())
        {
            sizes.extend(math.runs.iter().map(|r| r.px_size));
            colors.extend(math.runs.iter().map(|r| r.color));
        }
    }
    sizes.sort_by(|a, b| b.total_cmp(a));
    sizes.dedup();
    colors.dedup();
    (sizes, colors)
}

fn reopened(e: &Engine) -> Engine {
    let package = format_docx::save_docx(e.undo.current()).expect("a package");
    let mut again = with_fonts(engine_with(DocumentTree::from_text("")));
    let evt = again.load_docx_bytes(&package, "OpenDocument", None);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    again
}

/// A line "a ", a formula of `content`, " b".
fn line(content: &str) -> Engine {
    let text = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let formula = omml::inline(content);
    open(&format!("<w:p>{}{formula}{}</w:p>", text("a "), text(" b")))
}

fn sized(size: u32, text: &str) -> String {
    format!(
        "<m:r><w:rPr><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/></w:rPr>\
         <m:t>{text}</m:t></m:r>"
    )
}

#[test]
fn a_formula_grows_with_the_text_and_one_undo_takes_both_back() {
    let mut e = line(&omml::sup(&omml::run("x"), &omml::run("2")));
    let (before, black) = drawn(&e);
    let ratio = before[1] / before[0];
    let evt = apply(&mut e, Command::SelectAll);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    size(&mut e, 20.0);
    let (after, _) = drawn(&e);
    assert_eq!(after[0], 20.0, "the script size follows: {after:?}");
    assert!((after[1] / after[0] - ratio).abs() < 0.001, "{after:?}");
    attrs(
        &mut e,
        TextAttrsPatch {
            color: Some(PICKED),
            ..Default::default()
        },
    );
    assert_eq!(drawn(&e), (after.clone(), vec![RED]));
    assert_eq!(drawn(&reopened(&e)), (after.clone(), vec![RED]));

    apply(&mut e, Command::Undo);
    assert_eq!(drawn(&e), (after, black.clone()));
    apply(&mut e, Command::Undo);
    assert_eq!(drawn(&e), (before, black));
    assert!(!e.undo.can_undo(), "one step each");
}

/// A part of its own size keeps it, until a size is set over all of it; the
/// decision to reject that change gives it back.
#[test]
fn a_part_of_its_own_size_keeps_it_until_all_of_it_gets_one() {
    let two = sized(40, "x") + &sized(28, "y");
    let mut e = line(&two);
    assert_eq!(drawn(&e).0, [20.0, 14.0]);
    select(&mut e, 0, 7);
    size(&mut e, 30.0);
    assert_eq!(drawn(&e).0, [30.0]);
    assert_eq!(drawn(&reopened(&e)).0, [30.0]);

    let mut e = line(&two);
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, 0, 7);
    size(&mut e, 30.0);
    assert_eq!(drawn(&e).0, [30.0]);
    let evt = apply(&mut e, Command::RejectAllRevisions);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!(drawn(&e).0, [20.0, 14.0]);
    assert_eq!(drawn(&reopened(&e)).0, [20.0, 14.0]);
}

/// Setting the size that is there already is no step.
#[test]
fn the_same_size_again_changes_nothing() {
    let mut e = line(&sized(40, "x"));
    select(&mut e, 2, 5);
    size(&mut e, 20.0);
    assert!(!e.undo.can_undo());
}

/// With the caret in a formula its size is the formula's, what is typed on has
/// it too, and so has the file.
#[test]
fn a_size_chosen_in_a_formula_is_for_all_of_it() {
    let mut e = line(&sized(40, "x"));
    select(&mut e, 5, 5);
    let (direction, extend) = (bridge::MoveDirection::Left, false);
    apply(&mut e, Command::MoveCaret { direction, extend });
    assert!(e.in_equation());
    size(&mut e, 30.0);
    assert!(e.in_equation());
    for text in ["+", "y"] {
        let text = text.to_owned();
        apply(&mut e, Command::InsertText { at: None, text });
    }
    assert_eq!(drawn(&e).0, [30.0]);
    let again = reopened(&e);
    assert_eq!(drawn(&again).0, [30.0]);
    let p = again.undo.current().nth_paragraph(0).unwrap().clone();
    assert_eq!(p.style_at(2).font_size, Some(30.0), "{:?}", p.spans);
}

/// A new equation has the size and colour typed text would have there: of the
/// text beside it, of the words it is made of, or as armed at the caret.
#[test]
fn a_new_equation_is_written_like_the_text() {
    let blank = |text: &str| with_fonts(engine_with(DocumentTree::from_text(text)));
    for (at, name) in [(0, "in front"), (2, "between"), (5, "behind")] {
        let mut e = blank("ab cd");
        select(&mut e, 0, 5);
        size(&mut e, 24.0);
        select(&mut e, at, at);
        equation(&mut e, "x");
        assert_eq!(drawn(&e).0, [24.0], "{name}");
        assert_eq!(drawn(&reopened(&e)).0, [24.0], "{name}");
    }

    let mut e = blank("ab cd");
    select(&mut e, 3, 5);
    size(&mut e, 24.0);
    equation(&mut e, "");
    assert_eq!(drawn(&e).0, [24.0], "the words became the equation");

    for text in ["", "ab"] {
        let mut e = blank(text);
        select(&mut e, text.len() as u32, text.len() as u32);
        attrs(
            &mut e,
            TextAttrsPatch {
                font_size: Some(24.0),
                color: Some(PICKED),
                ..Default::default()
            },
        );
        equation(&mut e, "x");
        assert_eq!(drawn(&e), (vec![24.0], vec![RED]), "{text:?}");
        assert_eq!(drawn(&reopened(&e)), (vec![24.0], vec![RED]), "{text:?}");
    }
}

/// Typing on behind an equation, over one, and in the paragraph after it: in
/// the look the text had before it, in the file too.
#[test]
fn the_text_keeps_its_look_behind_an_equation() {
    let look = |e: &Engine, para: u32, at: u32| {
        let p = e.undo.current().nth_paragraph(para).unwrap().clone();
        let style = p.style_at(at);
        (style.bold, style.font_size, p.text)
    };
    let leave = |e: &mut Engine| {
        let direction = bridge::MoveDirection::OutOfEquation;
        let evt = apply(
            e,
            Command::MoveCaret {
                direction,
                extend: false,
            },
        );
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    };
    let word = |e: &mut Engine, text: &str| {
        let text = text.to_owned();
        let evt = apply(e, Command::InsertText { at: None, text });
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    };
    let wanted = |text: &str| (Some(true), Some(24.0), text.to_owned());
    for text in ["", "ab"] {
        let mut e = with_fonts(engine_with(DocumentTree::from_text(text)));
        let end = text.len() as u32;
        select(&mut e, 0, end);
        attrs(
            &mut e,
            TextAttrsPatch {
                bold: Some(true),
                font_size: Some(24.0),
                ..Default::default()
            },
        );
        if !text.is_empty() {
            select(&mut e, end, end);
        }
        equation(&mut e, "x");
        leave(&mut e);
        word(&mut e, " c");
        let line = format!("{text}\u{FFFC} c");
        assert_eq!(look(&e, 0, end + 4), wanted(&line), "{text:?}");
        assert_eq!(look(&reopened(&e), 0, end + 4), wanted(&line), "{text:?}");
    }

    /* An equation in a paragraph of its own, Enter, and on. */
    let mut e = with_fonts(engine_with(DocumentTree::from_text("")));
    attrs(
        &mut e,
        TextAttrsPatch {
            bold: Some(true),
            font_size: Some(24.0),
            ..Default::default()
        },
    );
    equation(&mut e, "x");
    apply(&mut e, Command::SplitParagraph { at: None });
    equation(&mut e, "y");
    apply(&mut e, Command::SplitParagraph { at: None });
    word(&mut e, "z");
    assert_eq!(drawn(&e).0, [24.0], "both equations");
    assert_eq!(look(&e, 2, 0), wanted("z"));
    let again = reopened(&e);
    assert_eq!(drawn(&again).0, [24.0], "both equations");
    assert_eq!(look(&again, 2, 0), wanted("z"));

    /* Typed over an equation that is selected. */
    let mut e = with_fonts(engine_with(DocumentTree::from_text("ab")));
    select(&mut e, 0, 2);
    attrs(
        &mut e,
        TextAttrsPatch {
            bold: Some(true),
            font_size: Some(24.0),
            ..Default::default()
        },
    );
    select(&mut e, 2, 2);
    equation(&mut e, "x");
    leave(&mut e);
    select(&mut e, 2, 5);
    word(&mut e, "c");
    assert_eq!(look(&e, 0, 2), wanted("abc"));

    /* In a file, where the runs and the formula have bytes of their own. */
    let formula = omml::inline(&omml::run("x"));
    let mut e = open(&format!(
        "<w:p><w:r><w:rPr><w:b/><w:sz w:val=\"48\"/></w:rPr>\
         <w:t xml:space=\"preserve\">a </w:t></w:r>{formula}</w:p>"
    ));
    select(&mut e, 5, 5);
    word(&mut e, " c");
    assert_eq!(look(&e, 0, 6), wanted("a \u{FFFC} c"));
    assert_eq!(look(&reopened(&e), 0, 6), wanted("a \u{FFFC} c"));
}

/// "Automatic" is a choice like any colour: it goes over what the parts say,
/// and the file keeps it, for the style may give the text another one.
#[test]
fn automatic_is_a_colour_the_file_keeps() {
    let red = "<m:r><w:rPr><w:color w:val=\"FF0000\"/></w:rPr><m:t>x</m:t></m:r>";
    let mut e = line(red);
    assert_eq!(drawn(&e).1, [RED]);
    select(&mut e, 2, 5);
    attrs(
        &mut e,
        TextAttrsPatch {
            color: Some(bridge::Color { a: 0, ..PICKED }),
            ..Default::default()
        },
    );
    for e in [&e, &reopened(&e), &reopened(&reopened(&e))] {
        assert_eq!(drawn(e).1, [[0, 0, 0, 255]]);
        let doc = e.undo.current();
        let p = doc.nth_paragraph(0).expect("a paragraph");
        let over = p.style_at(2);
        assert!(
            over.says_color() && over.named_color().is_none(),
            "{over:?}"
        );
    }
}
