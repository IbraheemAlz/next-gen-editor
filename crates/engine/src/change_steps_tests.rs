//! Issue #47 — the changes a reviewer goes through (`change_steps`).

use super::*;

const A: &str = "Reviewer A";
const B: &str = "Reviewer B";
const DATE: &str = "2026-12-24T07:00:00Z";
const LATER: &str = "2026-12-24T08:00:00Z";

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn text<const N: usize>(paragraphs: [&str; N]) -> DocumentTree {
    DocumentTree::from_paragraphs(paragraphs.map(str::to_owned))
}

/// Characters `a..b` of the first paragraph formatted in review mode.
fn formatted(
    doc: &DocumentTree,
    (a, b): (u32, u32),
    patch: &SpanStyle,
    author: &str,
    date: &str,
) -> DocumentTree {
    let targets = doc.range_targets(&pos(0, a), &pos(0, b));
    doc.tracked_apply_style_targets(&targets, patch.clone(), author, date)
}

fn body() -> StoryRef {
    StoryRef::body()
}

/// What each change covers, in the text of its story.
fn covered(doc: &DocumentTree) -> Vec<(RevisionKind, u32, u32, usize)> {
    doc.changes()
        .iter()
        .map(|c| (c.kind, c.start.offset, c.end.offset, c.ids.len()))
        .collect()
}

#[test]
fn text_typed_with_an_enter_in_it_is_one_change() {
    let doc = text(["one two"]);
    let (doc, _) = doc.tracked_insert_multiline(pos(0, 4), "new\nlines ", A, DATE);
    let changes = doc.changes();
    assert_eq!(changes.len(), 1, "{changes:#?}");
    assert_eq!(doc.revision_entries().len(), 3, "of three records");
    let c = &changes[0];
    assert_eq!((c.start.clone(), c.end.clone()), (pos(0, 4), pos(1, 6)));
    assert_eq!(c.ids.len(), 3);
    let (back, _) = doc.resolve_changes(&c.ids, false).expect("rejected");
    assert_eq!(back.to_plain_text(), "one two");
    assert!(!back.has_revisions());
}

/// The paragraph formatting in between is a change of its own and parts
/// neither.
#[test]
fn a_formatted_paragraph_parts_no_change_that_runs_through_it() {
    let doc = text(["one two"]);
    let (doc, _) = doc.tracked_insert_multiline(pos(0, 4), "new\nlines ", A, DATE);
    let review = Some(ReviewStamp {
        author: A,
        date: LATER,
    });
    let centred = doc.paragraph_command(pos(0, 0), pos(1, 0), review, |d, a, b| {
        d.try_set_alignment(a, b, Alignment::Center)
    });
    let doc = centred.expect("centred");
    let kinds: Vec<_> = doc
        .changes()
        .iter()
        .map(|c| (c.kind, c.ids.len()))
        .collect();
    use RevisionKind::{FormatChange, Insert};
    assert_eq!(kinds, [(Insert, 3), (FormatChange, 2)]);
}

/// Word for the web shows one card, "Replaced two with 2"; another author's
/// text behind it is a change of its own.
#[test]
fn a_replacement_is_one_change_and_authors_keep_theirs_apart() {
    let doc = text(["one two three"]);
    let doc = doc
        .try_tracked_delete_range(pos(0, 4), pos(0, 7), A, DATE)
        .expect("a plain range")
        .doc;
    let doc = doc.tracked_insert_text(pos(0, 7), "2", A.into(), DATE.into());
    let doc = doc.tracked_insert_text(pos(0, 8), "II", B.into(), DATE.into());
    use RevisionKind::{Delete, Insert};
    assert_eq!(covered(&doc), [(Delete, 4, 8, 2), (Insert, 8, 10, 1)]);
    let changes = doc.changes();
    assert_eq!([changes[0].replaced, changes[1].replaced], [true, false]);
    for id in &changes[0].ids {
        assert_eq!(doc.change_by_id(*id).as_ref(), Some(&changes[0]));
    }
    let (back, _) = doc.resolve_changes(&changes[0].ids, false).expect("back");
    assert_eq!(back.to_plain_text(), "one twoII three");
    /* A caret between two changes is in the one behind it; inside one, in
    that. */
    let at = |offset| {
        doc.change_at(&body(), &pos(0, offset))
            .map(|c| c.start.offset)
    };
    assert_eq!(at(5), Some(4));
    assert_eq!(at(7), Some(4), "in the middle of the replacement");
    assert_eq!(at(9), Some(8));
    assert_eq!(at(2), None);
    assert_eq!(at(10), Some(8), "right behind it");
}

/// What Word for the web shows as one card, by where the typed text stands: in
/// front of the deleted words too (Backspace, then typing); of three the first
/// two; a day later all the same; an Enter behind them is a change of its own.
#[test]
fn the_first_two_that_touch_are_a_replacement() {
    use RevisionKind::{Delete, Insert};
    let typed = |doc: DocumentTree, at, text: &str, date: &str| {
        doc.tracked_insert_text(pos(0, at), text, A.into(), date.into())
    };
    let struck = |doc: &DocumentTree, from, to| {
        let range = doc.try_tracked_delete_range(pos(0, from), pos(0, to), A, DATE);
        range.expect("a plain range").doc
    };
    let pairs = |doc: &DocumentTree| -> Vec<_> {
        let changes = doc.changes();
        changes
            .iter()
            .map(|c| (c.kind, c.start.offset, c.end.offset, c.replaced))
            .collect()
    };
    let old = struck(&text(["one old two"]), 4, 7);
    let before = typed(old.clone(), 4, "new", LATER);
    assert_eq!(pairs(&before), [(Insert, 4, 10, true)]);
    let (new, _) = before
        .resolve_changes(&before.changes()[0].ids, true)
        .expect("one decision");
    assert_eq!(new.to_plain_text(), "one new two");

    let both = typed(typed(old.clone(), 7, "II", DATE), 4, "I", DATE);
    assert_eq!(pairs(&both), [(Insert, 4, 8, true), (Insert, 8, 10, false)]);

    let twice = struck(&typed(text(["one old two"]), 7, "new", DATE), 4, 7);
    let twice = struck(&twice, 10, 14);
    assert_eq!(
        pairs(&twice),
        [(Delete, 4, 10, true), (Delete, 10, 14, false)]
    );

    let end = struck(&text(["one old", "two"]), 4, 7);
    let enter = end.tracked_split_paragraph(pos(0, 7), A, DATE);
    assert_eq!(
        pairs(&enter),
        [(Delete, 4, 7, false), (Insert, 7, 0, false)]
    );
}

#[test]
fn formatting_is_one_change_where_it_was_made_at_one_time() {
    let bold = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    let italic = SpanStyle {
        italic: Some(true),
        ..SpanStyle::default()
    };
    let doc = text(["one two three"]);
    let doc = doc.apply_style(pos(0, 0), pos(0, 3), bold);
    /* Over two runs in one go, then the next word later. */
    let doc = formatted(&doc, (0, 7), &italic, A, DATE);
    let doc = formatted(&doc, (7, 13), &italic, A, LATER);
    let changes = doc.changes();
    assert_eq!(
        covered(&doc)
            .iter()
            .map(|(_, a, b, _)| (*a, *b))
            .collect::<Vec<_>>(),
        [(0, 7), (7, 13)]
    );
    assert!(changes[0].ids.len() >= 2, "one per run: {changes:#?}");
}

#[test]
fn a_change_inside_another_is_a_step_of_its_own() {
    let doc = text(["base"]);
    let doc = doc.tracked_insert_text(pos(0, 4), " and more", A.into(), DATE.into());
    let italic = SpanStyle {
        italic: Some(true),
        ..SpanStyle::default()
    };
    let doc = formatted(&doc, (6, 8), &italic, B, DATE);
    let doc = doc.tracked_split_paragraph(pos(0, 13), A, DATE);
    let changes = doc.changes();
    assert_eq!(changes.len(), 2, "{changes:#?}");
    assert_eq!(changes[0].ids.len(), 2, "the text and the mark behind it");
    assert_eq!((changes[1].start.offset, changes[1].end.offset), (6, 8));
    let inner = doc.change_at(&body(), &pos(0, 7)).expect("the inner one");
    assert_eq!(inner.kind, RevisionKind::FormatChange);
}

#[test]
fn an_inserted_table_is_one_change_with_what_is_in_it() {
    let doc = text(["above", "below"]);
    let doc = doc.tracked_insert_table(BlockPath::top(1), 2, 2, A, DATE);
    let cell = |row, col| {
        BlockPath::top(1)
            .push(PathStep::Cell { row, col })
            .push(PathStep::Block(0))
    };
    let doc = doc.tracked_insert_text(
        LogicalPos::new(cell(0, 1), 0),
        "mine",
        A.into(),
        DATE.into(),
    );
    let doc = doc.tracked_insert_text(
        LogicalPos::new(cell(1, 0), 0),
        "theirs",
        B.into(),
        DATE.into(),
    );
    let changes = doc.changes();
    assert_eq!(changes.len(), 2, "{changes:#?}");
    let table = &changes[0];
    assert_eq!(table.rows, Some((BlockPath::top(1), 0, 1)));
    assert_eq!(table.ids.len(), 3, "two rows and the text of the first");
    assert_eq!(table.start.path, cell(0, 0));
    assert_eq!(table.end.path, cell(1, 1));
    assert_eq!(changes[1].start.path, cell(1, 0));
    let (gone, _) = doc.resolve_changes(&table.ids, false).expect("rejected");
    assert_eq!(gone.to_plain_text(), "above\nbelow");
    assert!(!gone.has_revisions());
}

#[test]
fn a_selection_decides_only_the_part_in_it() {
    let doc = text(["one two three", "last"]);
    let doc = doc.tracked_insert_text(pos(0, 3), " and a half", A.into(), DATE.into());
    /* " and", then the rest. */
    let targets = doc.range_targets(&pos(0, 0), &pos(0, 7));
    let (some, map) = doc
        .resolve_changes_in(&body(), &targets, false)
        .expect("a change is in it");
    assert_eq!(some.to_plain_text(), "one a half two three\nlast");
    assert_eq!(covered(&some), [(RevisionKind::Insert, 3, 10, 1)]);
    let caret = map.after(&some, &body(), &pos(0, 7));
    assert_eq!(caret.pos, pos(0, 3), "behind what went");
    let (kept, _) = doc
        .resolve_changes_in(&body(), &targets, true)
        .expect("a change is in it");
    assert_eq!(kept.to_plain_text(), doc.to_plain_text());
    assert_eq!(covered(&kept), [(RevisionKind::Insert, 7, 14, 1)]);
    let beside = doc.range_targets(&pos(1, 0), &pos(1, 4));
    assert!(doc.resolve_changes_in(&body(), &beside, true).is_none());
}

#[test]
fn a_selection_over_a_paragraphs_end_takes_its_mark_along() {
    let doc = text(["one two"]);
    let doc = doc.tracked_split_paragraph(pos(0, 3), A, DATE);
    let short = doc.range_targets(&pos(0, 0), &pos(0, 3));
    assert!(doc.resolve_changes_in(&body(), &short, false).is_none());
    let over = doc.range_targets(&pos(0, 0), &pos(1, 0));
    let (joined, _) = doc
        .resolve_changes_in(&body(), &over, false)
        .expect("the mark is in it");
    assert_eq!(joined.to_plain_text(), "one two");
}

#[test]
fn rows_are_decided_when_they_are_selected_whole() {
    let doc = text(["above", "below"]);
    let doc = doc.insert_table(BlockPath::top(1), 3, 2);
    let doc = doc.tracked_delete_row(BlockPath::top(1), 1, A, DATE);
    let table = BlockPath::top(1);
    let one_cell = doc.cell_rect_targets(&table, (1, 1), (0, 0));
    assert!(doc.resolve_changes_in(&body(), &one_cell, true).is_none());
    let row = doc.cell_rect_targets(&table, (1, 1), (0, 1));
    let (gone, _) = doc
        .resolve_changes_in(&body(), &row, true)
        .expect("the row is in it");
    assert_eq!(gone.table_at_path(&table).map(|t| t.rows.len()), Some(2));
}
