//! Issue #921 — paragraphs sorted by their text or by a field of it.

use crate::*;

fn body(lines: &[&str]) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = Vector::from_iter(lines.iter().map(|t| Block::Paragraph(line(t))));
    doc
}

fn line(text: &str) -> Paragraph {
    let doc = DocumentTree::from_text(text);
    doc.blocks[0].as_paragraph().expect("a paragraph").clone()
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn run(from: u32, to: u32) -> ParagraphRun {
    ParagraphRun {
        container: Vec::new(),
        from,
        to,
        accepted: false,
    }
}

fn by(field: Option<u32>, kind: SortKind, descending: bool) -> [ParagraphSortKey; 1] {
    [ParagraphSortKey {
        field,
        kind,
        descending,
    }]
}

const TEXT: SortKind = SortKind::Text;

fn texts(doc: &DocumentTree) -> Vec<String> {
    let paragraphs = doc.blocks.iter().filter_map(Block::as_paragraph);
    paragraphs.map(|p| p.text.clone()).collect()
}

fn sorted(doc: &DocumentTree, run: &ParagraphRun, keys: &[ParagraphSortKey]) -> DocumentTree {
    doc.try_sort_paragraphs(run, keys, TextSeparator::Tab, false)
        .expect("no refusal")
        .expect("another order")
}

#[test]
fn the_selected_paragraphs_change_places_and_the_others_stay() {
    let doc = body(&["z", "pear", "Äpfel", "apple 2", "", "a"]);
    let out = sorted(&doc, &run(1, 4), &by(None, TEXT, false));
    assert_eq!(texts(&out), ["z", "", "Äpfel", "apple 2", "pear", "a"]);
    let down = sorted(&doc, &run(1, 4), &by(None, TEXT, true));
    assert_eq!(texts(&down), ["z", "pear", "apple 2", "Äpfel", "", "a"]);
    /* What is in order already is no edit. */
    let again = out.try_sort_paragraphs(
        &run(1, 4),
        &by(None, TEXT, false),
        TextSeparator::Tab,
        false,
    );
    assert!(again.expect("no refusal").is_none());
    assert!(
        doc.try_sort_paragraphs(
            &run(2, 2),
            &by(None, TEXT, false),
            TextSeparator::Tab,
            false
        )
        .expect("no refusal")
        .is_none()
    );
}

#[test]
fn a_field_a_kind_a_second_key_and_a_heading() {
    let doc = body(&["name\tyear", "b\t9", "a\t10", "c\t9", "d"]);
    let keys = [
        ParagraphSortKey {
            field: Some(1),
            kind: SortKind::Number,
            descending: true,
        },
        ParagraphSortKey {
            field: Some(0),
            kind: TEXT,
            descending: true,
        },
    ];
    let out = doc
        .try_sort_paragraphs(&run(0, 4), &keys, TextSeparator::Tab, true)
        .expect("no refusal")
        .expect("another order");
    /* The line without that field counts as empty: last, going down. */
    assert_eq!(texts(&out), ["name\tyear", "a\t10", "c\t9", "b\t9", "d"]);
    let comma = body(&["x,2", "y,1"]);
    let by_second = by(Some(1), SortKind::Number, false);
    let out = comma.try_sort_paragraphs(&run(0, 1), &by_second, TextSeparator::Comma, false);
    assert_eq!(texts(&out.unwrap().unwrap()), ["y,1", "x,2"]);
}

#[test]
fn arabic_paragraphs_are_in_the_order_of_the_alphabet() {
    let doc = body(&["تفاح", "إجاص", "بُرتقال", "أناناس"]);
    let out = sorted(&doc, &run(0, 3), &by(None, TEXT, false));
    assert_eq!(texts(&out), ["إجاص", "أناناس", "بُرتقال", "تفاح"]);
}

#[test]
fn a_run_is_what_the_selection_reaches_in_one_container() {
    let doc = body(&["one", "two", "three"]).insert_table(BlockPath::top(3), 2, 2);
    let reached = |a, b| {
        doc.paragraph_run(&a, &b)
            .map(|r| (r.container.len(), r.from, r.to))
    };
    assert_eq!(
        reached(at(1, 2), at(0, 1)),
        Some((0, 0, 1)),
        "either way round"
    );
    assert_eq!(
        reached(at(0, 1), at(2, 0)),
        Some((0, 0, 1)),
        "the start of the third is not in it"
    );
    assert_eq!(reached(at(2, 0), at(2, 0)), Some((0, 2, 2)));
    let cell = |row, block| {
        let steps = vec![
            PathStep::Block(3),
            PathStep::Cell { row, col: 0 },
            PathStep::Block(block),
        ];
        LogicalPos::new(BlockPath { steps }, 0)
    };
    assert_eq!(
        reached(cell(1, 0), cell(1, 0)),
        Some((2, 0, 0)),
        "in the cell"
    );
    assert_eq!(
        reached(cell(0, 0), cell(1, 0)),
        Some((0, 3, 3)),
        "the table"
    );
    assert_eq!(reached(at(1, 0), cell(1, 0)), Some((0, 1, 3)));
    let keys = by(None, TEXT, false);
    let refused = doc.try_sort_paragraphs(&run(1, 3), &keys, TextSeparator::Tab, false);
    assert_eq!(refused.err(), Some(RunRefusal::Table));
    let none = doc.try_sort_paragraphs(&run(0, 2), &[], TextSeparator::Tab, false);
    assert_eq!(none.err(), Some(RunRefusal::BadKeys));
}

#[test]
fn a_section_break_or_an_open_field_among_them_is_refused() {
    let keys = by(None, TEXT, false);
    let mut doc = body(&["b", "a"]);
    let mut p = line("b");
    p.section_end = Some(Box::default());
    doc.blocks.set(0, Block::Paragraph(p));
    let out = doc.try_sort_paragraphs(&run(0, 1), &keys, TextSeparator::Tab, false);
    assert_eq!(out.err(), Some(RunRefusal::SectionBreak));

    let mut p = line("b");
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: 1,
        markers: vec![SourceMarker {
            xml: br#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#.to_vec(),
            ..SourceMarker::default()
        }],
        ..SourceMarkup::default()
    }));
    doc.blocks.set(0, Block::Paragraph(p));
    let out = doc.try_sort_paragraphs(&run(0, 1), &keys, TextSeparator::Tab, false);
    assert_eq!(out.err(), Some(RunRefusal::Field));
}

#[test]
fn comments_and_bookmarks_cover_what_they_covered() {
    let mut doc = body(&["head", "d", "bb", "ccc", "a"]);
    let range = |id, start, end| CommentRange { id, start, end };
    doc.comment_ranges.push(range(1, at(2, 1), at(2, 2)));
    doc.comment_ranges.push(range(2, at(1, 0), at(3, 1)));
    doc.comment_ranges.push(range(3, at(0, 1), at(2, 1)));
    let doc = doc
        .with_bookmark(&StoryRef::body(), "over", &at(1, 1), &at(2, 1))
        .and_then(|d| d.with_bookmark(&StoryRef::body(), "inside", &at(3, 1), &at(3, 3)))
        .expect("two bookmarks");
    let out = sorted(&doc, &run(1, 4), &by(None, TEXT, false));
    assert_eq!(texts(&out), ["head", "a", "bb", "ccc", "d"]);
    let ranges: Vec<_> = out
        .comment_ranges
        .iter()
        .map(|r| (r.id, r.start.clone(), r.end.clone()))
        .collect();
    assert_eq!(
        ranges,
        [
            (1, at(2, 1), at(2, 2)),
            /* Over d, bb, ccc: from the first of them to the last. */
            (2, at(2, 0), at(4, 1)),
            /* From the heading over d and bb. */
            (3, at(0, 1), at(4, 1)),
        ]
    );
    let mark = |name: &str| {
        let (_, b) = out.bookmark(name).expect(name);
        (b.start, b.end)
    };
    assert_eq!(mark("inside"), (at(3, 1), at(3, 3)));
    assert_eq!(mark("over"), (at(2, 0), at(4, 1)));
}

#[test]
fn the_items_of_a_list_are_numbered_in_their_new_order() {
    let doc = body(&["c", "a", "b"]);
    let doc = doc.toggle_list_on_range(at(0, 0), at(2, 1), numbering::ListSynthesisKind::Number);
    let markers = |d: &DocumentTree| -> Vec<Option<String>> {
        let paragraphs = d.blocks.iter().filter_map(Block::as_paragraph);
        paragraphs.map(|p| p.resolved_marker.clone()).collect()
    };
    let before = markers(&doc);
    assert!(before.iter().all(Option::is_some), "{before:?}");
    let out = sorted(&doc, &run(0, 2), &by(None, TEXT, false));
    assert_eq!(texts(&out), ["a", "b", "c"]);
    assert_eq!(markers(&out), before);
}
