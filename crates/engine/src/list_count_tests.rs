//! Issue #803 — the ONE counting rule of list markers
//! (`list_count`: [`crate::numbering::ListCounter`]), shared by the `.docx`
//! reader and every list edit: Word keeps one count per `<w:abstractNum>` level, and a
//! `<w:num>` restarts a level only through its own
//! `<w:lvlOverride><w:startOverride>`.
//!
//! Every sequence below is `(numId, ilvl)` in document order, `(0, _)` a
//! paragraph in no list; the levels read `%1`, `%1.%2`, `%1.%2.%3`, … so a
//! marker shows the numbers of all its levels.

use crate::ListItem;
use crate::list_count::compute_item_markers;
use crate::numbering::{
    AbstractNum, LvlDef, LvlOverride, NumFmt, NumInstance, NumberingDefinitions,
};

/// Level `ilvl`, decimal, `%1.%2…` down to its own number, starting at 1.
fn outline(ilvl: u8) -> LvlDef {
    LvlDef {
        ilvl,
        lvl_text: (1..=ilvl + 1)
            .map(|k| format!("%{k}"))
            .collect::<Vec<_>>()
            .join("."),
        ..LvlDef::default()
    }
}

/// `levels` as abstract 5, and one num per entry of `nums` over it with
/// those `(ilvl, startOverride)`s.
fn defs(levels: Vec<LvlDef>, nums: &[(u32, &[(u8, i32)])]) -> NumberingDefinitions {
    let mut out = NumberingDefinitions::default();
    out.abstract_nums.insert(5, AbstractNum::new(5, levels));
    for (num_id, starts) in nums {
        out.num_instances.insert(
            *num_id,
            NumInstance {
                num_id: *num_id,
                abstract_num_id: 5,
                overrides: starts
                    .iter()
                    .map(|(ilvl, start)| LvlOverride {
                        ilvl: *ilvl,
                        start_override: Some(*start),
                        ..LvlOverride::default()
                    })
                    .collect(),
            },
        );
    }
    out
}

/// Nine outline levels.
fn nine() -> Vec<LvlDef> {
    (0..9).map(outline).collect()
}

const ALL_ONE: &[(u8, i32)] = &[
    (0, 1),
    (1, 1),
    (2, 1),
    (3, 1),
    (4, 1),
    (5, 1),
    (6, 1),
    (7, 1),
    (8, 1),
];

/// The markers of `seq`, one word each: `|` = a paragraph in no list,
/// `-` = a list paragraph with no marker, `""` = an empty marker.
fn show(defs: &NumberingDefinitions, seq: &[(u32, u8)]) -> String {
    let items: Vec<Option<ListItem>> = seq
        .iter()
        .map(|&(num_id, ilvl)| (num_id != 0).then_some(ListItem { num_id, ilvl }))
        .collect();
    compute_item_markers(&items, defs)
        .into_iter()
        .zip(seq)
        .map(|((marker, _), (num_id, _))| match marker {
            Some(m) if m.is_empty() => "\"\"".to_string(),
            Some(m) => m,
            None if *num_id == 0 => "|".to_string(),
            None => "-".to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What Word's own page rendering of a probe document shows (2026-12-24),
/// N1: nums 1 and 2 plain, 3 with a start override 1, 4 with 7, all over one
/// abstract definition. The override is spent at the num's first item: num 3
/// coming back goes on with the shared count.
#[test]
fn word_counts_per_abstract_and_spends_an_override_once() {
    let d = defs(
        nine(),
        &[(1, &[]), (2, &[]), (3, &[(0, 1)]), (4, &[(0, 7)])],
    );
    let nums = [1, 1, 2, 2, 3, 3, 1, 3, 4, 2];
    assert_eq!(show(&d, &nums.map(|n| (n, 0))), "1 2 3 4 1 2 3 4 7 8");
}

/// The same page, N7: a legal second level under a Roman first one, and a
/// third level that never restarts (`<w:lvlRestart w:val="0"/>`).
#[test]
fn word_numbers_a_legal_level_and_one_that_never_restarts() {
    let mut levels = nine();
    levels[0].num_fmt = NumFmt::UpperRoman;
    levels[0].lvl_text = "%1.".into();
    levels[1].is_legal = true;
    levels[2].lvl_restart = Some(0);
    levels[2].lvl_text = "(%3)".into();
    let d = defs(levels, &[(1, &[])]);
    assert_eq!(
        show(&d, &[0, 1, 2, 2, 1, 2, 0, 1, 2].map(|ilvl| (1, ilvl))),
        "I. 1.1 (1) (2) 1.2 (3) II. 2.1 (4)"
    );
}

/// Two nums over one abstract with no override are ONE count.
#[test]
fn nums_sharing_an_abstract_continue_one_count() {
    let d = defs(nine(), &[(1, &[]), (2, &[])]);
    assert_eq!(
        show(&d, &[(1, 0), (1, 0), (1, 0), (0, 0), (2, 0), (2, 0)]),
        "1 2 3 | 4 5"
    );
    /* Interleaved, and with a parent level of the other num. */
    assert_eq!(
        show(&d, &[(1, 0), (2, 1), (1, 1), (2, 0), (1, 1)]),
        "1 1.1 1.2 2 2.1"
    );
}

/// A num restarts the count where it is first used, through its start
/// override; back in the first num, the count goes on from there.
#[test]
fn a_start_override_restarts_the_count_once() {
    let d = defs(nine(), &[(1, &[]), (2, ALL_ONE)]);
    assert_eq!(
        show(
            &d,
            &[
                (1, 0),
                (1, 0),
                (1, 0),
                (0, 0),
                (2, 0),
                (2, 0),
                (0, 0),
                (1, 0),
                (1, 0),
                (2, 0)
            ]
        ),
        "1 2 3 | 1 2 | 3 4 5"
    );
    let five = defs(nine(), &[(1, &[]), (2, &[(0, 5)])]);
    assert_eq!(show(&five, &[(1, 0), (2, 0), (2, 0), (1, 0)]), "1 5 6 7");
}

/// The override applies once per num: a num first used on a deeper level
/// restarts THAT level; its next shallower item continues the outer count
/// (Word's "Restart at a" on a nested item leaves the outer list alone).
#[test]
fn a_num_first_used_deep_restarts_only_that_level() {
    let d = defs(nine(), &[(1, &[]), (2, ALL_ONE)]);
    assert_eq!(
        show(
            &d,
            &[
                (1, 0),
                (1, 0),
                (1, 1),
                (1, 1),
                (2, 1),
                (2, 1),
                (2, 0),
                (2, 1),
                (1, 0),
                (1, 1)
            ]
        ),
        "1 2 2.1 2.2 2.1 2.2 3 3.1 4 4.1"
    );
    /* A first use of a level the num does not override leaves its
    override for the level it names. */
    let zero = defs(nine(), &[(1, &[]), (2, &[(0, 1)])]);
    assert_eq!(
        show(&zero, &[(1, 0), (1, 0), (1, 1), (2, 1), (2, 0), (2, 1)]),
        "1 2 2.1 2.2 1 1.1"
    );
    let five = defs(nine(), &[(2, &[(0, 5)])]);
    assert_eq!(
        show(&five, &[(2, 1), (2, 1), (2, 0), (2, 1)]),
        "1.1 1.2 5 5.1"
    );
}

/// Whenever a level starts anew under a num (a shallower item reset it),
/// it starts at that num's override (ECMA-376 §17.9.26: "as well as
/// whenever it is restarted").
#[test]
fn a_level_that_starts_anew_starts_at_the_nums_override() {
    let d = defs(nine(), &[(1, &[]), (2, &[(1, 5)])]);
    assert_eq!(
        show(
            &d,
            &[
                (1, 0),
                (1, 1),
                (2, 1),
                (2, 1),
                (2, 0),
                (2, 1),
                (2, 1),
                (1, 0),
                (1, 1),
                (2, 1)
            ]
        ),
        "1 1.1 1.5 1.6 2 2.5 2.6 3 3.1 3.2"
    );
    let both = defs(nine(), &[(1, &[]), (2, &[(0, 5), (1, 3)])]);
    assert_eq!(
        show(
            &both,
            &[(1, 0), (1, 1), (2, 0), (2, 1), (2, 1), (2, 0), (2, 1)]
        ),
        "1 1.1 5 5.3 5.4 6 6.3"
    );
    /* A level counted only because a deeper item needed it starts at the
    level's own start, and counts as used. */
    assert_eq!(
        show(&both, &[(2, 1), (2, 1), (2, 0), (2, 1)]),
        "1.3 1.4 2 2.3"
    );
    let four = defs(nine(), &[(1, &[]), (2, &[(1, 4)])]);
    assert_eq!(
        show(
            &four,
            &[
                (1, 0),
                (1, 1),
                (1, 1),
                (2, 0),
                (1, 1),
                (1, 1),
                (1, 0),
                (1, 1)
            ]
        ),
        "1 1.1 1.2 2 2.1 2.2 3 3.1"
    );
}

/// A list that starts below level 0 counts its outer levels as used at
/// their start: the next level-0 item is the second one.
#[test]
fn outer_levels_without_an_item_start_at_their_start_and_count() {
    let d = defs(nine(), &[(1, &[])]);
    let seq = [(1, 1), (1, 1), (1, 0), (1, 1), (1, 3), (1, 2), (1, 3)];
    assert_eq!(show(&d, &seq), "1.1 1.2 2 2.1 2.1.1.1 2.1.2 2.1.2.1");
    let mut levels = nine();
    for (level, start) in levels.iter_mut().zip([4, 1, 7, 1]) {
        level.start = start;
    }
    let d = defs(levels, &[(1, &[])]);
    assert_eq!(show(&d, &seq), "4.1 4.2 5 5.1 5.1.7.1 5.1.8 5.1.8.1");
}

/// `<w:lvlRestart>` (§17.9.10): 0 = the level never restarts, N = it
/// restarts after an item of level N (one-based) or shallower; a value
/// that is no shallower level is ignored.
#[test]
fn lvl_restart_names_the_levels_that_restart_a_level() {
    let with = |ilvl: usize, restart: u8| {
        let mut levels = nine();
        levels[ilvl].lvl_restart = Some(restart);
        defs(levels, &[(1, &[])])
    };
    assert_eq!(
        show(
            &with(1, 0),
            &[
                (1, 0),
                (1, 1),
                (1, 1),
                (1, 0),
                (1, 1),
                (1, 2),
                (1, 2),
                (1, 1),
                (1, 2)
            ]
        ),
        "1 1.1 1.2 2 2.3 2.3.1 2.3.2 2.4 2.4.1"
    );
    assert_eq!(
        show(
            &with(2, 1),
            &[
                (1, 0),
                (1, 1),
                (1, 2),
                (1, 2),
                (1, 1),
                (1, 2),
                (1, 0),
                (1, 1),
                (1, 2)
            ]
        ),
        "1 1.1 1.1.1 1.1.2 1.2 1.2.3 2 2.1 2.1.1"
    );
    assert_eq!(
        show(&with(1, 3), &[(1, 0), (1, 1), (1, 1), (1, 0), (1, 1)]),
        "1 1.1 1.2 2 2.1"
    );
}

/// Zero is a start like any other (an absent `<w:start>` reads as 0,
/// §17.9.25).
#[test]
fn a_level_may_start_at_zero() {
    let mut levels = nine();
    for level in &mut levels {
        level.start = 0;
    }
    let d = defs(levels, &[(1, &[])]);
    assert_eq!(show(&d, &[(1, 0), (1, 0), (1, 1), (1, 1)]), "0 1 1.0 1.1");
}

/// Word ignores `<w:start>` and `<w:lvlRestart>` inside an override's
/// `<w:lvl>` (MS-OI29500 §17.9.25 b, §17.9.10 b): the override changes how
/// the level looks, `<w:startOverride>` alone where it starts.
#[test]
fn an_overriding_level_changes_the_look_not_the_count() {
    let mut d = defs(nine(), &[(1, &[]), (2, &[])]);
    let look = LvlDef {
        ilvl: 0,
        start: 4,
        num_fmt: NumFmt::UpperLetter,
        lvl_text: "%1)".into(),
        ..LvlDef::default()
    };
    let over = |start_override| LvlOverride {
        start_override,
        lvl: Some(look.clone()),
        ..LvlOverride::default()
    };
    let set = |d: &mut NumberingDefinitions, o: LvlOverride| {
        d.num_instances.get_mut(&2).unwrap().overrides = vec![o];
    };
    set(&mut d, over(None));
    assert_eq!(show(&d, &[(2, 0), (2, 0)]), "A) B)");
    assert_eq!(
        show(&d, &[(1, 0), (1, 0), (2, 0), (2, 0), (1, 0)]),
        "1 2 C) D) 5"
    );
    set(&mut d, over(Some(7)));
    assert_eq!(
        show(&d, &[(1, 0), (1, 0), (2, 0), (2, 0), (1, 0)]),
        "1 2 G) H) 9"
    );
}

/// What a marker may quote (MS-OI29500 §17.9.11 c, [MS-DOC] LVL): a level
/// above the item's own; a reference below it voids the whole text, one to
/// a level with no number sequence (bullet, none) reads as nothing.
#[test]
fn a_marker_quotes_only_numbered_levels_above_its_own() {
    let mut levels = nine();
    levels[0].lvl_text = "%2".into();
    let d = defs(levels, &[(1, &[])]);
    assert_eq!(show(&d, &[(1, 0), (1, 1)]), "\"\" 1.1");

    let mut levels = nine();
    levels[0].num_fmt = NumFmt::Bullet;
    levels[0].lvl_text = "*".into();
    let d = defs(levels, &[(1, &[])]);
    assert_eq!(
        show(&d, &[(1, 0), (1, 1), (1, 0), (1, 1), (1, 2)]),
        "* .1 * .1 .1.1"
    );

    /* A `none` level shows its text; its own number is nothing. */
    let mut levels = nine();
    levels[0].num_fmt = NumFmt::None;
    levels[0].lvl_text = "NOTE%1:".into();
    let d = defs(levels, &[(1, &[])]);
    assert_eq!(show(&d, &[(1, 0), (1, 1)]), "NOTE: .1");
    /* A bullet's text is literal, a `%1` in it included. */
    let mut levels = nine();
    levels[0].num_fmt = NumFmt::Bullet;
    levels[0].lvl_text = "%1".into();
    let d = defs(levels, &[(1, &[])]);
    assert_eq!(show(&d, &[(1, 0)]), "%1");
}

/// `<w:isLgl>` (§17.9.4): every number the marker quotes is decimal, a
/// `decimalZero` one excepted — `Article II`, then `Section 2.01`.
#[test]
fn a_legal_level_quotes_its_numbers_in_decimal() {
    let mut levels = nine();
    levels[0].num_fmt = NumFmt::UpperRoman;
    levels[1].num_fmt = NumFmt::DecimalZero;
    levels[1].is_legal = true;
    levels[2].num_fmt = NumFmt::LowerLetter;
    let seq = [(1, 0), (1, 0), (1, 1), (1, 2)];
    let d = defs(levels.clone(), &[(1, &[])]);
    assert_eq!(show(&d, &seq), "I II 2.01 II.01.a");
    levels[2].is_legal = true;
    let d = defs(levels, &[(1, &[])]);
    assert_eq!(show(&d, &seq), "I II 2.01 2.01.1");
}

/// Hostile and damaged definitions: a counter saturates, a num nothing
/// defines has no marker and counts nothing, a level nothing defines has
/// no marker.
#[test]
fn hostile_and_damaged_definitions_are_counted_safely() {
    let mut levels = nine();
    levels[0].start = i32::MAX;
    let d = defs(levels, &[(1, &[])]);
    let max = i32::MAX.to_string();
    assert_eq!(show(&d, &[(1, 0), (1, 0)]), format!("{max} {max}"));

    let d = defs(vec![outline(0)], &[(1, &[]), (2, &[(200, 9)])]);
    assert_eq!(
        show(&d, &[(1, 0), (9, 0), (1, 3), (1, 0), (2, 200), (1, 0)]),
        "1 - - 2 - 3"
    );
    let mut dangling = defs(vec![outline(0)], &[(1, &[])]);
    dangling.abstract_nums.clear();
    assert_eq!(show(&dangling, &[(1, 0)]), "-");
}

/// Two abstracts are two counts.
#[test]
fn abstracts_count_apart() {
    let mut d = defs(nine(), &[(1, &[])]);
    d.abstract_nums.insert(6, AbstractNum::new(6, nine()));
    d.num_instances.insert(
        2,
        NumInstance {
            num_id: 2,
            abstract_num_id: 6,
            overrides: Vec::new(),
        },
    );
    assert_eq!(
        show(&d, &[(1, 0), (2, 0), (1, 0), (2, 1), (1, 1), (2, 0)]),
        "1 1 2 1.1 2.1 2"
    );
}

/// The `.docx` reader's call: a story's items count in document order
/// through its table cells and nested tables (issue #509), and a text box
/// is a story of its own (issue #758).
#[test]
fn a_story_counts_through_its_cells_and_a_text_box_on_its_own() {
    use crate::{
        Block, InlineKind, InlineObject, Paragraph, Table, TableCell, TableRow, TextBoxStory,
    };
    let item = || Paragraph {
        list_item: Some(ListItem { num_id: 1, ilvl: 0 }),
        ..Paragraph::default()
    };
    let cell = |blocks| TableCell {
        blocks,
        ..TableCell::default()
    };
    let table = |cells| {
        Block::Table(Table {
            rows: vec![TableRow {
                cells,
                ..TableRow::default()
            }]
            .into(),
            ..Table::default()
        })
    };
    let mut host = item();
    host.text = "\u{FFFC}".into();
    host.inline_objects.push(InlineObject {
        at: 0,
        kind: InlineKind::TextBox {
            width_emu: 914_400,
            height_emu: 457_200,
            story: Box::new(TextBoxStory {
                body: vec![Block::Paragraph(item()), Block::Paragraph(item())],
                ..TextBoxStory::default()
            }),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    let nested = table(vec![cell(vec![Block::Paragraph(item())])]);
    let mut blocks = vec![
        Block::Paragraph(host),
        table(vec![
            cell(vec![Block::Paragraph(item()), nested]),
            cell(vec![Block::Paragraph(item())]),
        ]),
        Block::Paragraph(item()),
    ];
    let d = defs(nine(), &[(1, &[])]);
    crate::numbering::resolve_story_markers(&mut blocks, &d, |_| Default::default());
    let marker = |p: &Paragraph| p.resolved_marker.clone().unwrap_or_default();
    let shown: Vec<String> = crate::rendered_paragraphs_mut(blocks.iter_mut())
        .into_iter()
        .map(|p| marker(p))
        .collect();
    assert_eq!(shown, ["1", "2", "3", "4", "5"]);
    let host = blocks[0].as_paragraph().unwrap();
    let InlineKind::TextBox { story, .. } = &host.inline_objects[0].kind else {
        panic!("the text box");
    };
    let boxed: Vec<String> = story
        .body
        .iter()
        .filter_map(Block::as_paragraph)
        .map(marker)
        .collect();
    assert_eq!(boxed, ["1", "2"]);
}

/// Issue #1015: the template comes from the file and every item keeps its
/// own marker: a megabyte of bullet, or `%1` a hundred thousand times, over a
/// long list filled the memory.
#[test]
fn a_marker_has_a_longest_length() {
    let marker = |num_fmt: NumFmt, start: i32, lvl_text: String| {
        let level = LvlDef {
            num_fmt,
            start,
            lvl_text,
            ..LvlDef::default()
        };
        let item = ListItem { num_id: 1, ilvl: 0 };
        let defs = defs(vec![level], &[(1, &[])]);
        compute_item_markers(&[Some(item)], &defs)[0]
            .0
            .clone()
            .expect("a marker")
    };
    let teh = "\u{062A}";
    assert_eq!(
        marker(NumFmt::Bullet, 1, teh.repeat(1_000_000)),
        teh.repeat(255)
    );
    assert_eq!(
        marker(NumFmt::Decimal, 1, teh.repeat(1_000_000)),
        teh.repeat(255)
    );
    let letters = marker(NumFmt::LowerLetter, 32_767, "%1".repeat(100_000));
    assert_eq!(letters.chars().count(), 255);
    /* What a list shows is far below it. */
    let long = format!("Article %1 {}", "x".repeat(200));
    assert_eq!(
        marker(NumFmt::Decimal, 7, long.clone()),
        long.replace("%1", "7")
    );
}
