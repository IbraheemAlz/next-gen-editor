//! Issue #133 — from a reference to its note and back, by command and by a
//! double-click: in the body and in a cell, right to left, in review mode.
//! With real keys and clicks: `note-navigation.spec.ts`.

use super::cell_note_tests::{caret_at, in_cell, insert, ok, typed};
use super::*;
use engine::NoteKind;

const KINDS: [NoteKind; 2] = [NoteKind::Footnote, NoteKind::Endnote];

fn body(block: u32, offset: u32) -> BridgeLogicalPos {
    bpos_top(block, offset)
}

fn selected(evt: Event) -> (BridgeLogicalPos, BridgeLogicalPos) {
    match evt {
        Event::SelectionChanged { range, .. } => (range.start, range.end),
        other => panic!("no selection: {other:?}"),
    }
}

fn go(e: &mut Engine) -> (BridgeLogicalPos, BridgeLogicalPos) {
    selected(ok(e, Command::GoToNote))
}

fn note(e: &Engine) -> Option<(NoteKind, i32)> {
    match e.active_story {
        StoryTarget::Note { kind, id, .. } => Some((kind, id)),
        _ => None,
    }
}

/// The middle of the mark at `at` in the story being edited.
fn mark_point(e: &Engine, at: &BridgeLogicalPos) -> BridgePoint {
    let geom = e.document_geometry().expect("a layout");
    let holds =
        |l: &&LineGeom| l.path == at.path && (l.start_byte..l.end_byte).contains(&at.offset);
    let line = geom.iter().find(holds).expect("the line of the mark");
    let x = |byte| {
        line.slots
            .iter()
            .find(|s| s.byte == byte)
            .expect("a slot")
            .x
    };
    BridgePoint {
        x: (x(at.offset) + x(at.offset + 3)) / 2.0,
        y: line.y_top + line.height / 2.0,
    }
}

/// "one two" in the body and in a cell under it, both with a note behind the
/// first word; where the marks stand.
fn with_notes(kind: NoteKind, text: &str, tracked: bool) -> (Engine, [BridgeLogicalPos; 2]) {
    let mut e = super::story_tab_tests::engine_with(DocumentTree::from_text(text));
    let word = text.find(' ').expect("two words") as u32;
    let at = body(1, 0).path;
    ok(
        &mut e,
        Command::InsertTable {
            at,
            rows: 2,
            cols: 2,
        },
    );
    let cell = in_cell(&[(1, 0, 0)], 0);
    caret_at(&mut e, &cell);
    typed(&mut e, text);
    ok(&mut e, Command::ToggleTrackChanges { enabled: tracked });
    let marks = [body(0, word), in_cell(&[(1, 0, 0)], word)];
    for mark in &marks {
        caret_at(&mut e, mark);
        insert(&mut e, kind, "note");
    }
    (e, marks)
}

fn behind(mark: &BridgeLogicalPos) -> BridgeLogicalPos {
    BridgeLogicalPos {
        offset: mark.offset + 3,
        ..mark.clone()
    }
}

#[test]
fn the_command_leads_to_the_note_and_back_behind_the_reference() {
    for kind in KINDS {
        for (text, tracked) in [("one two", false), ("واحد اثنان", true)] {
            let (mut e, marks) = with_notes(kind, text, tracked);
            for (i, mark) in marks.iter().enumerate() {
                let after = behind(mark);
                let there = Some((kind, i as i32 + 1));
                let selections = [
                    (after.clone(), after.clone()),
                    (mark.clone(), mark.clone()),
                    (mark.clone(), after.clone()),
                ];
                for (start, end) in selections {
                    let before = e.mutation_seq;
                    let caret = end.clone();
                    let range = BridgeLogicalRange { start, end };
                    ok(&mut e, Command::SetSelection { range, caret });
                    let (home, _) = go(&mut e);
                    assert_eq!(note(&e), there, "{text} {i}");
                    /* Behind the note's own mark and its space. */
                    assert_eq!(home, body(0, 4));
                    assert_eq!(go(&mut e), (after.clone(), after.clone()));
                    assert_eq!(note(&e), None);
                    assert_eq!(e.mutation_seq, before, "nothing is edited");
                }
            }
            /* Away from a reference nothing moves. */
            let start = body(0, 0);
            caret_at(&mut e, &start);
            assert_eq!(go(&mut e), (start.clone(), start));
            assert_eq!(note(&e), None);
        }
    }
}

/// The view goes along to the other end, which is seldom where one clicks: a
/// note stands at the foot of its page, an endnote behind the text. A word that
/// is selected is in view.
#[test]
fn a_double_click_on_a_mark_is_followed_by_the_view() {
    let shown = |evt: Event| match evt {
        Event::SelectionChanged { reveal_caret, .. } => reveal_caret,
        other => panic!("no selection: {other:?}"),
    };
    for kind in KINDS {
        let (mut e, marks) = with_notes(kind, "one two", false);
        for mark in &marks {
            caret_at(&mut e, &body(0, 0));
            let mut at = mark_point(&e, mark);
            assert!(shown(ok(&mut e, Command::SelectWordAt { at })), "there");
            assert!(note(&e).is_some());
            let own = body(0, 0);
            at = mark_point(&e, &own);
            let word = BridgePoint {
                x: at.x + 14.0,
                ..at
            };
            assert!(!shown(ok(&mut e, Command::SelectWordAt { at: word })));
            assert!(shown(ok(&mut e, Command::SelectWordAt { at })), "back");
            assert_eq!(note(&e), None);
        }
    }
}

#[test]
fn a_double_click_follows_either_mark_and_selects_any_other_word() {
    for kind in KINDS {
        for text in ["one two", "واحد اثنان"] {
            let (mut e, marks) = with_notes(kind, text, false);
            for (i, mark) in marks.iter().enumerate() {
                /* The caret was somewhere else: back means the reference. */
                caret_at(&mut e, &body(0, 0));
                let at = mark_point(&e, mark);
                ok(&mut e, Command::SelectWordAt { at });
                assert_eq!(note(&e), Some((kind, i as i32 + 1)));
                let own = body(0, 0);
                let mut word = mark_point(&e, &own);
                word.x += 14.0;
                let (start, end) = selected(ok(&mut e, Command::SelectWordAt { at: word }));
                assert_eq!((start, end), (body(0, 4), body(0, 8)), "the word \"note\"");
                assert!(note(&e).is_some());
                let at = mark_point(&e, &own);
                let (start, end) = selected(ok(&mut e, Command::SelectWordAt { at }));
                assert_eq!((start, end), (behind(mark), behind(mark)));
                assert_eq!(note(&e), None);
            }
        }
    }
}

/// What the tip at `at` of page 1 says, and that asking moves nothing.
fn tip(e: &mut Engine, at: BridgePoint) -> Option<String> {
    let before = (e.selection.clone(), e.active_story.clone(), e.mutation_seq);
    let Event::LinkTarget { link: None, note } = ok(e, Command::ResolveLinkAtPoint { page: 0, at })
    else {
        panic!("no answer about the point");
    };
    let after = (e.selection.clone(), e.active_story.clone(), e.mutation_seq);
    assert!(before == after);
    note.map(|n| {
        assert!(n.rect.is_some_and(|r| r.x <= at.x && at.x <= r.x + r.w));
        n.text
    })
}

#[test]
fn a_pointer_on_a_reference_is_shown_the_note() {
    for kind in KINDS {
        for text in ["one two", "واحد اثنان"] {
            let (mut e, marks) = with_notes(kind, text, true);
            for mark in &marks {
                caret_at(&mut e, mark);
                let mut at = mark_point(&e, mark);
                assert_eq!(tip(&mut e, at).as_deref(), Some("note"));
                /* The words beside it are no reference. */
                at.x += 25.0;
                assert_eq!(tip(&mut e, at), None);
            }
            /* Asked while the note is edited: a second paragraph, and a note
            too long for a tip. */
            caret_at(&mut e, &behind(&marks[0]));
            let at = mark_point(&e, &marks[0]);
            go(&mut e);
            ok(
                &mut e,
                Command::MoveCaret {
                    direction: bridge::MoveDirection::DocEnd,
                    extend: false,
                },
            );
            ok(&mut e, Command::SplitParagraph { at: None });
            typed(&mut e, "more");
            assert_eq!(tip(&mut e, at).as_deref(), Some("note\nmore"));
            typed(&mut e, &"long ".repeat(200));
            let long = tip(&mut e, at).expect("a tip");
            assert!(long.ends_with('…') && long.chars().count() <= 601, "{long}");
        }
    }
}

/// A file may name a note it does not have.
#[test]
fn a_reference_without_a_note_leads_nowhere() {
    let (mut e, marks) = with_notes(NoteKind::Footnote, "one two", false);
    let mut doc = e.undo.current().clone();
    doc.footnote_stories = Default::default();
    e.push_edit(doc);
    e.invalidate_layout_snapshot();
    caret_at(&mut e, &behind(&marks[0]));
    let at = mark_point(&e, &marks[0]);
    assert_eq!(tip(&mut e, at).as_deref(), Some(""));
    assert_eq!(go(&mut e).0, behind(&marks[0]));
    ok(&mut e, Command::SelectWordAt { at });
    assert_eq!(note(&e), None);
}

/// Between two references the one in front of the caret is meant.
#[test]
fn between_two_references_the_first_is_followed() {
    let mut e = super::story_tab_tests::engine_with(DocumentTree::from_text("one"));
    caret_at(&mut e, &body(0, 3));
    insert(&mut e, NoteKind::Footnote, "first");
    insert(&mut e, NoteKind::Endnote, "second");
    caret_at(&mut e, &body(0, 6));
    go(&mut e);
    assert_eq!(note(&e), Some((NoteKind::Footnote, 1)));
    assert_eq!(go(&mut e).0, body(0, 6));
    caret_at(&mut e, &body(0, 9));
    go(&mut e);
    assert_eq!(note(&e), Some((NoteKind::Endnote, 1)));
}

/// "No markup": the page shows a shorter text than the document holds, and
/// positions are the document's.
#[test]
fn a_view_that_hides_changes_leads_to_the_same_note() {
    let mut e = super::story_tab_tests::engine_with(DocumentTree::from_text("one two"));
    caret_at(&mut e, &body(0, 7));
    insert(&mut e, NoteKind::Footnote, "note");
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    let range = BridgeLogicalRange {
        start: body(0, 0),
        end: body(0, 4),
    };
    ok(&mut e, Command::DeleteRange { range });
    let view = bridge::MarkupView::NoMarkup;
    ok(&mut e, Command::SetMarkupView { view });
    caret_at(&mut e, &body(0, 10));
    go(&mut e);
    assert_eq!(note(&e), Some((NoteKind::Footnote, 1)));
    assert_eq!(go(&mut e).0, body(0, 10));
}

/// An endnote is entered though its page was not laid out, and so is the way
/// back.
#[test]
fn an_endnote_far_below_is_laid_out() {
    let more = (0..900).map(|i| format!("paragraph {i}"));
    let texts = std::iter::once("one two".to_owned()).chain(more);
    let mut e = super::story_tab_tests::engine_with(DocumentTree::from_paragraphs(texts));
    caret_at(&mut e, &body(0, 3));
    insert(&mut e, NoteKind::Endnote, "note");
    caret_at(&mut e, &body(0, 6));
    let Event::SelectionChanged { caret, .. } = ok(&mut e, Command::GoToNote) else {
        panic!("no selection");
    };
    assert_eq!(note(&e), Some((NoteKind::Endnote, 1)));
    assert!(caret.y > 10_000.0, "{caret:?}");
}
