//! The list button in Arabic text: `١.` with `أ.` below it, from the first press
//! and with the first letter typed (the owner's choice, 2026-12-25).

use crate::numbering::ListSynthesisKind::{self, Bullet, Number};
use crate::numbering::{LvlDef, NumFmt, stock_levels_for};
use crate::{
    BlockPath, DocumentTree, Lang, ListFormat, ListMarker, ListReach, LogicalPos, SpanStyle,
    TextDirection,
};
use TextDirection::{Ltr, Rtl};

const ARABIC: &str = "بند";
const HEBREW: &str = "סעיף";
const PERSIAN: &str = "بند یک";

fn top(at: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(at), 0)
}

fn lines(texts: &[&str], direction: TextDirection) -> DocumentTree {
    let doc = DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()));
    doc.set_direction(top(0), top(texts.len() as u32 - 1), direction)
}

fn pressed(d: &DocumentTree, from: u32, to: u32, kind: ListSynthesisKind) -> DocumentTree {
    d.toggle_list_on_range(top(from), top(to), kind)
}

fn markers(d: &DocumentTree) -> String {
    let shown = d.blocks.iter().map(|b| {
        let p = b.as_paragraph().expect("a paragraph");
        p.resolved_marker.clone().unwrap_or_else(|| "|".into())
    });
    shown.collect::<Vec<_>>().join(" ")
}

fn levels(d: &DocumentTree, at: usize) -> Vec<LvlDef> {
    let p = d.blocks[at].as_paragraph().expect("a paragraph");
    let num = p.list_item.expect("a list item").num_id;
    let level = |l| d.numbering.level_for(num, l).expect("a level").clone();
    (0..9).map(level).collect()
}

#[test]
fn an_arabic_list_counts_in_its_digits_on_every_level() {
    let d = pressed(&lines(&[ARABIC; 3], Rtl), 0, 2, Number);
    assert_eq!(markers(&d), "١. ٢. ٣.");
    let below = d.change_list_level_on_range(top(1), top(1), 1);
    assert_eq!(markers(&below), "١. أ. ٢.");
    let nine = lines(&[ARABIC; 9], Rtl);
    let nine = (0..9).fold(pressed(&nine, 0, 8, Number), |d, at| {
        (0..at).fold(d, |d, _| d.change_list_level_on_range(top(at), top(at), 1))
    });
    assert_eq!(markers(&nine), "١. أ. ١) أ) (١) (أ) ١ - أ - ١)");
    /* The same list as from the first cell of the menu. */
    let cell = ListFormat::Marker(ListMarker::of_button(Number, true));
    let paths: Vec<_> = (0..3).map(BlockPath::top).collect();
    let chosen = lines(&[ARABIC; 3], Rtl).try_set_list_format(&paths, &cell, ListReach::Items);
    assert_eq!(levels(&chosen.expect("a list"), 0), levels(&d, 0));
    /* Bullets are the same everywhere. */
    let dots = pressed(&lines(&[ARABIC; 2], Rtl), 0, 1, Bullet);
    assert_eq!(markers(&dots), "• •");
}

#[test]
fn what_the_button_makes_of_other_text_is_as_it_was() {
    for kind in [Bullet, Number] {
        let levels = ListMarker::of_button(kind, false).levels();
        assert_eq!(levels, stock_levels_for(kind));
    }
}

/// Whether a line is Arabic: its direction, then its letters, then those of the
/// text in front of it.
#[test]
fn which_lines_are_arabic() {
    for (what, texts, direction, shown) in [
        ("Arabic", vec![ARABIC], Rtl, "١."),
        ("a Latin word first", vec!["Word هو برنامج"], Rtl, "١."),
        ("from the left", vec![ARABIC], Ltr, "1."),
        ("Hebrew", vec![HEBREW], Rtl, "1."),
        ("no letter at all", vec![""], Rtl, "١."),
        (
            "empty behind Arabic",
            vec![HEBREW, ARABIC, "12", ""],
            Rtl,
            "١.",
        ),
        (
            "empty behind Hebrew",
            vec![ARABIC, HEBREW, "12", ""],
            Rtl,
            "1.",
        ),
        ("empty in front of Hebrew", vec!["", HEBREW], Rtl, "١."),
    ] {
        let at = match texts.first() {
            Some(&"") => 0,
            _ => texts.len() as u32 - 1,
        };
        let d = pressed(&lines(&texts, direction), at, at, Number);
        let p = d.blocks[at as usize].as_paragraph().expect("a paragraph");
        assert_eq!(p.resolved_marker.as_deref(), Some(shown), "{what}");
    }
}

/// Of several lines the first with text decides.
#[test]
fn an_empty_line_in_front_decides_nothing() {
    let mut d = lines(&["", ARABIC, ARABIC], Rtl);
    d = d.set_direction(top(0), top(0), Ltr);
    assert_eq!(markers(&pressed(&d, 0, 2, Number)), "١. ٢. ٣.");
    let latin = lines(&["Items", ARABIC], Rtl).set_direction(top(0), top(0), Ltr);
    assert_eq!(markers(&pressed(&latin, 0, 1, Number)), "1. 2.");
}

/// A language that says it is another's: its digits are not these.
#[test]
fn text_in_another_language_of_the_script_keeps_the_numbers_it_had() {
    for (tag, shown) in [("ar-EG", "١."), ("fa-IR", "1."), ("he-IL", "1.")] {
        let mut d = lines(&[PERSIAN], Rtl);
        d.style_run_defaults.lang = SpanStyle {
            lang: Some(Box::new(Lang {
                bidi: Some(tag.into()),
                ..Lang::default()
            })),
            ..SpanStyle::default()
        }
        .lang;
        assert_eq!(markers(&pressed(&d, 0, 0, Number)), shown, "{tag}");
    }
}

/// Below the first level the button changes that level (issue #1478).
#[test]
fn steps_under_an_arabic_point() {
    let d = pressed(&lines(&[ARABIC; 4], Rtl), 0, 3, Bullet);
    let d = d.change_list_level_on_range(top(1), top(2), 1);
    let paths = [BlockPath::top(1)];
    assert!(d.list_button_changes_list(&paths, Number));
    let format = ListFormat::Marker(d.button_marker(&paths, Number));
    let steps = d.try_set_list_format(&paths, &format, ListReach::List);
    assert_eq!(markers(&steps.expect("a change")), "• ١. ٢. •");
    /* Two levels at once: the deeper one is Arabic too. */
    let d = d.change_list_level_on_range(top(2), top(2), 1);
    let both = [BlockPath::top(1), BlockPath::top(2)];
    let steps = d.try_set_list_format(&both, &format, ListReach::Items);
    assert_eq!(markers(&steps.expect("a change")), "• ١. ١) •");
}

/// The button pressed on the empty line of a new document, then the text: the
/// first letter turns the line, and its number with it.
#[test]
fn a_list_just_begun_turns_with_its_line() {
    let begun = pressed(&lines(&[""], Ltr), 0, 0, Number);
    assert_eq!(markers(&begun), "1.");
    let typed = begun.insert_text(top(0), ARABIC);
    let turned = typed.set_direction(top(0), top(0), Rtl);
    assert_eq!(markers(&turned), "١.");
    let arabic = pressed(&lines(&[ARABIC], Rtl), 0, 0, Number);
    assert_eq!(levels(&turned, 0), levels(&arabic, 0), "the same list");
    /* And back. */
    let back = turned.set_direction(top(0), top(0), Ltr);
    assert_eq!(markers(&back), "1.");
    assert_eq!(levels(&back, 0), levels(&begun, 0));
    /* Hebrew runs from the right as well. */
    let hebrew = begun.insert_text(top(0), HEBREW);
    assert_eq!(markers(&hebrew.set_direction(top(0), top(0), Rtl)), "1.");
    /* So do several lines pasted at once. */
    let many = pressed(&lines(&[ARABIC; 3], Ltr), 0, 2, Number);
    assert_eq!(markers(&many), "1. 2. 3.");
    assert_eq!(
        markers(&many.set_direction(top(0), top(2), Rtl)),
        "١. ٢. ٣."
    );
}

#[test]
fn where_its_numbers_begin_and_stand_stays() {
    let mut d = pressed(&lines(&["", ""], Ltr), 0, 0, Number);
    let num = d.blocks[0].as_paragraph().and_then(|p| p.list_item);
    let num = num.expect("an item").num_id;
    d.numbering_mut().start_list_at(num, 0, 5);
    assert!(d.numbering_mut().shift_list_indent(num, 0, 1));
    let was: Vec<i32> = levels(&d, 0).iter().map(|l| l.indent.start_twips).collect();
    let d = d.insert_text(top(0), ARABIC);
    let turned = d.set_direction(top(0), top(0), Rtl);
    assert_eq!(markers(&turned), "٥. |");
    let now = levels(&turned, 0);
    assert_eq!(
        now.iter().map(|l| l.indent.start_twips).collect::<Vec<_>>(),
        was
    );
    assert_eq!(now[1].lvl_text, "%2.");
    assert_eq!(now[1].num_fmt, NumFmt::Other("arabicAlpha".into()));
}

/// What somebody chose, and what other items count with, stays.
#[test]
fn any_other_list_stays_as_it_is() {
    let two = pressed(&lines(&["One", ""], Ltr), 0, 1, Number);
    let one = two.insert_text(top(1), ARABIC);
    let one = one.set_direction(top(1), top(1), Rtl);
    assert_eq!(markers(&one), "1. 2.", "an item beside it");
    /* Its restart shares the definition. */
    let apart = two.restart_numbering_at(&BlockPath::top(1));
    let apart = apart.expect("a restart").insert_text(top(1), ARABIC);
    let apart = apart.set_direction(top(1), top(1), Rtl);
    assert_eq!(markers(&apart), "1. 1.", "one definition");

    let begun = pressed(&lines(&[""], Ltr), 0, 0, Number);
    let path = [BlockPath::top(0)];
    for (format, shown) in [
        (ListMarker::number(NumFmt::LowerLetter, ")"), "a)"),
        (ListMarker::Bullet { text: "★".into() }, "★"),
    ] {
        let chosen = begun.try_set_list_format(&path, &ListFormat::Marker(format), ListReach::List);
        let typed = chosen.expect("a change").insert_text(top(0), ARABIC);
        assert_eq!(markers(&typed.set_direction(top(0), top(0), Rtl)), shown);
    }
}
