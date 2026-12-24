//! Issue #1319 — no command throws the layout caches away: what it changed
//! has another key, and the rest is found again.
//!
//! Two proofs. Over random documents and commands, what the caches hand out is
//! what cold ones make: a rule missing from a key shows here, box for box. And
//! a command on ONE paragraph lays out that paragraph, wherever in the
//! document it stands and whatever stands behind it.

use super::*;
use crate::incremental_layout::same_page;
use crate::incremental_layout_tests::{first_difference, place, range_at, select, something};
use crate::picture_command_tests::{apply, send};
use crate::tests::test_engine_with_doc;
use crate::varied_documents::{Rng, With, varied_document};
use bridge::{
    BridgeStyleProperties, ClearFormattingScope, LetterCaseChange, ListFormat, ListKind,
    ListNumbering, SelectionFormat,
};

fn color(r: u8) -> Color {
    Color {
        r,
        g: 220,
        b: 240,
        a: 255,
    }
}

/// Another look for a style.
fn look(rng: &mut Rng) -> BridgeStyleProperties {
    let mut run = bridge::BridgeSpanStylePatch::default();
    let mut para = bridge::BridgeParaPropertiesPatch::default();
    match rng.below(7) {
        0 => run.font_size = Some(8.0 + rng.below(12) as f32),
        1 => run.bold = Some(rng.chance(50)),
        2 => run.caps = Some(rng.chance(50)),
        3 => run.color = Some(color(rng.below(200) as u8)),
        4 => para.indent_start_pt = Some(6.0 * rng.below(8) as f32),
        5 => para.line_spacing_multiplier = Some(1.0 + 0.25 * rng.below(5) as f32),
        _ => para.shading = Some(color(rng.below(200) as u8)),
    }
    BridgeStyleProperties {
        para_props: Some(para),
        run_props: Some(run),
        ..Default::default()
    }
}

/// The pictures between the paragraphs of the body, and their places.
fn pictures(doc: &DocumentTree) -> Vec<(u32, u32)> {
    let mut all = Vec::new();
    for (i, block) in doc.blocks.iter().enumerate() {
        let objects = block.as_paragraph().map_or(&[][..], |p| &p.inline_objects);
        let shown = objects
            .iter()
            .filter(|o| matches!(o.kind, engine::InlineKind::Image { .. }));
        all.extend(shown.map(|o| (i as u32, o.at)));
    }
    all
}

/// A command that threw the caches away once.
fn formatting(rng: &mut Rng, doc: &DocumentTree) -> Vec<Command> {
    let at = place(rng, doc);
    let (start, end) = match rng.chance(60) {
        true => (at.clone(), at.clone()),
        false => ordered(at.clone(), place(rng, doc)),
    };
    let selected = select(start.clone(), end.clone());
    let range = Some(BridgeLogicalRange { start, end });
    let style = (*rng.pick(&["Normal", "Heading1", "Tight", "Quote"])).to_string();
    let front = BridgeLogicalPos {
        offset: 0,
        ..at.clone()
    };
    let item = |kind| Command::ToggleList {
        range: Some(range_at(&at)),
        kind,
    };
    match rng.below(24) {
        0 | 1 => vec![Command::ApplyStyle {
            range,
            style_id: Some(style),
        }],
        2 | 3 => vec![Command::ModifyStyle {
            style_id: style,
            properties: look(rng),
        }],
        4 => vec![selected, Command::UpdateStyle { style_id: style }],
        5 => vec![Command::SetLineSpacing {
            range,
            multiplier: 1.0 + 0.25 * rng.below(5) as f32,
        }],
        6 => vec![Command::SetParagraphIndent {
            range,
            start_pt: Some(9.0 * rng.below(6) as f32),
            end_pt: Some(9.0 * rng.below(3) as f32),
            first_line_pt: Some(9.0 * rng.below(5) as f32 - 18.0),
        }],
        7 => vec![Command::SetTabStops {
            range,
            stops: vec![bridge::BridgeTabStop {
                position_pt: 40.0 + 20.0 * rng.below(5) as f32,
                kind: *rng.pick(&[
                    bridge::BridgeTabKind::Left,
                    bridge::BridgeTabKind::Right,
                    bridge::BridgeTabKind::Bar,
                ]),
                leader: None,
            }],
        }],
        8 => vec![Command::SetParagraphShading {
            range,
            color: rng.chance(70).then(|| color(rng.below(60) as u8)),
        }],
        9 => vec![Command::ToggleList {
            range,
            kind: *rng.pick(&[ListKind::Bullet, ListKind::Number, ListKind::Off]),
        }],
        10 | 11 => vec![Command::ChangeListLevel {
            range,
            delta: *rng.pick(&[1, 1, -1]),
        }],
        12 => vec![Command::SetListNumbering {
            at: Some(at),
            mode: *rng.pick(&[
                ListNumbering::Restart,
                ListNumbering::Continue,
                ListNumbering::StartAt { value: 7 },
            ]),
        }],
        13 => vec![Command::SetListFormat {
            range,
            format: ListFormat::Number {
                format: "upperRoman".into(),
                pattern: None,
                before: "(".into(),
                after: ")".into(),
            },
        }],
        14 => vec![Command::SetHeadingNumbers {
            numbers: rng.chance(60).then(|| bridge::HeadingNumbers {
                word: "Chapter".into(),
                arabic_digits: rng.chance(50),
            }),
        }],
        15 => vec![
            selected,
            Command::ClearFormatting {
                scope: *rng.pick(&[ClearFormattingScope::All, ClearFormattingScope::Paragraph]),
            },
        ],
        16 => vec![
            selected,
            Command::ChangeCase {
                to: LetterCaseChange::Upper,
            },
        ],
        17 | 18 => vec![
            selected,
            Command::FormatSelection {
                op: *rng.pick(&[
                    SelectionFormat::FontLarger,
                    SelectionFormat::FontSmaller,
                    SelectionFormat::IndentMore,
                    SelectionFormat::SpacingDouble,
                    SelectionFormat::AlignJustify,
                ]),
            },
        ],
        19 => {
            let there = place(rng, doc);
            vec![
                selected,
                Command::CopyFormatting,
                select(there.clone(), there),
                Command::PasteFormatting,
            ]
        }
        20 => {
            let mut all = vec![Command::InsertComment {
                range,
                text: "a comment".into(),
                author: "Ada".into(),
            }];
            if let Some(id) = doc.comment_defs.keys().next().copied() {
                all.push(Command::ReplyToComment {
                    parent_id: id,
                    text: "an answer".into(),
                    author: "Ada".into(),
                });
                all.push(Command::DeleteComment { id });
            }
            all
        }
        21 => vec![
            Command::ToggleTrackChanges { enabled: true },
            selected,
            Command::InsertText {
                at: None,
                text: "new words".into(),
            },
            Command::SetLineSpacing {
                range: Some(range_at(&front)),
                multiplier: 2.0,
            },
            Command::ToggleTrackChanges { enabled: false },
            if rng.chance(50) {
                Command::AcceptAllRevisions
            } else {
                Command::RejectAllRevisions
            },
        ],
        22 => {
            let known = pictures(doc);
            if known.is_empty() {
                return vec![selected];
            }
            let (block, at) = *rng.pick(&known);
            let path = BridgeBlockPath::top(block);
            vec![if rng.chance(50) {
                Command::ResizeImage {
                    path,
                    at,
                    width_emu: 200_000 + 100_000 * rng.below(20) as i64,
                    height_emu: 200_000 + 100_000 * rng.below(10) as i64,
                    story: Vec::new(),
                }
            } else {
                Command::SetImageWrap {
                    path,
                    at,
                    wrap: *rng.pick(&[
                        bridge::ImageWrapMode::Square,
                        bridge::ImageWrapMode::TopAndBottom,
                        bridge::ImageWrapMode::Inline,
                        bridge::ImageWrapMode::BehindText,
                    ]),
                    story: Vec::new(),
                    place: None,
                }
            }]
        }
        _ => vec![
            /* Enter behind an item, Enter in the empty one, and Backspace in
            front of the item itself. */
            item(ListKind::Number),
            select(at.clone(), at.clone()),
            Command::SplitParagraph { at: None },
            Command::SplitParagraph { at: None },
            Command::SplitParagraph { at: None },
            select(front.clone(), front),
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        ],
    }
}

/// The pages with every paragraph of a table numbered like the others of the
/// document: on the screen it counts from its row on
/// ([`layout::TableRowBox::first_paragraph`]).
fn numbered_as_text(pages: &[PageBox]) -> Vec<PageBox> {
    fn number(blocks: &mut [LayoutBlock], first: u32) {
        for block in blocks {
            match block {
                LayoutBlock::Paragraph(p) => {
                    if p.source_paragraph_id != ParagraphBox::NO_SOURCE_ID {
                        p.source_paragraph_id += first;
                    }
                }
                LayoutBlock::Table(t) => {
                    for row in &mut t.rows {
                        let first = first + std::mem::take(&mut row.first_paragraph);
                        for cell in &mut row.cells {
                            number(&mut cell.content, first);
                        }
                    }
                }
            }
        }
    }
    let mut pages = pages.to_vec();
    for page in &mut pages {
        number(&mut page.blocks, 0);
    }
    pages
}

/// What the caches of `e` hand out is what cold ones make, and so is what the
/// screen shows.
fn as_with_cold_caches(e: &mut Engine, what: &str) {
    let lay = |e: &Engine| e.build_pages(2.0, false, None).expect("a layout");
    let (warm, _, _, warm_info) = lay(e);
    let kept = std::mem::replace(&mut e.layout_cache, new_layout_cache());
    let (cold, _, _, cold_info) = lay(e);
    e.layout_cache = kept;
    let same = |pages: &[PageBox], how: &str| {
        assert_eq!(pages.len(), cold.len(), "{what}: pages {how}");
        for (i, (x, y)) in pages.iter().zip(&cold).enumerate() {
            assert!(
                same_page(x, y),
                "{what}: page {i} {how}\n{}",
                first_difference(x, y)
            );
        }
    };
    same(&warm, "of warm caches");
    assert_eq!(
        warm_info.degradations, cold_info.degradations,
        "{what}: notes"
    );
    e.in_view(|e| {
        let _strict = StrictLayoutNotes::on();
        e.ensure_layout_snapshot(2.0, false, None)
    })
    .expect("a layout");
    let snapshot = e.layout_snapshot.borrow();
    let shown = numbered_as_text(&snapshot.as_ref().expect("a layout").pages);
    same(&shown, "on the screen");
}

/// `SEEDS=200` takes that many documents, `SEED=7` this one.
#[test]
fn what_the_caches_hand_out_after_any_command_is_what_cold_ones_make() {
    let number = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let seeds = match (number("SEED"), number("SEEDS")) {
        (Some(one), _) => one..one + 1,
        (None, many) => 1..1 + many.unwrap_or(2),
    };
    let (mut applied, mut refused) = (0, 0);
    for seed in seeds {
        let mut rng = Rng::new(seed);
        let doc = varied_document(&mut rng, 16, With::EVERYTHING);
        let mut e = test_engine_with_doc(doc);
        as_with_cold_caches(&mut e, &format!("seed {seed}: opened"));
        for step in 0..16 {
            let doc = e.undo.current().clone();
            let cmds = match rng.below(10) {
                0 => vec![Command::Undo, Command::Undo],
                1 => vec![Command::Undo, Command::Undo, Command::Redo],
                2 => something(&mut rng, &doc),
                _ => formatting(&mut rng, &doc),
            };
            let mut what = format!("seed {seed} step {step}:");
            for cmd in cmds {
                what.extend(format!(" {cmd:?}").chars().take(200));
                match send(&mut e, cmd) {
                    Event::Error { .. } => refused += 1,
                    _ => applied += 1,
                }
            }
            as_with_cold_caches(&mut e, &what);
        }
    }
    println!("{applied} applied, {refused} refused");
    assert!(
        applied > 5 * refused,
        "{applied} applied, {refused} refused"
    );
}

/// Sixty paragraphs, a table of forty cells, a list of ten items, twenty
/// paragraphs, four of them special. No two say the same.
fn long_document() -> DocumentTree {
    let words = "many words that fill a line of the page ".repeat(4);
    let text = DocumentTree::from_paragraphs((0..90).map(|i| format!("{i} {words}")));
    let mut e = test_engine_with_doc(text);
    let whole = |from, to| {
        Some(BridgeLogicalRange {
            start: bpos_top(from, 0),
            end: bpos_top(to, 3),
        })
    };
    for cmd in [
        Command::ToggleList {
            range: whole(60, 69),
            kind: ListKind::Number,
        },
        Command::ApplyStyle {
            range: whole(LONELY, LONELY),
            style_id: Some("Heading3".into()),
        },
        select(bpos_top(60, 0), bpos_top(60, 0)),
        Command::InsertTableAtCaret { rows: 10, cols: 4 },
    ] {
        apply(&mut e, cmd);
    }
    let mut doc = e.undo.current().clone();
    let at = doc.blocks.iter().position(|b| b.as_table().is_some());
    let table = at.and_then(|i| doc.blocks.get_mut(i));
    let Some(engine::Block::Table(table)) = table else {
        panic!("a table");
    };
    for row in 0..10 {
        let cells = &mut table.rows.get_mut(row).expect("a row").cells;
        for (col, cell) in cells.iter_mut().enumerate() {
            let p = cell.blocks[0].as_paragraph_mut().expect("a paragraph");
            p.text = format!("the cell {col} of the row {row}");
        }
    }
    doc
}

/// The one paragraph in a style of its own.
const LONELY: u32 = 20;

/// The paragraphs and tables laid out anew so far.
fn laid_out(e: &mut Engine) -> (u64, u64) {
    e.in_view(|e| e.ensure_layout_snapshot(2.0, false, None))
        .expect("a layout");
    let seen = e.layout_cache.borrow().observed();
    (seen.paragraph_misses, seen.table_misses)
}

/// How many paragraphs and tables `cmds` lay out anew in a document that is
/// laid out already.
fn cost(doc: &DocumentTree, cmds: &[Command]) -> (u64, u64) {
    let mut e = test_engine_with_doc(doc.clone());
    e.lazy_layout.min_target_y = 1.0e9;
    let mut before = laid_out(&mut e);
    for (i, cmd) in cmds.iter().enumerate() {
        if i + 1 == cmds.len() {
            before = laid_out(&mut e);
        }
        apply(&mut e, cmd.clone());
    }
    let after = laid_out(&mut e);
    let whole = e.build_pages(2.0, false, None).expect("a layout").0;
    assert!(whole.len() > 5, "{} pages", whole.len());
    (after.0 - before.0, after.1 - before.1)
}

/// The last command of each row changes ONE paragraph of ninety.
#[test]
fn a_command_on_one_paragraph_lays_out_that_paragraph() {
    let doc = long_document();
    let at = bpos_top(4, 2);
    let range = || Some(range_at(&at));
    let caret = || select(at.clone(), at.clone());
    let whole = || select(bpos_top(4, 0), bpos_top(4, 100));
    let format = |op| vec![whole(), Command::FormatSelection { op }];
    let style = |id: &str| Command::ApplyStyle {
        range: range(),
        style_id: Some(id.into()),
    };
    let size = |id: &str, size| Command::ModifyStyle {
        style_id: id.into(),
        properties: BridgeStyleProperties {
            run_props: Some(bridge::BridgeSpanStylePatch {
                font_size: Some(size),
                ..Default::default()
            }),
            ..Default::default()
        },
    };
    let comment = || Command::InsertComment {
        range: Some(BridgeLogicalRange {
            start: bpos_top(4, 0),
            end: bpos_top(4, 9),
        }),
        text: "a comment".into(),
        author: "Ada".into(),
    };
    let item = BridgeLogicalPos {
        offset: 0,
        ..at.clone()
    };
    let tracked = |last: Command| {
        vec![
            Command::ToggleTrackChanges { enabled: true },
            caret(),
            Command::InsertText {
                at: None,
                text: "new ".into(),
            },
            last,
        ]
    };
    let rows: Vec<(&str, Vec<Command>)> = vec![
        ("a heading", vec![style("Heading2")]),
        (
            "a style as it is",
            vec![size("Heading3", 14.0), size("Heading3", 14.0)],
        ),
        ("the style of one paragraph", vec![size("Heading3", 21.0)]),
        ("a larger font", format(SelectionFormat::FontLarger)),
        ("an indent", format(SelectionFormat::IndentMore)),
        (
            "plain again",
            vec![
                whole(),
                Command::FormatSelection {
                    op: SelectionFormat::FontLarger,
                },
                Command::ClearFormatting {
                    scope: ClearFormattingScope::All,
                },
            ],
        ),
        (
            "capitals",
            vec![
                whole(),
                Command::ChangeCase {
                    to: LetterCaseChange::Upper,
                },
            ],
        ),
        (
            "wider lines",
            vec![Command::SetLineSpacing {
                range: range(),
                multiplier: 2.0,
            }],
        ),
        (
            "an indent of the ruler",
            vec![Command::SetParagraphIndent {
                range: range(),
                start_pt: Some(36.0),
                end_pt: None,
                first_line_pt: None,
            }],
        ),
        (
            "a tab stop",
            vec![Command::SetTabStops {
                range: range(),
                stops: vec![bridge::BridgeTabStop {
                    position_pt: 90.0,
                    kind: bridge::BridgeTabKind::Right,
                    leader: None,
                }],
            }],
        ),
        (
            "a ground",
            vec![Command::SetParagraphShading {
                range: range(),
                color: Some(color(200)),
            }],
        ),
        (
            "a bullet",
            vec![Command::ToggleList {
                range: range(),
                kind: ListKind::Bullet,
            }],
        ),
        (
            "a level deeper",
            vec![
                Command::ToggleList {
                    range: range(),
                    kind: ListKind::Bullet,
                },
                Command::ChangeListLevel {
                    range: range(),
                    delta: 1,
                },
            ],
        ),
        ("a comment", vec![comment()]),
        (
            "an answer",
            vec![
                comment(),
                Command::ReplyToComment {
                    parent_id: 1,
                    text: "an answer".into(),
                    author: "Ada".into(),
                },
            ],
        ),
        (
            "no comment",
            vec![comment(), Command::DeleteComment { id: 1 }],
        ),
        ("accepted", tracked(Command::AcceptAllRevisions)),
        ("rejected", tracked(Command::RejectAllRevisions)),
        (
            "a list left by Enter",
            vec![
                Command::ToggleList {
                    range: range(),
                    kind: ListKind::Bullet,
                },
                select(bpos_top(4, 0), bpos_top(4, 0)),
                Command::SplitParagraph { at: None },
                select(bpos_top(4, 0), bpos_top(4, 0)),
                Command::SplitParagraph { at: None },
            ],
        ),
        (
            "a list left by Backspace",
            vec![
                Command::ToggleList {
                    range: range(),
                    kind: ListKind::Bullet,
                },
                select(item.clone(), item),
                Command::DeleteAtCaret {
                    forward: false,
                    by_word: false,
                },
            ],
        ),
    ];
    let mut wrong = Vec::new();
    for (name, cmds) in &rows {
        let (paragraphs, tables) = cost(&doc, cmds);
        println!("{name}: {paragraphs} paragraphs, {tables} tables");
        if paragraphs > 3 || tables > 0 {
            wrong.push(format!("{name}: {paragraphs} paragraphs, {tables} tables"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What the row above would read if a command still threw the caches away.
#[test]
fn without_the_caches_everything_is_laid_out_again() {
    let mut e = test_engine_with_doc(long_document());
    let before = laid_out(&mut e);
    e.layout_cache.get_mut().clear();
    apply(
        &mut e,
        Command::ApplyStyle {
            range: Some(range_at(&bpos_top(4, 2))),
            style_id: Some("Heading2".into()),
        },
    );
    let after = laid_out(&mut e);
    assert!(after.0 - before.0 > 90, "{before:?} {after:?}");
    assert_eq!(after.1 - before.1, 1, "the table");
}
