//! Issue #47 — where a paragraph changed, in All Markup and in Simple Markup.

use super::*;

const A: &str = "Reviewer A";
const DATE: &str = "2026-12-24T07:00:00Z";

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn text<const N: usize>(paragraphs: [&str; N]) -> DocumentTree {
    DocumentTree::from_paragraphs(paragraphs.map(str::to_owned))
}

fn cell(row: u32, col: u32, offset: u32) -> LogicalPos {
    let path = BlockPath::top(1)
        .push(PathStep::Cell { row, col })
        .push(PathStep::Block(0));
    LogicalPos::new(path, offset)
}

fn delete(doc: &DocumentTree, a: LogicalPos, b: LogicalPos) -> DocumentTree {
    let deleted = doc.try_tracked_delete_range(a, b, A, DATE);
    deleted.expect("a range review mode records").doc
}

fn simple(doc: &DocumentTree) -> DocumentTree {
    let lens = ReviewLens::new(doc, ReviewView::SimpleMarkup).expect("changes");
    DocumentTree::clone(lens.shown())
}

/// The changed places of every paragraph that has one, with its text.
fn places(doc: &DocumentTree) -> Vec<(String, Vec<(u32, u32)>)> {
    let mut out = Vec::new();
    nesting::for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| {
        let places = p.changed_places();
        if !places.is_empty() {
            out.push((p.text.clone(), places));
        }
    });
    out
}

/// `one [del: two ]three[ins:!]` / `next` with its mark deleted / `last`.
fn reviewed() -> DocumentTree {
    let doc = delete(
        &text(["one two three", "next", "last"]),
        pos(0, 4),
        pos(0, 8),
    );
    let doc = doc.tracked_insert_text(pos(0, 13), "!", A.into(), DATE.into());
    delete(&doc, pos(1, 4), pos(2, 0))
}

#[test]
fn in_all_markup_the_tracked_changes_say_where() {
    assert_eq!(
        places(&reviewed()),
        [
            ("one two three!".into(), vec![(4, 8), (13, 14)]),
            ("next".into(), vec![(4, 4)]),
        ]
    );
}

#[test]
fn simple_markup_keeps_the_places_of_what_it_shows_as_accepted() {
    let doc = reviewed();
    assert_eq!(
        places(&simple(&doc)),
        [
            ("one three!".into(), vec![(4, 4), (9, 10)]),
            ("nextlast".into(), vec![(4, 4)]),
        ]
    );
    for view in [ReviewView::NoMarkup, ReviewView::Original] {
        let lens = ReviewLens::new(&doc, view).expect("changes");
        assert_eq!(places(lens.shown()), [], "{view:?} shows none");
    }
    assert!(!doc.blocks.iter().any(|b| {
        let p = b.as_paragraph().expect("a paragraph");
        !p.changed.is_empty()
    }));
}

#[test]
fn a_formatting_change_marks_its_text_and_a_paragraph_change_the_whole_paragraph() {
    let doc = text(["one two", "three"]);
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let targets = doc.range_targets(&pos(0, 4), &pos(0, 7));
    let doc = doc.tracked_apply_style_targets(&targets, bold, A, DATE);
    assert_eq!(places(&simple(&doc)), [("one two".into(), vec![(4, 7)])]);
}

#[test]
fn rows_are_marked_where_they_are_and_where_they_were() {
    let doc = text(["before", "after"]).insert_table(BlockPath::top(1), 2, 1);
    let doc = doc.insert_text(cell(0, 0, 0), "first");
    let doc = doc.insert_text(cell(1, 0, 0), "second");
    let added = doc.tracked_insert_row(BlockPath::top(1), 1, A, DATE);
    let shown = places(&simple(&added));
    assert_eq!(shown, [(String::new(), vec![ALL_CHANGED])], "the new row");
    let gone = doc.tracked_delete_row(BlockPath::top(1), 0, A, DATE);
    let shown = places(&simple(&gone));
    let [(text, places)] = shown.as_slice() else {
        panic!("one paragraph beside the row that is gone: {shown:?}");
    };
    assert_eq!(text, "second");
    assert!(places.iter().all(|&(a, b)| a == b && a == 0), "{places:?}");
}

#[test]
fn a_change_in_a_note_marks_the_note() {
    let doc = text(["body"]);
    let (doc, id) = doc.insert_note_at(pos(0, 4), NoteKind::Footnote);
    let story = StoryRef::of(StoryRoot::Note(NoteKind::Footnote, id as i32));
    let note = doc.story_tree(&story).expect("the note");
    let end = note.blocks[0].as_paragraph().expect("text").text.len() as u32;
    let edited = note.tracked_insert_text(pos(0, end), "said", A.into(), DATE.into());
    let doc = doc.with_story_edit(&story, &edited).expect("in place");
    let shown = simple(&doc).story_tree(&story).expect("the note");
    let marked: Vec<_> = places(&shown).into_iter().map(|(_, at)| at).collect();
    assert_eq!(marked, [vec![(end, end + 4)]]);
    assert_eq!(places(&simple(&doc)), [], "and not the body");
}
