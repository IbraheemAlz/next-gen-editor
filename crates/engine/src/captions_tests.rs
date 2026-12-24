use super::*;
use crate::FieldSpan;

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn caption(label: &str, text: &str) -> Caption {
    Caption {
        label: label.into(),
        text: text.into(),
        format: PageNumFormat::Decimal,
        above: false,
        without_label: false,
        chapter: None,
    }
}

fn doc_of(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()))
}

fn para(doc: &DocumentTree, block: u32) -> &Paragraph {
    doc.paragraph_at_path(&BlockPath::top(block))
        .expect("a paragraph")
}

/// The text of every paragraph, table cells in place.
fn texts(doc: &DocumentTree) -> Vec<String> {
    let mut out = Vec::new();
    for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| out.push(p.text.clone()));
    out
}

fn below(doc: &DocumentTree, block: u32, c: &Caption) -> DocumentTree {
    doc.insert_caption(&BlockPath::top(block), c, false, None)
        .expect("a caption")
        .0
}

/// `text` with the field `instruction` over the bytes `range`.
fn with_field(text: &str, range: std::ops::Range<u32>, instruction: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        fields: vec![Field {
            start: range.start,
            end: range.end,
            instruction: instruction.into(),
            span: None,
            source: None,
        }],
        ..Default::default()
    }
}

/// One paragraph per instruction, each showing `?`, then renumbered.
fn renumbered(instructions: &[&str]) -> Vec<String> {
    let doc = DocumentTree::from_rich_paragraphs(
        instructions
            .iter()
            .map(|i| with_field("?", 0..1, i))
            .collect::<Vec<_>>(),
    );
    texts(&doc.renumber_sequences(None).unwrap_or(doc))
}

#[test]
fn a_caption_is_the_label_a_seq_field_and_the_text_in_words_style() {
    let doc = doc_of(&["picture", "text"]);
    let (out, caret) = doc
        .insert_caption(
            &BlockPath::top(0),
            &caption("Figure", "A chart "),
            false,
            None,
        )
        .expect("a caption");
    let p = para(&out, 1);
    assert_eq!(p.text, "Figure 1 A chart");
    assert_eq!(caret, at(1, 16));
    let [f] = p.fields.as_slice() else {
        panic!("one field: {:?}", p.fields)
    };
    assert_eq!((f.start, f.end), (7, 8));
    assert_eq!(f.instruction, "SEQ Figure \\* ARABIC");
    let id = p.style_id.as_deref().expect("a style");
    let style = &out.styles[id];
    assert_eq!((id, style.name.as_str()), ("Caption", "caption"));
    assert_eq!(style.next.as_deref(), Some("Normal"));
    assert_eq!(style.run.font_size, Some(9.0));
    assert_eq!(style.run.italic, Some(true));
    assert_eq!(p.props.spacing.after_twips, 200);
    assert_eq!(texts(&out), ["picture", "Figure 1 A chart", "text"]);
}

/// An undo step holds what the edit changed: the captions behind the new one
/// get their numbers, the text between them stays the very same.
#[test]
fn a_new_caption_copies_the_captions_behind_it_and_no_more() {
    let mut doc = doc_of(&["text"; 60]);
    for block in [50, 30] {
        doc = below(&doc, block, &caption("Figure", "old"));
    }
    let doc = doc.renumber_sequences(None).unwrap_or(doc);
    let out = below(&doc, 10, &caption("Figure", "new"));
    let there = |b: &&std::sync::Arc<Block>| {
        let mut before = doc.blocks.iter_shared();
        !before.any(|a| std::sync::Arc::ptr_eq(a, b))
    };
    let new = out.blocks.iter_shared().filter(there);
    let new: Vec<&str> = new.filter_map(|b| Some(&*b.as_paragraph()?.text)).collect();
    assert_eq!(new, ["Figure 1 new", "Figure 2 old", "Figure 3 old"]);
}

#[test]
fn text_goes_straight_behind_the_number_unless_it_is_a_word() {
    let doc = doc_of(&["picture"]);
    let text = |c: &Caption| para(&below(&doc, 0, c), 1).text.clone();
    assert_eq!(text(&caption("Figure", ": A chart")), "Figure 1: A chart");
    assert_eq!(text(&caption("Figure", "")), "Figure 1");
    assert_eq!(text(&caption("My  Label", "x")), "My  Label 1 x");
    let bare = Caption {
        without_label: true,
        format: PageNumFormat::UpperRoman,
        ..caption("Figure", "x")
    };
    assert_eq!(text(&bare), "I x");
    assert!(
        doc.insert_caption(&BlockPath::top(0), &caption("  ", "x"), false, None)
            .is_none()
    );
}

#[test]
fn a_new_caption_renumbers_only_the_ones_behind_it() {
    let doc = doc_of(&["a", "b", "c"]);
    let doc = below(&doc, 2, &caption("Figure", "third"));
    let doc = below(&doc, 0, &caption("Figure", "first"));
    let mut doc = below(&doc, 0, &caption("Table", "a table"));
    assert_eq!(
        texts(&doc),
        [
            "a",
            "Table 1 a table",
            "Figure 1 first",
            "b",
            "c",
            "Figure 2 third"
        ]
    );
    let mut blocks = doc.blocks.clone();
    for b in blocks.iter_mut() {
        if let Block::Paragraph(p) = b {
            p.dirty = false;
        }
    }
    doc.blocks = blocks;
    let doc = below(&doc, 3, &caption("Figure", "second"));
    assert_eq!(texts(&doc)[4..], ["Figure 2 second", "c", "Figure 3 third"]);
    let dirty: Vec<bool> = doc
        .blocks
        .iter()
        .map(|b| b.as_paragraph().is_some_and(|p| p.dirty))
        .collect();
    assert_eq!(dirty, [false, false, false, false, true, false, true]);
    assert!(
        doc.renumber_sequences(None).is_none(),
        "nothing left to number"
    );
}

#[test]
fn the_switches_of_a_seq_field_count_as_in_word() {
    assert_eq!(
        renumbered(&[
            "SEQ Figure",
            " seq  figure \\* roman ",
            "SEQ Figure \\c \\* MERGEFORMAT",
            "SEQ Figure \\r 27 \\* ALPHABETIC",
            "SEQ Figure \\n \\* alphabetic",
            "SEQ Table",
        ]),
        ["1", "ii", "2", "AA", "bb", "1"]
    );
    /* A spelling we do not have, and a number taken from a bookmark: the
    result stands. The first one counts all the same. */
    assert_eq!(
        renumbered(&[
            "SEQ Figure \\* CardText",
            "SEQ Figure",
            "SEQ Figure _Ref1",
            "SEQ Figure"
        ]),
        ["?", "2", "?", "3"]
    );
}

#[test]
fn a_heading_of_the_named_level_starts_the_numbers_over() {
    let heading = |level: u8| Paragraph {
        text: "heading".into(),
        style_id: Some(format!("Heading{level}")),
        ..Default::default()
    };
    let figure = || with_field("?", 0..1, "SEQ Figure \\s 1");
    let doc = DocumentTree::from_rich_paragraphs(vec![
        figure(),
        heading(1),
        figure(),
        heading(2),
        figure(),
        heading(1),
        figure(),
    ]);
    let numbers: Vec<String> = texts(&doc.renumber_sequences(None).expect("numbers"))
        .into_iter()
        .filter(|t| t != "heading")
        .collect();
    assert_eq!(numbers, ["1", "1", "2", "1"]);
}

#[test]
fn a_caption_beside_a_table_stands_outside_it_and_one_in_a_cell_inside() {
    let doc = doc_of(&["before", "after"]).insert_table(BlockPath::top(1), 1, 2);
    let above = Caption {
        above: true,
        ..caption("Table", "Totals")
    };
    let (doc, _) = doc
        .insert_caption(&BlockPath::top(1), &above, false, None)
        .expect("above the table");
    assert_eq!(texts(&doc), ["before", "Table 1 Totals", "", "", "after"]);
    assert_eq!(para(&doc, 1).props.keep_next, Some(true));

    /* The empty paragraph of a cell becomes the caption. */
    let cell = BlockPath {
        steps: vec![
            PathStep::Block(2),
            PathStep::Cell { row: 0, col: 1 },
            PathStep::Block(0),
        ],
    };
    let (doc, caret) = doc
        .insert_caption(&cell, &caption("Table", "Inside"), false, None)
        .expect("in the cell");
    assert_eq!(
        texts(&doc),
        ["before", "Table 1 Totals", "", "Table 2 Inside", "after"]
    );
    assert_eq!(caret, LogicalPos::new(cell.clone(), 14));
    /* And a paragraph with text gets it below, in the same cell. */
    let (doc, caret) = doc
        .insert_caption(&cell, &caption("Table", "Next"), false, None)
        .expect("below it");
    assert_eq!(
        texts(&doc)[2..],
        ["", "Table 2 Inside", "Table 3 Next", "after"]
    );
    assert_eq!(caret.path.last_block_index(), Some(1));
}

#[test]
fn the_picture_stays_with_a_caption_below_it_in_its_section() {
    let mut doc = doc_of(&["\u{FFFC}", "next section"]);
    let picture = InlineKind::Image {
        rel_id: "rId1".into(),
        width_emu: 914_400,
        height_emu: 914_400,
        media_key: None,
        framing: Default::default(),
    };
    doc.blocks = doc
        .with_paragraph(&BlockPath::top(0), |p| {
            p.inline_objects.push(crate::InlineObject {
                at: 0,
                kind: picture,
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            });
            p.section_end = Some(Box::default());
        })
        .expect("the picture")
        .blocks;
    let out = below(&doc, 0, &caption("Figure", ""));
    assert_eq!(para(&out, 0).props.keep_next, Some(true));
    assert!(para(&out, 0).section_end.is_none());
    assert!(para(&out, 1).section_end.is_some(), "the break is behind");
    assert_eq!(para(&out, 1).props.keep_next, None);
}

#[test]
fn an_arabic_caption_is_right_to_left_and_counts_by_its_own_label() {
    let doc = doc_of(&["صورة"]);
    let (doc, _) = doc
        .insert_caption(&BlockPath::top(0), &caption("شكل", "المخطط"), true, None)
        .expect("a caption");
    let p = para(&doc, 1);
    assert_eq!(p.text, "شكل 1 المخطط");
    assert_eq!(p.fields[0].instruction, "SEQ شكل \\* ARABIC");
    assert_eq!(p.direct_overrides.direction, Some(TextDirection::Rtl));
    assert_eq!(
        doc.caption_labels(&BlockPath::top(2), None),
        [CaptionLabel {
            label: "شكل".into(),
            above: 2,
            below: 2
        }]
    );
}

#[test]
fn the_labels_in_use_say_which_number_comes_next() {
    let doc = doc_of(&["a", "b"]);
    let doc = below(&doc, 1, &caption("My Label", "x"));
    let doc = below(&doc, 0, &caption("Figure", "x"));
    /* a, Figure 1, b, My Label 1 */
    let label = |label: &str, above, below| CaptionLabel {
        label: label.into(),
        above,
        below,
    };
    let beside = |block| doc.caption_labels(&BlockPath::top(block), None);
    assert_eq!(beside(0)[0], label("Figure", 1, 1));
    assert_eq!(beside(1)[0], label("Figure", 1, 2), "beside the caption");
    assert_eq!(beside(2), [label("Figure", 2, 2), label("My Label", 1, 1)]);
}

#[test]
fn a_text_box_counts_where_it_is_anchored() {
    let boxed = with_field("Figure 9", 7..8, "SEQ Figure");
    let mut host = with_field("Figure 9", 7..8, "SEQ Figure");
    host.text.push('\u{FFFC}');
    host.inline_objects.push(crate::InlineObject {
        at: 8,
        kind: InlineKind::TextBox {
            width_emu: 914_400,
            height_emu: 914_400,
            story: Box::new(crate::TextBoxStory {
                body: vec![Block::Paragraph(boxed)],
                ..Default::default()
            }),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    let doc = DocumentTree::from_rich_paragraphs(vec![
        with_field("Figure 9", 7..8, "SEQ Figure"),
        host,
        with_field("Figure 9", 7..8, "SEQ Figure"),
    ]);
    let doc = doc.renumber_sequences(None).expect("numbers");
    assert_eq!(texts(&doc), ["Figure 1", "Figure 3\u{FFFC}", "Figure 4"]);
    let in_box = StoryRef {
        boxes: vec![(BlockPath::top(1), 8)],
        ..Default::default()
    };
    let story = doc.story_tree(&in_box).expect("the box");
    assert_eq!(texts(&story), ["Figure 2"]);
}

#[test]
fn a_recorded_caption_can_be_rejected_and_accepted() {
    let review = Some(ReviewStamp {
        author: "R",
        date: "2026-12-24T04:00:00Z",
    });
    let table = |t: &DocumentTree, at: u32| t.insert_table(BlockPath::top(at), 1, 1);
    let above = |c: Caption| Caption { above: true, ..c };
    let figure = || caption("Figure", "new");
    let cases: Vec<(&str, DocumentTree, u32, Caption)> = vec![
        ("below", doc_of(&["a", "b"]), 0, figure()),
        ("below the last", doc_of(&["a", "b"]), 1, figure()),
        ("above", doc_of(&["a", "b"]), 1, above(figure())),
        ("in place", doc_of(&["a", "", "b"]), 1, figure()),
        (
            "above a table",
            table(&doc_of(&["a", "b"]), 1),
            1,
            above(figure()),
        ),
        ("below a table", table(&doc_of(&["a", "b"]), 1), 1, figure()),
        (
            "between two tables",
            table(&table(&doc_of(&["a", "b"]), 1), 1),
            1,
            figure(),
        ),
    ];
    for (what, doc, block, c) in cases {
        let (out, _) = doc
            .insert_caption(&BlockPath::top(block), &c, false, review)
            .expect(what);
        assert!(out.has_revisions(), "{what}");
        let rejected = out.resolve_all_revisions(false);
        assert_eq!(texts(&rejected), texts(&doc), "{what}: rejected");
        let styles = |d: &DocumentTree| -> Vec<Option<String>> {
            let mut out = Vec::new();
            for_each_paragraph_nested(d.blocks.iter(), &mut |_, p| out.push(p.style_id.clone()));
            out
        };
        assert_eq!(styles(&rejected), styles(&doc), "{what}: the styles");
        let plain = doc
            .insert_caption(&BlockPath::top(block), &c, false, None)
            .expect(what)
            .0;
        assert_eq!(
            texts(&out.resolve_all_revisions(true)),
            texts(&plain),
            "{what}: accepted"
        );
    }
}

#[test]
fn fields_that_are_no_captions_are_left_alone() {
    let head = Field {
        span: Some(FieldSpan::Head),
        ..with_field("", 0..0, "SEQ Figure").fields.remove(0)
    };
    assert!(Sequence::of(&head).is_none(), "not a local field");
    let doc = DocumentTree::from_rich_paragraphs(vec![with_field("7", 0..1, "PAGE")]);
    assert!(doc.renumber_sequences(None).is_none());
    assert!(doc.caption_labels(&BlockPath::top(0), None).is_empty());
    assert!(caption_field(&with_field("7", 0..1, "SEQ my_label"), "My Label").is_some());
    assert!(caption_field(&with_field("7", 0..1, "SEQ Table"), "Figure").is_none());
}

#[test]
fn arabic_letters_number_captions_and_keep_their_switch() {
    let letters = Caption {
        format: PageNumFormat::ArabicAbjad,
        ..caption("شكل", "رسم")
    };
    let doc = below(&doc_of(&["a"]), 0, &letters);
    let doc = below(&doc, 1, &letters);
    let doc = below(&doc, 2, &letters);
    assert_eq!(texts(&doc), ["a", "شكل أ رسم", "شكل ب رسم", "شكل ج رسم"]);
    assert_eq!(
        para(&doc, 1).fields[0].instruction,
        "SEQ شكل \\* ArabicAbjad"
    );
    assert!(doc.renumber_sequences(None).is_none());
}
