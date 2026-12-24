//! Issue #1224 — headings that number themselves: which numbers they show,
//! that the ones to come have theirs, and what the list keys and the list
//! menus do to them.

use crate::numbering::{ListSynthesisKind, LvlSuffix, NumFmt};
use crate::{
    ARABIC_DIGITS, Block, BlockPath, DocumentTree, HeadingNumbering, HeadingNumbers, InlineKind,
    InlineObject, ListFormat, ListMarker, ListReach, ListScheme, LogicalPos, NoteStory, NumPr,
    Paragraph, ReviewStamp, TextBoxStory,
};

fn top(at: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(at), 0)
}

/// A paragraph per letter: a digit is a heading of that level, anything else
/// ordinary text.
fn doc(levels: &str) -> DocumentTree {
    let mut out = DocumentTree::from_paragraphs(levels.chars().map(|c| format!("text {c}")));
    for (at, level) in (0..).zip(levels.chars()) {
        if level.is_ascii_digit() {
            out = heading(&out, at, level);
        }
    }
    out
}

fn heading(d: &DocumentTree, at: u32, level: char) -> DocumentTree {
    d.set_paragraph_style(top(at), top(at), Some(format!("Heading{level}")))
}

fn numbers(word: &str) -> HeadingNumbers {
    HeadingNumbers {
        word: word.into(),
        arabic_digits: false,
    }
}

fn numbered(d: &DocumentTree, how: &HeadingNumbers) -> DocumentTree {
    let out = d.try_set_heading_numbers(Some(how)).expect("a change");
    assert_eq!(
        out.heading_numbering(),
        HeadingNumbering::Own(how.clone()),
        "it says what was chosen"
    );
    assert!(out.try_set_heading_numbers(Some(how)).is_none(), "twice");
    out
}

fn paragraph(d: &DocumentTree, at: usize) -> &Paragraph {
    d.blocks[at].as_paragraph().expect("a paragraph")
}

fn markers(d: &DocumentTree) -> String {
    let marker = |i: usize| paragraph(d, i).resolved_marker.clone();
    let all: Vec<String> = (0..d.blocks.len())
        .map(|i| marker(i).unwrap_or_else(|| "|".into()))
        .collect();
    all.join(" ")
}

fn styles(d: &DocumentTree) -> String {
    let style = |i: usize| paragraph(d, i).style_id.clone().unwrap_or_default();
    let all: Vec<String> = (0..d.blocks.len())
        .map(|i| style(i).replace("Heading", ""))
        .collect();
    all.join(" ")
}

#[test]
fn every_heading_has_its_number_and_the_next_one_too() {
    let plain = doc("1t2312");
    assert_eq!(plain.heading_numbering(), HeadingNumbering::Off);
    assert!(plain.try_set_heading_numbers(None).is_none());

    let d = numbered(&plain, &numbers(""));
    assert_eq!(markers(&d), "1 | 1.1 1.1.1 2 2.1");
    /* Said by the styles, not on the headings. */
    for block in &d.blocks {
        let p = block.as_paragraph().expect("a paragraph");
        assert_eq!(p.direct_list_binding(), None);
    }
    let shown = paragraph(&d, 3).shown_indent();
    assert_eq!((shown.start_twips, shown.hanging_twips), (720, 720));
    /* A level nobody has used yet: the ones it skips begin, as in Word. And
    the paragraph made a heading now. */
    assert_eq!(markers(&heading(&d, 1, '4')), "1 1.1.1.1 1.2 1.2.1 2 2.1");
    assert_eq!(markers(&heading(&d, 1, '1')), "1 2 2.1 2.1.1 3 3.1");

    let off = d.try_set_heading_numbers(None).expect("a change");
    assert_eq!(markers(&off), "| | | | | |");
    assert_eq!(off.heading_numbering(), HeadingNumbering::Off);
    assert_eq!(off.blocks.len(), plain.blocks.len());
    for at in 0..off.blocks.len() {
        assert_eq!(paragraph(&off, at).props, paragraph(&plain, at).props);
    }
}

#[test]
fn a_word_in_front_of_the_first_level() {
    let plain = doc("1212");
    let d = numbered(&plain, &numbers("Chapter"));
    assert_eq!(markers(&d), "Chapter 1|1.1|Chapter 2|2.1".replace('|', " "));
    let level = |ilvl| {
        let num_id = paragraph(&d, 0).list_item.expect("an item").num_id;
        d.numbering.level_for(num_id, ilvl).expect("a level")
    };
    assert_eq!(level(0).suffix, LvlSuffix::Space);
    assert_eq!(level(0).style.as_deref(), Some("Heading1"));
    assert_eq!(level(8).style.as_deref(), Some("Heading9"));
    assert_eq!(paragraph(&d, 0).shown_indent().start_twips, 0);

    let arabic = HeadingNumbers {
        word: "الفصل".into(),
        arabic_digits: true,
    };
    let d = numbered(&d, &arabic);
    assert_eq!(markers(&d), "الفصل ١ ١.١ الفصل ٢ ٢.١");
    /* No level of the old numbers names a heading any more. */
    let linked = d.numbering.levels_anywhere().filter(|l| l.style.is_some());
    assert_eq!(linked.count(), 9);
}

#[test]
fn one_heading_without_a_number_stays_without() {
    let d = numbered(&doc("112"), &numbers(""));
    let d = d.clear_list_item_on_range(top(0), top(0));
    assert_eq!(markers(&d), "| 1 1.1");
    let d = numbered(&d, &numbers("Chapter"));
    assert_eq!(markers(&d), "| Chapter 1 1.1");
    /* The list button gives it its place among the headings back. */
    let d = d.toggle_list_on_range(top(0), top(0), ListSynthesisKind::Number);
    assert_eq!(markers(&d), "Chapter 1 Chapter 2 2.1");
}

#[test]
fn a_heading_in_a_list_of_its_own_goes_over() {
    let d = doc("1t1").toggle_list_on_range(top(0), top(2), ListSynthesisKind::Number);
    assert_eq!(markers(&d), "1. 2. 3.");
    let d = numbered(&d, &numbers(""));
    assert_eq!(markers(&d), "1 1. 2", "text keeps its list");
    let bullets = d.toggle_list_on_range(top(2), top(2), ListSynthesisKind::Bullet);
    assert_eq!(markers(&bullets), "1 1. •");
    let off = bullets.try_set_heading_numbers(None).expect("a change");
    assert_eq!(markers(&off), "| 1. •", "a bullet somebody chose stays");
}

#[test]
fn the_title_of_the_contents_has_no_number() {
    let mut plain = doc("11");
    let title = crate::ParagraphStyle {
        id: "TOCHeading".into(),
        name: "TOC Heading".into(),
        based_on: Some("Heading1".into()),
        para: crate::ParaProperties {
            outline_level: Some(9),
            ..Default::default()
        },
        ..Default::default()
    };
    let section = crate::ParagraphStyle {
        id: "Part".into(),
        name: "Part".into(),
        based_on: Some("Heading1".into()),
        ..Default::default()
    };
    plain.styles.insert(title.id.clone(), title);
    plain.styles.insert(section.id.clone(), section);
    let with = |d: &DocumentTree, id: &str| d.set_paragraph_style(top(0), top(0), Some(id.into()));
    let d = numbered(&with(&plain, "TOCHeading"), &numbers(""));
    assert_eq!(markers(&d), "| 1");
    assert_eq!(d.styles["TOCHeading"].para.list_item, Some(NumPr::NO_LIST));
    let d = numbered(&with(&plain, "Part"), &numbers(""));
    assert_eq!(markers(&d), "1 2", "a heading of another name has one");
}

#[test]
fn a_level_key_gives_the_heading_the_next_style() {
    let d = numbered(&doc("1121t"), &numbers(""));
    assert_eq!(markers(&d), "1 2 2.1 3 |");
    let step =
        |d: &DocumentTree, at: u32, by: i8| d.try_change_list_level_on_range(top(at), top(at), by);
    let deeper = step(&d, 1, 1).expect("a change");
    assert_eq!(markers(&deeper), "1 1.1 1.2 2 |");
    assert_eq!(styles(&deeper), "1 2 2 1 ");
    assert_eq!(paragraph(&deeper, 1).direct_list_binding(), None);
    assert_eq!(paragraph(&deeper, 1).props, paragraph(&deeper, 2).props);
    let back = step(&deeper, 2, -1).expect("a change");
    assert_eq!(markers(&back), "1 1.1 2 3 |");
    assert!(step(&d, 0, -1).is_none(), "nothing above Heading 1");
    assert!(step(&heading(&d, 0, '9'), 0, 1).is_none());

    /* The first one too: a list would move as a whole. */
    let first = BlockPath::top(0);
    assert!(d.is_first_list_item(&first) && !d.level_key_moves_list(&first));
    let stepped = d.try_step_indent(top(0), top(0), true).expect("a change");
    assert_eq!(styles(&stepped), "2 1 2 1 ");
    assert_eq!(stepped.numbering, d.numbering);
    /* Several at once, each one level. */
    let all = d.try_step_indent(top(0), top(3), true).expect("a change");
    assert_eq!(styles(&all), "2 2 3 2 ");

    /* An item in a list of its own is no matter of its style. */
    let own = doc("1t").toggle_list_on_range(top(0), top(1), ListSynthesisKind::Number);
    let deeper = step(&own, 1, 1).expect("a change");
    assert_eq!(markers(&deeper), "1. a.");
}

#[test]
fn a_heading_that_names_its_list_itself_takes_the_style_too() {
    let d = numbered(&doc("112"), &numbers(""));
    let item = paragraph(&d, 1).list_item.expect("an item");
    let mut blocks = d.blocks.clone();
    let mut p = paragraph(&d, 1).clone();
    p.direct_overrides.list_item = Some(item.into());
    p.props.list_item = Some(item.into());
    blocks.set(1, Block::Paragraph(p));
    let d = DocumentTree { blocks, ..d };
    let deeper = d.try_change_list_level_on_range(top(1), top(1), 1);
    let deeper = deeper.expect("a change");
    assert_eq!(styles(&deeper), "1 2 2");
    assert_eq!(markers(&deeper), "1 1.1 1.2");
    assert_eq!(paragraph(&deeper, 1).direct_list_binding(), None);
}

#[test]
fn a_format_chosen_at_a_heading_is_the_one_of_all() {
    let d = numbered(&doc("1212t"), &numbers(""));
    let roman = ListFormat::Marker(ListMarker::number(NumFmt::UpperRoman, "."));
    let choose = |d: &DocumentTree, at, f: &ListFormat, reach| {
        d.try_set_list_format(&[BlockPath::top(at)], f, reach)
            .expect("a change")
    };
    let chosen = choose(&d, 2, &roman, ListReach::List);
    assert_eq!(markers(&chosen), "I. I.1 II. II.1 |");
    assert_eq!(chosen.heading_numbering(), HeadingNumbering::Other);
    assert_eq!(paragraph(&chosen, 0).direct_list_binding(), None);
    /* The heading made next is one of them, and a level key works on. */
    let next = heading(&chosen, 4, '1');
    assert_eq!(markers(&next), "I. I.1 II. II.1 III.");
    let deeper = next.change_list_level_on_range(top(4), top(4), 1);
    assert_eq!(markers(&deeper), "I. I.1 II. II.1 II.2");

    let scheme = ListFormat::Scheme(ListScheme::Outline);
    let all = choose(&chosen, 0, &scheme, ListReach::List);
    assert_eq!(markers(&all), "1. 1.1. 2. 2.1. |");
    let deeper = all.change_list_level_on_range(top(2), top(2), 1);
    assert_eq!(styles(&deeper), "1 2 2 2 ");
    /* A selected heading leaves the others, whatever its style. */
    let one = choose(&d, 2, &roman, ListReach::Items);
    assert_eq!(markers(&one), "1 1.1 I. 1.2 |");
    assert!(
        d.try_set_heading_numbers(Some(&numbers("Chapter")))
            .is_some()
    );
}

#[test]
fn headings_of_cells_count_with_the_others() {
    let d = doc("11").insert_table(BlockPath::top(1), 1, 1);
    let cells = d.blocks.iter().filter(|b| b.as_table().is_some()).count();
    assert_eq!(cells, 1);
    let at = (0..d.blocks.len()).find(|i| d.blocks[*i].as_table().is_some());
    let cell = LogicalPos::new(
        BlockPath {
            steps: vec![
                crate::PathStep::Block(at.expect("a table") as u32),
                crate::PathStep::Cell { row: 0, col: 0 },
                crate::PathStep::Block(0),
            ],
        },
        0,
    );
    let d = d.set_paragraph_style(cell.clone(), cell.clone(), Some("Heading2".into()));
    let d = numbered(&d, &numbers(""));
    let shown = d.paragraph_at_path(&cell.path).expect("a cell");
    assert_eq!(shown.resolved_marker.as_deref(), Some("1.1"));
}

/// A header, a note and a text box count on their own, from the choice on.
#[test]
fn the_other_stories_have_their_numbers_too() {
    let mut d = doc("1t");
    let body = vec![d.blocks[0].clone()];
    let mut host = paragraph(&d, 1).clone();
    host.text = "\u{FFFC}".into();
    host.inline_objects.push(InlineObject {
        at: 0,
        kind: InlineKind::TextBox {
            width_emu: 914_400,
            height_emu: 457_200,
            story: Box::new(TextBoxStory {
                body: body.clone(),
                ..TextBoxStory::default()
            }),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    d.blocks.set(1, Block::Paragraph(host));
    d.headers.insert("rId7".into(), body.clone());
    let note = NoteStory {
        body,
        ..NoteStory::default()
    };
    d.footnote_stories.insert(2, note);
    let shown = |d: &DocumentTree| {
        let mut out: Vec<String> = Vec::new();
        d.for_each_paragraph_anywhere(&mut |p| out.extend(p.resolved_marker.clone()));
        out
    };
    let d = numbered(&d, &numbers(""));
    assert_eq!(shown(&d), ["1"; 4]);
    let off = d.try_set_heading_numbers(None).expect("off");
    assert!(shown(&off).is_empty());
}

#[test]
fn the_style_menu_offers_the_deep_ones_when_they_are_next() {
    let quick = |d: &DocumentTree| {
        let rows = d.style_gallery().into_iter().filter(|e| e.quick);
        let names = rows.filter_map(|e| Some(e.name.strip_prefix("Heading ")?.to_owned()));
        names.collect::<Vec<_>>().join(" ")
    };
    let plain = doc("12");
    let d = numbered(&plain, &numbers(""));
    assert_eq!(quick(&d), quick(&plain));
    assert_eq!(quick(&d), "1 2 3");
    assert_eq!(quick(&heading(&d, 1, '3')), "1 2 3 4");
    assert_eq!(quick(&heading(&d, 1, '4')), "1 2 3 4 5");
}

#[test]
fn review_records_what_a_heading_loses_itself() {
    let d = doc("1t1").toggle_list_on_range(top(0), top(0), ListSynthesisKind::Number);
    let chosen = d
        .try_set_heading_numbers(Some(&numbers("")))
        .expect("a change");
    let review = ReviewStamp {
        author: "R",
        date: "2026-12-24T12:00:00Z",
    };
    let recorded = chosen.settle_list_changes(&d, Some(review));
    let is_recorded = |at| paragraph(&recorded, at).props_change().is_some();
    assert!(is_recorded(0) && !is_recorded(1) && !is_recorded(2));
    let key = d.set_paragraph_style(top(1), top(1), Some("Heading1".into()));
    let key = numbered(&key, &numbers(""));
    let deeper = key.change_list_level_on_range(top(1), top(1), 1);
    let recorded = deeper.settle_list_changes(&key, Some(review));
    let change = paragraph(&recorded, 1).props_change().expect("a change");
    assert_eq!(change.style_id.as_deref(), Some("Heading1"));
}

#[test]
fn arabic_digits_are_a_pattern_of_the_file() {
    let how = HeadingNumbers {
        word: String::new(),
        arabic_digits: true,
    };
    let d = numbered(&doc("123"), &how);
    assert_eq!(markers(&d), "١ ١.١ ١.١.١");
    let num_id = paragraph(&d, 0).list_item.expect("an item").num_id;
    let level = d.numbering.level_for(num_id, 0).expect("a level");
    assert_eq!(level.num_fmt, NumFmt::Custom(ARABIC_DIGITS.into()));
}
