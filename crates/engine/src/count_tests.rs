//! Issue #717 — the document counts (images, words, characters) reach
//! tables nested in cells and the referenced footnote / endnote stories.
//! Issue #788 — what counts, what a word is and what a selection counts are
//! Word for the web's (measured 2026-12-24, `text_count` module docs).

use super::*;

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

fn image(at: u32, rel: &str) -> InlineObject {
    InlineObject {
        at,
        kind: InlineKind::Image {
            rel_id: rel.into(),
            width_emu: 1,
            height_emu: 1,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }
}

fn table(cells: Vec<Vec<Block>>) -> Block {
    Block::Table(Table {
        grid: vec![1000; cells.len()],
        rows: vec![TableRow {
            cells: cells
                .into_iter()
                .map(|blocks| TableCell {
                    blocks,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

/// A body table whose only cell holds a table whose cell holds `inner`.
fn nested(inner: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::from_text("top");
    d.blocks
        .push_back(table(vec![vec![para("outer cell"), table(vec![inner])]]));
    d
}

#[test]
fn a_picture_in_a_nested_table_is_counted() {
    let mut pictured = Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![image(0, "deep")],
        ..Default::default()
    };
    let d = nested(vec![Block::Paragraph(pictured.clone())]);
    assert_eq!(d.count_framed_objects(), 1, "the nested cell's picture");
    assert_eq!(d.count_floating_images(), 0);

    if let Some(io) = pictured.inline_objects.first_mut() {
        io.anchor = Some(Box::new(FloatAnchor::default()));
    }
    let d = nested(vec![Block::Paragraph(pictured)]);
    assert_eq!(d.count_floating_images(), 1, "a floating one too");
}

#[test]
fn words_and_characters_of_a_nested_table_are_counted() {
    let d = nested(vec![para("deep inner words")]);
    /* "top" + "outer cell" + "deep inner words" */
    assert_eq!(d.word_count(), 1 + 2 + 3);
    assert_eq!(d.character_count(), 3 + 10 + 16);
}

#[test]
fn a_continuation_cell_paints_nothing_and_counts_nothing() {
    let mut d = DocumentTree::from_text("top");
    d.blocks.push_back(Block::Table(Table {
        grid: vec![1000],
        rows: vec![
            TableRow {
                cells: vec![TableCell {
                    props: CellProperties {
                        v_merge: VMergeRole::Restart,
                        ..Default::default()
                    },
                    blocks: vec![para("shown")],
                    ..Default::default()
                }],
                ..Default::default()
            },
            TableRow {
                cells: vec![TableCell {
                    props: CellProperties {
                        v_merge: VMergeRole::Continue,
                        ..Default::default()
                    },
                    blocks: vec![para("hidden words here")],
                    ..Default::default()
                }],
                ..Default::default()
            },
        ]
        .into(),
        ..Default::default()
    }));
    assert_eq!(d.word_count(), 2);
}

#[test]
fn note_text_is_counted_text_box_text_is_not_and_objects_are_not_characters() {
    let d = DocumentTree::from_text("one two");
    assert_eq!((d.word_count(), d.character_count()), (2, 7));

    /* Issue #788 — a text box is not counted; its anchor is no character. */
    let (d, host, at) =
        d.insert_text_box_at(LogicalPos::new(BlockPath::top(0), 7), 914_400, 914_400);
    let d = d.with_updated_text_box(&host, at, vec![para("box words")]);
    assert_eq!((d.word_count(), d.character_count()), (2, 7));

    /* A footnote: the reference mark and the note's own mark are
    objects; the note text counts. */
    let (mut d, id) = d.insert_note_at(LogicalPos::new(BlockPath::top(0), 3), NoteKind::Footnote);
    let story = d
        .footnote_stories
        .get_mut(&(id as i32))
        .expect("the minted note");
    if let Some(Block::Paragraph(p)) = story.body.first_mut() {
        p.text.push_str("note text here");
    }
    /* The note body opens with its self-mark and a space. */
    assert_eq!(d.word_count(), 2 + 3);
    assert_eq!(d.character_count(), 7 + 1 + 14);

    /* An unreferenced (orphan / separator) note never counts. */
    d.footnote_stories.insert(
        -1,
        NoteStory {
            id: -1,
            body: vec![para("separator words never counted")],
            ..Default::default()
        },
    );
    assert_eq!(d.word_count(), 2 + 3);
}

#[test]
fn headers_and_footers_are_not_counted() {
    let mut d = DocumentTree::from_text("one two");
    for (rid, header) in [("rH", true), ("rF", false)] {
        let parts = if header {
            &mut d.headers
        } else {
            &mut d.footers
        };
        parts.insert(rid.into(), vec![para("three four five")]);
        d = d.set_section_hf_ref_at(
            LogicalPos::new(BlockPath::top(0), 0),
            header,
            HeaderFooterRole::Default,
            Some(rid),
        );
    }
    assert_eq!((d.word_count(), d.character_count()), (2, 7));
}

/// The measured lines, plus the cases the module docs decide.
#[test]
fn a_word_is_what_word_for_the_web_counts() {
    for (text, words) in [
        ("2 it\u{2019}s don't", 3),
        ("3 a-b c\u{2013}d e\u{2014}f", 6),
        ("4 x/y 1,234.50", 3),
        ("6 a\u{A0}b", 3),
        ("7 \u{4F60}\u{597D}\u{4E16}\u{754C}", 5),
        ("8 - \u{2022} .", 4),
        ("", 0),
        ("   \t ", 0),
        ("Hello, brave new world!", 4),
        ("one, two, three, four, five.", 5),
        /* Arabic with harakat, and words around a soft line break. */
        (
            "\u{645}\u{64E}\u{631}\u{652}\u{62D}\u{64E}\u{628}\u{64B}\u{627} \u{628}\u{643}",
            2,
        ),
        ("one\u{2028}two", 2),
        /* Dashes: alone they are a sign, at a word's end nothing more. */
        ("a \u{2013} b", 3),
        ("a\u{2014} b", 2),
        ("a\u{2013}\u{2014}b", 2),
        ("\u{2013}\u{2014}", 1),
        /* Ideographs beside other text, their punctuation, kana. */
        ("abc\u{4F60}def", 3),
        ("\u{4F60}\u{597D}\u{FF0C}\u{4E16}\u{754C}\u{3002}", 6),
        ("\u{3053}\u{308C}\u{306F}\u{30DA}\u{30F3}", 5),
        /* An object ends a word; invisible characters do nothing. */
        ("ab\u{FFFC}cd", 2),
        ("\u{FFFC}", 0),
        (
            "\u{645}\u{6CC}\u{200C}\u{62E}\u{648}\u{627}\u{647}\u{645} \u{200F} x",
            2,
        ),
    ] {
        assert_eq!(
            DocumentTree::from_text(text).word_count(),
            words,
            "{text:?}"
        );
    }
    /* Thai has no spaces: the dictionary finds more than one word. */
    let thai = DocumentTree::from_text(
        "\u{E2A}\u{E27}\u{E31}\u{E2A}\u{E14}\u{E35}\u{E0A}\u{E32}\u{E27}\u{E42}\u{E25}\u{E01}",
    );
    assert!(thai.word_count() > 1, "{}", thai.word_count());
}

fn revision(kind: RevisionKind, start: u32, end: u32) -> Revision {
    Revision {
        start,
        end,
        ..tracked::mark_change(kind, "Reviewer", "2026-12-24T03:00:00Z")
    }
}

#[test]
fn tracked_deletions_are_not_counted_insertions_are() {
    let mut p = Paragraph {
        text: "one two three four".into(),
        ..Default::default()
    };
    p.revisions = vec![
        revision(RevisionKind::Insert, 0, 4),
        revision(RevisionKind::Delete, 4, 8),
    ];
    let mut d = DocumentTree::from_text("");
    d.blocks = [Block::Paragraph(p.clone())].into_iter().collect();
    assert_eq!(d.word_count(), 3);
    assert_eq!(d.character_count(), "one three four".len() as u32);

    /* A deletion inside a word leaves ONE word; a moved-away word is gone. */
    p.revisions = vec![
        revision(RevisionKind::MoveFrom, 8, 18),
        revision(RevisionKind::Delete, 1, 5),
    ];
    d.blocks = [Block::Paragraph(p)].into_iter().collect();
    assert_eq!(d.word_count(), 1, "`owo`");
    assert_eq!(d.character_count(), 4);

    /* A row recorded as deleted. */
    let mut t = table(vec![vec![para("a b")], vec![para("c")]]);
    let mut doc = DocumentTree::from_text("top");
    doc.blocks.push_back(t.clone());
    assert_eq!(doc.word_count(), 4);
    if let Block::Table(t) = &mut t {
        t.rows[0].props.revisions = vec![revision(RevisionKind::Delete, 0, 0)];
    }
    doc.blocks[1] = t;
    assert_eq!(doc.word_count(), 1);
    let whole = doc.range_targets(
        &LogicalPos::new(BlockPath::top(0), 0),
        &doc.end_of_document(),
    );
    assert_eq!(doc.words_in(&whole), 1, "the selection agrees");
}

/// A selection counts its own text by the same rule: a word it covers a part
/// of counts, notes do not.
#[test]
fn a_selection_counts_the_words_it_reaches() {
    let d = DocumentTree::from_text("one two three");
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    for (lo, hi, words) in [
        (0, 13, 3),
        (0, 3, 1),
        (4, 7, 1),
        (5, 6, 1),
        (1, 9, 3),
        (3, 4, 0),
    ] {
        assert_eq!(
            d.words_in(&d.range_targets(&at(lo), &at(hi))),
            words,
            "{lo}..{hi}"
        );
    }
    let (mut d, id) = d.insert_note_at(at(3), NoteKind::Footnote);
    if let Some(story) = d.footnote_stories.get_mut(&(id as i32))
        && let Some(Block::Paragraph(p)) = story.body.first_mut()
    {
        p.text.push_str("note text here");
    }
    d.blocks
        .push_back(table(vec![vec![para("a b")], vec![para("c-d")]]));
    let all = d.range_targets(&at(0), &d.end_of_document());
    assert_eq!((d.words_in(&all), d.word_count()), (3 + 3, 3 + 3 + 3));
}

/// `cargo test -p engine --release profile_text_counts -- --ignored --nocapture`
#[test]
#[ignore = "timing, not a check"]
fn profile_text_counts() {
    let line = "The quick brown fox jumps over the lazy dog, \u{645}\u{631}\u{62D}\u{628}\u{627} \
                \u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645} and it's well-known. "
        .repeat(5);
    let mut d = DocumentTree::from_text("");
    /* 4 000 paragraphs are the 500-page fixture (`tools/perf-fixtures`). */
    d.blocks = (0..4_000).map(|_| para(&line)).collect();
    let all = d.range_targets(&LogicalPos::new(BlockPath::top(0), 0), &d.end_of_document());
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let n = d.text_counts();
        let whole = t.elapsed();
        let t = std::time::Instant::now();
        let selected = d.words_in(&all);
        eprintln!(
            "{n:?} in {whole:?}; Select All {selected} words in {:?}",
            t.elapsed()
        );
    }
}
