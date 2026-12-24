//! Issues #1221 / #1223 — a bullet, a number format or a scheme chosen for a
//! list: what it reaches, and that nothing else moves.

use crate::numbering::{ListSynthesisKind, LvlAlign, LvlDef, NumFmt};
use crate::{
    ARABIC_DIGITS, BlockPath, DocumentTree, ListFormat, ListItem, ListMarker, ListScheme,
    LogicalPos, PathStep, SpanStyle,
};

fn top(at: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(at), 0)
}

fn paths(range: std::ops::RangeInclusive<u32>) -> Vec<BlockPath> {
    range.map(BlockPath::top).collect()
}

fn doc(n: usize) -> DocumentTree {
    DocumentTree::from_paragraphs((0..n).map(|i| format!("text {i}")))
}

/// `n` items of a numbered list.
fn numbers(n: u32) -> DocumentTree {
    doc(n as usize).toggle_list_on_range(top(0), top(n - 1), ListSynthesisKind::Number)
}

fn demoted(d: &DocumentTree, at: u32) -> DocumentTree {
    d.change_list_level_on_range(top(at), top(at), 1)
}

fn markers(d: &DocumentTree) -> String {
    let marker = |i: usize| {
        let p = d.blocks[i].as_paragraph()?;
        p.resolved_marker.clone()
    };
    let all: Vec<String> = (0..d.blocks.len())
        .map(|i| marker(i).unwrap_or_else(|| "|".into()))
        .collect();
    all.join(" ")
}

fn item(d: &DocumentTree, at: usize) -> ListItem {
    let p = d.blocks[at].as_paragraph().expect("a paragraph");
    p.list_item.expect("a list item")
}

fn level(d: &DocumentTree, at: usize) -> &LvlDef {
    let ListItem { num_id, ilvl } = item(d, at);
    d.numbering.level_for(num_id, ilvl).expect("a level")
}

fn number(format: &str, before: &str, after: &str) -> ListFormat {
    ListFormat::Marker(ListMarker::Number {
        format: match format {
            "digits" => NumFmt::Custom(ARABIC_DIGITS.into()),
            token => NumFmt::from_token(token),
        },
        before: before.into(),
        after: after.into(),
    })
}

fn bullet(text: &str) -> ListFormat {
    ListFormat::Marker(ListMarker::Bullet { text: text.into() })
}

fn set(d: &DocumentTree, range: std::ops::RangeInclusive<u32>, f: &ListFormat) -> DocumentTree {
    d.try_set_list_format(&paths(range), f).expect("a change")
}

#[test]
fn plain_paragraphs_become_a_list_in_the_format() {
    for (format, shown) in [
        (number("decimal", "", ")"), "1) 2) 3)"),
        (number("decimal", "(", ")"), "(1) (2) (3)"),
        (number("upperLetter", "", "."), "A. B. C."),
        (number("lowerLetter", "", ")"), "a) b) c)"),
        (number("upperRoman", "", "."), "I. II. III."),
        (number("lowerRoman", "", "."), "i. ii. iii."),
        (number("digits", "", "."), "١. ٢. ٣."),
        (number("arabicAlpha", "", "."), "أ. ب. ت."),
        (number("arabicAlpha", "", " -"), "أ - ب - ت -"),
        (number("arabicAbjad", "", "."), "أ. ب. ج."),
        (bullet("✓"), "✓ ✓ ✓"),
    ] {
        let d = set(&doc(3), 0..=2, &format);
        assert_eq!(markers(&d), shown);
        assert_eq!(
            d.blocks[0].as_paragraph().and_then(|p| p.style_id.clone()),
            Some("ListParagraph".into()),
            "as the list button does it"
        );
        assert!(d.try_set_list_format(&paths(1..=1), &format).is_none());
    }
}

#[test]
fn the_whole_list_changes_on_the_level_of_the_caret() {
    let d = demoted(&demoted(&numbers(5), 1), 2);
    assert_eq!(markers(&d), "1. a. b. 2. 3.");
    let outer = set(&d, 3..=3, &number("upperRoman", "", "."));
    assert_eq!(markers(&outer), "I. a. b. II. III.");
    let inner = set(&outer, 2..=2, &number("decimal", "", ")"));
    assert_eq!(markers(&inner), "I. 1) 2) II. III.");
    let all: Vec<u32> = (0..5).map(|at| item(&inner, at).num_id).collect();
    assert!(all.iter().all(|n| *n == all[0]), "still one list: {all:?}");
    /* New items go on in it. */
    let more = inner.toggle_list_on_range(top(4), top(4), ListSynthesisKind::Number);
    assert_eq!(markers(&more), markers(&inner));
}

#[test]
fn another_list_over_the_same_definition_stays_as_it_is() {
    let d = numbers(4);
    let d = d.restart_numbering_at(&BlockPath::top(2)).expect("restart");
    assert_eq!(markers(&d), "1. 2. 1. 2.");
    let first = set(&d, 0..=0, &number("lowerLetter", "", ")"));
    assert_eq!(markers(&first), "a) b) 1. 2.");
    let second = set(&d, 3..=3, &number("lowerLetter", "", ")"));
    assert_eq!(markers(&second), "1. 2. a) b)", "it starts where it did");
    /* Bullets share one definition. */
    let d = doc(3).toggle_list_on_range(top(0), top(0), ListSynthesisKind::Bullet);
    let d = d.toggle_list_on_range(top(2), top(2), ListSynthesisKind::Bullet);
    assert_eq!(markers(&set(&d, 2..=2, &bullet("–"))), "• | –");
}

#[test]
fn a_paragraph_behind_a_list_in_the_format_goes_on_with_it() {
    let brackets = number("decimal", "", ")");
    let d = set(&doc(4), 0..=1, &brackets);
    assert_eq!(markers(&set(&d, 2..=3, &brackets)), "1) 2) 3) 4)");
    let other = set(&d, 2..=3, &number("lowerLetter", "", ")"));
    assert_eq!(markers(&other), "1) 2) a) b)");
    /* Items and text together are one list. */
    let mixed = set(&d, 1..=3, &number("lowerRoman", "", "."));
    assert_eq!(markers(&mixed), "i. ii. iii. iv.");
    /* The list button too goes on with the list in front of the caret. */
    let on = d.toggle_list_on_range(top(2), top(2), ListSynthesisKind::Number);
    assert_eq!(markers(&on), "1) 2) 3) |");
}

/// The outermost of the selected items gets the marker; the ones inside it
/// go along when the list turns from numbers to bullets or back.
#[test]
fn a_selection_over_several_levels() {
    let d = demoted(&numbers(3), 1);
    let brackets = set(&d, 0..=2, &number("decimal", "", ")"));
    assert_eq!(markers(&brackets), "1) a. 2)");
    let bullets = set(&d, 0..=2, &bullet("✓"));
    assert_eq!(markers(&bullets), "✓ ◦ ✓");
    let back = set(&bullets, 0..=2, &number("decimal", "", "."));
    assert_eq!(markers(&back), "1. a. 2.");
}

#[test]
fn a_roman_number_grows_away_from_the_text() {
    let place = |d: &DocumentTree| {
        let l = level(d, 0);
        (l.align, l.indent.start_twips, l.indent.hanging_twips)
    };
    let d = numbers(2);
    assert_eq!(place(&d), (LvlAlign::Start, 720, 360));
    let roman = set(&d, 0..=0, &number("lowerRoman", "", "."));
    assert_eq!(place(&roman), (LvlAlign::End, 720, 180));
    let back = set(&roman, 0..=0, &number("decimal", "", "."));
    assert_eq!(place(&back), place(&d));
    /* A place of the document's own stays. */
    let mut own = d.clone();
    for l in own.numbering_mut().levels_mut() {
        l.indent.set_hanging(500);
    }
    let own = set(&own, 0..=0, &number("lowerRoman", "", "."));
    assert_eq!(place(&own), (LvlAlign::Start, 720, 500));
}

/// Word's own bullet is a code of the Symbol font: it is the same bullet, and
/// the font does not stay behind for another marker.
#[test]
fn a_bullet_of_words_symbol_font() {
    let mut d = doc(2).toggle_list_on_range(top(0), top(1), ListSynthesisKind::Bullet);
    for l in d.numbering_mut().levels_mut().filter(|l| l.ilvl == 0) {
        l.lvl_text = "\u{f0b7}".into();
        l.marker_font = Some("Symbol".into());
        l.marker_style = Some(Box::new(SpanStyle {
            raw_font_family: Some("Symbol".into()),
            color: Some([200, 0, 0, 255]),
            ..SpanStyle::default()
        }));
    }
    let d = d.with_list_markers_refreshed();
    assert_eq!(markers(&d), "• •");
    assert!(d.try_set_list_format(&paths(0..=0), &bullet("•")).is_none());
    let d = set(&d, 0..=0, &number("decimal", "", "."));
    assert_eq!(markers(&d), "1. 2.");
    let level = level(&d, 0);
    assert_eq!(level.marker_font, None);
    let look = level.marker_style.as_deref().expect("its colour stays");
    assert_eq!(look.raw_font_family, None);
    assert_eq!(look.color, Some([200, 0, 0, 255]));
}

#[test]
fn a_scheme_changes_every_level_and_no_item_its_level() {
    let d = demoted(&demoted(&demoted(&numbers(5), 1), 2), 2);
    assert_eq!(markers(&d), "1. a. i. 2. 3.");
    for (scheme, shown) in [
        (ListScheme::Brackets, "1) a) i) 2) 3)"),
        (ListScheme::Outline, "1 1.1 1.1.1 2 3"),
        (ListScheme::Roman, "I. A. 1. II. III."),
        (ListScheme::Arabic, "١. أ. ١) ٢. ٣."),
        (ListScheme::ArabicOutline, "١ ١.١ ١.١.١ ٢ ٣"),
    ] {
        let format = ListFormat::Scheme(scheme);
        let changed = set(&d, 2..=2, &format);
        assert_eq!(markers(&changed), shown);
        let num_id = item(&changed, 0).num_id;
        let shown = ListScheme::of(|ilvl| changed.numbering.level_for(num_id, ilvl));
        assert_eq!(shown, Some(scheme));
        assert!(
            changed
                .try_set_list_format(&paths(0..=4), &format)
                .is_none()
        );
        let back = set(&changed, 0..=0, &ListFormat::Scheme(ListScheme::Letters));
        assert_eq!(markers(&back), markers(&d));
        assert_eq!(markers(&set(&doc(2), 0..=0, &format)).split(' ').count(), 2);
    }
    let letters = ListFormat::Scheme(ListScheme::Letters);
    assert!(d.try_set_list_format(&paths(0..=0), &letters).is_none());
}

/// Every number of the scheme has room in front of the text, also with two
/// digits on each level.
#[test]
fn the_places_of_a_scheme() {
    for scheme in ListScheme::ALL {
        let levels = scheme.levels();
        assert_eq!(levels.len(), 9);
        for (ilvl, l) in (0..).zip(&levels) {
            assert_eq!(l.ilvl, ilvl);
            let hanging = l.indent.hanging_twips;
            assert!(hanging > 0 && l.indent.start_twips >= hanging, "{l:?}");
        }
        assert!(
            levels
                .windows(2)
                .all(|l| l[0].indent.start_twips < l[1].indent.start_twips)
        );
    }
}

#[test]
fn what_a_level_shows_is_read_back() {
    for format in [
        number("decimal", "(", ")"),
        number("digits", "", "."),
        number("arabicAlpha", "", " -"),
        bullet("➤"),
    ] {
        let d = set(&doc(1), 0..=0, &format);
        let shown = ListMarker::of(level(&d, 0)).map(ListFormat::Marker);
        assert_eq!(shown, Some(format));
    }
    let outline = ListScheme::Outline.levels();
    assert!(ListMarker::of(&outline[0]).is_some());
    assert_eq!(ListMarker::of(&outline[1]), None);
}

/// Items in table cells belong to the list like any other.
#[test]
fn a_list_that_goes_through_a_table() {
    let d = doc(2).insert_table(BlockPath::top(1), 1, 2);
    let table = d.blocks.iter().position(|b| b.as_table().is_some());
    let table = table.expect("a table") as u32;
    let cell = |col| BlockPath {
        steps: vec![
            PathStep::Block(table),
            PathStep::Cell { row: 0, col },
            PathStep::Block(0),
        ],
    };
    let all: Vec<BlockPath> = vec![BlockPath::top(0), cell(0), cell(1)];
    let letters = number("lowerLetter", "", ")");
    let d = d.try_set_list_format(&all, &letters).expect("a list");
    let shown = |d: &DocumentTree, path: &BlockPath| {
        let p = d.paragraph_at_path(path).expect("a paragraph");
        p.resolved_marker.clone().unwrap_or_default()
    };
    let read = |d: &DocumentTree| {
        all.iter()
            .map(|p| shown(d, p))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(read(&d), "a) b) c)");
    let d = d
        .try_set_list_format(&all[2..], &number("arabicAlpha", "", "."))
        .expect("a change");
    assert_eq!(read(&d), "أ. ب. ت.");
}
