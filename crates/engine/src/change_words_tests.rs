//! What a card of the review pane says (`change_words`).

use super::*;

const A: &str = "Reviewer A";
const DATE: &str = "2026-12-24T07:00:00Z";
const REVIEW: Option<ReviewStamp<'static>> = Some(ReviewStamp {
    author: A,
    date: DATE,
});

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn text<const N: usize>(paragraphs: [&str; N]) -> DocumentTree {
    DocumentTree::from_paragraphs(paragraphs.map(str::to_owned))
}

fn words(doc: &DocumentTree) -> Vec<ChangeWords> {
    doc.change_words(&doc.revision_entries(), &|| doc.note_markers())
}

/// The first paragraph as `edit` leaves it.
fn with_first(doc: DocumentTree, edit: impl FnOnce(&mut Paragraph)) -> DocumentTree {
    let mut blocks: Vec<Block> = doc.blocks.iter().cloned().collect();
    let Some(Block::Paragraph(p)) = blocks.first_mut() else {
        panic!("a paragraph first");
    };
    edit(p);
    doc.with_blocks(blocks.into_iter().collect())
}

/// Characters `a..b` of the first paragraph formatted in review mode.
fn look(doc: &DocumentTree, (a, b): (u32, u32), patch: SpanStyle) -> Vec<&'static str> {
    let targets = doc.range_targets(&pos(0, a), &pos(0, b));
    let doc = doc.tracked_apply_style_targets(&targets, patch, A, DATE);
    let words = words(&doc);
    assert!(
        words
            .iter()
            .all(|w| w.text.is_empty() && w.holds.is_empty())
    );
    words.into_iter().flat_map(|w| w.look).collect()
}

/// What a paragraph command says of the first paragraph.
fn paragraph_says(
    doc: &DocumentTree,
    command: impl FnOnce(&DocumentTree, LogicalPos, LogicalPos) -> Option<DocumentTree>,
) -> Vec<&'static str> {
    let changed = doc.paragraph_command(pos(0, 0), pos(0, 0), REVIEW, command);
    let words = words(&changed.expect("changed"));
    assert_eq!(words.len(), 1);
    words[0].look.clone()
}

#[test]
fn the_text_of_a_change_is_what_a_reader_sees_of_it() {
    let doc = text(["one two", "last"]);
    let doc = doc.tracked_insert_text(pos(0, 4), "new\u{2028}and\there ", A.into(), DATE.into());
    let doc = doc
        .try_tracked_delete_range(pos(1, 0), pos(1, 4), A, DATE)
        .expect("a plain range")
        .doc;
    let words = words(&doc);
    assert_eq!(
        words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(),
        ["new and here ", "last"]
    );
    assert_eq!(words[0].holds, ["line-break", "tab", "space"]);
    assert!(words[1].holds.is_empty() && words[1].look.is_empty());
    let ids: Vec<u32> = doc.revision_entries().iter().map(|e| e.id).collect();
    assert_eq!([words[0].change, words[1].change], ids[..]);
}

#[test]
fn the_records_of_one_change_name_the_same_one() {
    let doc = text(["one two"]);
    let (doc, _) = doc.tracked_insert_multiline(pos(0, 4), "new\nlines ", A, DATE);
    let doc = doc
        .try_tracked_delete_range(pos(0, 0), pos(0, 3), A, DATE)
        .expect("a plain range")
        .doc;
    let entries = doc.revision_entries();
    let words = doc.change_words(&entries, &|| doc.note_markers());
    let of = |kind| {
        let of_kind = entries.iter().zip(&words);
        of_kind
            .filter(move |(e, _)| e.revision.kind == kind)
            .map(|(_, w)| w.change)
            .collect::<Vec<_>>()
    };
    let (inserted, deleted) = (of(RevisionKind::Insert), of(RevisionKind::Delete));
    assert_eq!(inserted.len(), 3);
    assert!(inserted.iter().all(|c| *c == inserted[0]));
    assert_eq!(deleted.len(), 1);
    assert_ne!(deleted[0], inserted[0]);
    /* The deletion was made last and stands first. */
    let first = words.iter().find(|w| w.place == 0).expect("a first one");
    assert_eq!((first.change, first.text.as_str()), (deleted[0], "one"));
    let mut places: Vec<usize> = words.iter().map(|w| w.place).collect();
    places.sort_unstable();
    assert_eq!(places, [0, 1, 2, 3]);
}

#[test]
fn a_long_text_is_cut_and_hidden_text_stays_out() {
    let long = "ع".repeat(1000);
    let doc = text([""]);
    let doc = doc.tracked_insert_text(pos(0, 0), &long, A.into(), DATE.into());
    assert_eq!(words(&doc)[0].text.chars().count(), 301);

    let doc = text(["one two three"]);
    let hidden = SpanStyle {
        vanish: Some(true),
        ..SpanStyle::default()
    };
    let doc = doc.apply_style(pos(0, 4), pos(0, 8), hidden);
    let doc = doc
        .try_tracked_delete_range(pos(0, 0), pos(0, 13), A, DATE)
        .expect("a plain range")
        .doc;
    let shown: String = words(&doc).into_iter().map(|w| w.text).collect();
    assert_eq!(shown, "one three");
}

#[test]
fn a_picture_a_break_and_a_space_are_named() {
    let picture = InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: "rId1".into(),
            width_emu: 1,
            height_emu: 1,
            media_key: None,
            framing: ImageFraming::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    let doc = text(["\u{fffc}\u{c} end"]);
    let doc = with_first(doc, |p| p.inline_objects.push(picture));
    let doc = doc
        .try_tracked_delete_range(pos(0, 0), pos(0, 5), A, DATE)
        .expect("a plain range")
        .doc;
    let words = words(&doc);
    assert_eq!(words[0].holds, ["picture", "page-break", "space"]);
    assert_eq!(words[0].text.trim(), "");
}

#[test]
fn a_table_row_reads_as_the_text_of_its_cells() {
    let doc = text(["before"]);
    let doc = doc.insert_table(BlockPath::top(1), 2, 2);
    let at = doc
        .blocks
        .iter()
        .position(|b| matches!(b, Block::Table(_)))
        .expect("a table") as u32;
    let cell = |row, col| {
        let path = BlockPath::top(at)
            .push(PathStep::Cell { row, col })
            .push(PathStep::Block(0));
        LogicalPos::new(path, 0)
    };
    let doc = doc.insert_text(cell(1, 0), "old row");
    let doc = doc.insert_text(cell(1, 1), "gone");
    let doc = doc.tracked_delete_row(BlockPath::top(at), 1, A, DATE);
    let words = words(&doc);
    assert_eq!(words[0].text, "old row gone");
    /* The text in it is not said twice. */
    assert_eq!(words.len(), 3);
    assert!(words[1..].iter().all(|w| w.text.is_empty()));
    assert!(words.iter().all(|w| w.change == words[0].change));
}

/// A row speaks for the tables in its cells too, and for no other row.
#[test]
fn a_row_speaks_for_all_that_is_in_it() {
    let doc = text(["before"]).insert_table(BlockPath::top(1), 40, 1);
    let is_table = |b: &Block| matches!(b, Block::Table(_));
    let at = doc.blocks.iter().position(is_table).expect("a table") as u32;
    let cell = |row| {
        let table = BlockPath::top(at);
        table.push(PathStep::Cell { row, col: 0 })
    };
    let doc = doc.insert_table(cell(7).push(PathStep::Block(1)), 2, 1);
    let nested = cell(7).push(PathStep::Block(1));
    let nested = nested.push(PathStep::Cell { row: 1, col: 0 });
    let doc = doc.insert_text(LogicalPos::new(nested.push(PathStep::Block(0)), 0), "deep");
    let doc = doc.insert_text(
        LogicalPos::new(cell(8).push(PathStep::Block(0)), 0),
        "other",
    );
    let doc = doc.tracked_delete_row(BlockPath::top(at), 7, A, DATE);
    let end = LogicalPos::new(cell(8).push(PathStep::Block(0)), 5);
    let doc = doc.tracked_insert_text(end, " row", A.into(), DATE.into());
    let words = words(&doc);
    let said = words.iter().map(|w| w.text.trim());
    let said: Vec<&str> = said.filter(|t| !t.is_empty()).collect();
    assert_eq!(said, ["deep", "row"]);
}

#[test]
fn formatting_is_said_as_word_says_it() {
    let doc = text(["one two three"]);
    let on = |patch: fn(&mut SpanStyle)| {
        let mut style = SpanStyle::default();
        patch(&mut style);
        style
    };
    assert_eq!(look(&doc, (0, 3), on(|s| s.bold = Some(true))), ["bold"]);
    /* "Italic, Underline, Font Size, Font Color, Highlight, Font" */
    let many = on(|s| {
        s.font_family = Some(FontFamily::Amiri);
        s.italic = Some(true);
        s.italic_cs = Some(true);
        s.color = Some([255, 0, 0, 255]);
        s.font_size = Some(18.0);
        s.highlight = Some([255, 255, 0, 255]);
        s.underline = Some(UnderlineStyle::Single);
    });
    let order = [
        "italic",
        "underline",
        "font-size",
        "font-color",
        "highlight",
        "font",
    ];
    assert_eq!(look(&doc, (0, 3), many), order);
    /* What was on is off, by saying so or by saying nothing. */
    let bold = doc.apply_style(pos(0, 0), pos(0, 13), on(|s| s.bold = Some(true)));
    assert_eq!(
        look(&bold, (0, 3), on(|s| s.bold = Some(false))),
        ["not-bold"]
    );
    let silent = with_first(bold.clone(), |p| p.spans.clear());
    let silent = with_first(silent, |p| {
        p.revisions.push(Revision {
            start: 0,
            end: 3,
            prev_attrs: Some(SpanStyle {
                bold: Some(true),
                underline: Some(UnderlineStyle::Single),
                vert_align: Some(VertAlign::Superscript),
                ..SpanStyle::default()
            }),
            ..ReviewStamp {
                author: A,
                date: DATE,
            }
            .format_change()
        });
    });
    assert_eq!(
        words(&silent)[0].look,
        ["not-bold", "not-underline", "not-superscript"]
    );
    /* Another kind of underline is an underline. */
    let single = on(|s| s.underline = Some(UnderlineStyle::Single));
    let lined = doc.apply_style(pos(0, 0), pos(0, 13), single);
    let double = on(|s| s.underline = Some(UnderlineStyle::Double));
    assert_eq!(look(&lined, (0, 3), double), ["underline"]);
}

#[test]
fn a_paragraphs_formatting_is_said_as_word_says_it() {
    let doc = text(["one"]);
    assert_eq!(
        paragraph_says(&doc, |d, a, b| d.try_set_alignment(a, b, Alignment::Center)),
        ["centered"]
    );
    let end = |d: &DocumentTree, a, b| d.try_set_alignment(a, b, Alignment::End);
    assert_eq!(paragraph_says(&doc, end), ["align-right"]);
    let rtl = doc.set_direction(pos(0, 0), pos(0, 0), TextDirection::Rtl);
    assert_eq!(paragraph_says(&rtl, end), ["align-left"]);
    assert_eq!(
        paragraph_says(&doc, |d, _, _| Some(with_first(d.clone(), |p| {
            for props in [&mut p.props, &mut p.direct_overrides] {
                props.indent.start_twips = 720;
                props.spacing.before_twips = 240;
                props.keep_next = Some(true);
            }
        }))),
        ["indent", "spacing", "line-and-page-breaks"]
    );
}

/// The shell has a word for every token, and no other token.
#[test]
fn the_shell_knows_every_token() {
    let types = include_str!("../../../packages/core/src/types.ts");
    let union = |name: &str| {
        let start = types.find(&format!("export type {name} =")).expect(name);
        let end = types[start..].find(';').expect("its end");
        let quoted = types[start..start + end].split('\'').skip(1).step_by(2);
        let mut tokens: Vec<&str> = quoted.collect();
        tokens.sort_unstable();
        tokens
    };
    let sorted = |list: &[&'static str]| {
        let mut list = list.to_vec();
        list.sort_unstable();
        list
    };
    assert_eq!(union("ChangedLook"), sorted(&LOOKS));
    assert_eq!(union("ChangedObject"), sorted(&HELD));
}
