//! Issues #1221 / #1223 — a bullet, a number format or a scheme chosen for a
//! list: what it reaches, and that nothing else moves.

use crate::numbering::{ListSynthesisKind, LvlAlign, LvlDef, NumFmt};
use crate::{
    ARABIC_DIGITS, BlockPath, DocumentTree, ListFormat, ListItem, ListMarker, ListMarkerInUse,
    ListReach, ListScheme, LogicalPos, PathStep, SpanStyle,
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

/// The choice made with a bare caret in one paragraph, else with the range
/// selected.
fn chosen(
    d: &DocumentTree,
    range: std::ops::RangeInclusive<u32>,
    f: &ListFormat,
) -> Option<DocumentTree> {
    let reach = if range.start() == range.end() {
        ListReach::List
    } else {
        ListReach::Items
    };
    d.try_set_list_format(&paths(range), f, reach)
}

fn set(d: &DocumentTree, range: std::ops::RangeInclusive<u32>, f: &ListFormat) -> DocumentTree {
    chosen(d, range, f).expect("a change")
}

/// The choice made with some text of one paragraph selected.
fn set_item(d: &DocumentTree, at: u32, f: &ListFormat) -> DocumentTree {
    let changed = d.try_set_list_format(&paths(at..=at), f, ListReach::Items);
    changed.expect("a change")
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
        assert!(chosen(&d, 1..=1, &format).is_none());
        assert!(chosen(&d, 0..=1, &format).is_none());
    }
}

/// Word for the web, measured on 2026-12-24 with `a) b) c) d)`: a selection,
/// however small, takes its items out into a list of their own.
#[test]
fn a_selection_changes_only_its_items() {
    let letters = set(&numbers(4), 0..=0, &number("lowerLetter", "", ")"));
    assert_eq!(markers(&letters), "a) b) c) d)");
    let roman = number("upperRoman", "(", ")");
    let one = set_item(&letters, 1, &roman);
    assert_eq!(markers(&one), "a) (I) b) c)");
    let two = set(&letters, 1..=2, &roman);
    assert_eq!(markers(&two), "a) (I) (II) b)");
    /* The item behind them goes on with their list, not with a third one. */
    assert_eq!(markers(&set_item(&one, 2, &roman)), "a) (I) (II) b)");
    let all = set(&letters, 0..=3, &roman);
    assert_eq!(markers(&all), "(I) (II) (III) (IV)");
    assert_eq!(item(&all, 0).num_id, item(&all, 3).num_id);
    /* What was not chosen names the list it was in. */
    assert_eq!(item(&one, 0), item(&letters, 0));
    assert_eq!(item(&one, 3), item(&letters, 3));
    let bullets = set_item(&letters, 2, &bullet("★"));
    assert_eq!(markers(&bullets), "a) b) ★ c)");
}

#[test]
fn an_item_that_leaves_its_list_keeps_its_level_and_starts_at_one() {
    let mut d = demoted(&demoted(&demoted(&numbers(5), 1), 2), 3);
    d.numbering_mut().start_list_at(1, 0, 7);
    let d = d.with_list_markers_refreshed();
    assert_eq!(markers(&d), "7. a. b. c. 8.");
    let brackets = number("decimal", "", ")");
    let inner = set_item(&d, 2, &brackets);
    assert_eq!(markers(&inner), "7. a. 1) b. 8.");
    assert_eq!(item(&inner, 2).ilvl, 1);
    assert_eq!(level(&inner, 2).indent, level(&d, 2).indent);
    /* On two levels: the outermost gets the marker, as ever, and it counts
    the item the inner one stands in. */
    let outer = set(&d, 3..=4, &brackets);
    assert_eq!(markers(&outer), "7. a. b. a. 2)");
    let outline = set(&d, 3..=4, &ListFormat::Scheme(ListScheme::Outline));
    assert_eq!(markers(&outline), "7. a. b. 1.1. 2.");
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
    assert_eq!(markers(&mixed), "1) i. ii. iii.");
    let mixed = set(&d, 0..=3, &number("lowerRoman", "", "."));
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
    assert!(chosen(&d, 0..=0, &bullet("•")).is_none());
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
        (ListScheme::Outline, "1. 1.1. 1.1.1. 2. 3."),
        (ListScheme::Brackets, "1) a) i) 2) 3)"),
        (ListScheme::Signs, "❖ ➢ ▪ ❖ ❖"),
        (ListScheme::ArabicOutline, "١. ١.١. ١.١.١. ٢. ٣."),
        (ListScheme::Arabic, "١) أ) (١) ٢) ٣)"),
    ] {
        let format = ListFormat::Scheme(scheme);
        let changed = set(&d, 2..=2, &format);
        assert_eq!(markers(&changed), shown);
        let num_id = item(&changed, 0).num_id;
        let shown = ListScheme::of(|ilvl| changed.numbering.level_for(num_id, ilvl));
        assert_eq!(shown, Some(scheme));
        assert!(chosen(&changed, 0..=4, &format).is_none());
        assert_eq!(markers(&set(&doc(2), 0..=0, &format)).split(' ').count(), 2);
    }
    let own = |ilvl| d.numbering.level_for(item(&d, 0).num_id, ilvl);
    assert_eq!(ListScheme::of(own), None, "the list button's");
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
    /* Word's hollow bullet. */
    let hollow = LvlDef {
        num_fmt: NumFmt::Bullet,
        lvl_text: "o".into(),
        marker_font: Some("Courier New".into()),
        ..LvlDef::default()
    };
    let shown = ListMarker::of(&hollow).map(ListFormat::Marker);
    assert_eq!(shown, Some(bullet("◦")));
    let outline = ListScheme::Outline.levels();
    assert!(ListMarker::of(&outline[0]).is_some());
    assert_eq!(ListMarker::of(&outline[1]), None);
}

#[test]
fn the_formats_a_document_uses() {
    let marker = |f: ListFormat| match f {
        ListFormat::Marker(m) => m,
        ListFormat::Scheme(_) => unreachable!(),
    };
    let d = demoted(&demoted(&numbers(6), 1), 2);
    let d = set_item(&d, 3, &bullet("✓"));
    let d = set(&d, 5..=5, &number("upperLetter", "", "."));
    assert_eq!(markers(&d), "A. a. b. ✓ B. C.");
    let shown = [
        (marker(number("upperLetter", "", ".")), "A. B. C."),
        (marker(number("lowerLetter", "", ".")), "a. b. c."),
        (marker(bullet("✓")), "✓ ✓ ✓"),
    ];
    let shown = shown.map(|(marker, first)| ListMarkerInUse {
        marker,
        first: first.split(' ').map(str::to_owned).collect(),
    });
    assert_eq!(d.list_markers_in_use(30), shown);
    assert_eq!(d.list_markers_in_use(2), shown[..2]);
    assert!(doc(2).list_markers_in_use(30).is_empty());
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
    let d = d
        .try_set_list_format(&all, &letters, ListReach::Items)
        .expect("a list");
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
    let arabic = number("arabicAlpha", "", ".");
    let whole = d.try_set_list_format(&all[2..], &arabic, ListReach::List);
    assert_eq!(read(&whole.expect("a change")), "أ. ب. ت.");
    let one = d.try_set_list_format(&all[1..2], &arabic, ListReach::Items);
    assert_eq!(read(&one.expect("a change")), "a) أ. b)");
}
