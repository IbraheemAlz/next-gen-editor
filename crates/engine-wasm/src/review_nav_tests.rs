//! Issue #47 — going from change to change through the real dispatcher, and
//! what Accept and Reject are then about.

use super::*;
use crate::story_tab_tests::{apply, engine_with, header_rid};
use bridge::{ChangeTarget as To, HeaderFooterArea, MarkupView as V};
use engine::{Block, NoteKind};

const DATE: &str = "2026-12-24T07:00:00Z";
const WHO: &str = "Reviewer";

fn at(block: u32, offset: u32) -> EnginePos {
    EnginePos::new(EngineBlockPath::top(block), offset)
}

fn paragraphs(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()))
}

fn inserted(d: &DocumentTree, at: EnginePos, text: &str) -> DocumentTree {
    d.tracked_insert_text(at, text, WHO.into(), DATE.into())
}

fn deleted(d: &DocumentTree, start: EnginePos, end: EnginePos) -> DocumentTree {
    d.tracked_delete_range(start, end, WHO.into(), DATE.into())
}

fn go(e: &mut Engine, to: To) -> Event {
    apply(e, Command::GoToChange { to })
}

fn decide(e: &mut Engine, accept: bool) -> Event {
    let changes = None;
    apply(e, Command::ResolveSelectedChanges { accept, changes })
}

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    apply(
        e,
        Command::SetSelection {
            caret: end.clone(),
            range: BridgeLogicalRange { start, end },
        },
    );
}

/// The selected text, and the story it is in.
fn selected(e: &Engine) -> (StoryRef, String) {
    let sel = e.selection.as_ref().expect("a selection");
    let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
    let text = e.with_selection_doc(|d| {
        let (start, end) = (to_engine_pos(start), to_engine_pos(end));
        let p = d.paragraph_at_path(&start.path).expect("a paragraph");
        let to = match end.path == start.path {
            true => end.offset as usize,
            false => p.text.len(),
        };
        p.text[start.offset as usize..to].to_owned()
    });
    (e.live_story(), text)
}

fn body_text(e: &Engine) -> String {
    e.undo.stored().to_plain_text()
}

/// One insertion in every kind of place, in document order: "one", in a cell,
/// "three" in the body, "four" in a text box at its anchor, then header,
/// footer, footnote.
fn everywhere() -> (Engine, Vec<&'static str>) {
    let d = paragraphs(&["first", "last", "end"]).insert_table(EngineBlockPath::top(1), 1, 2);
    let d = inserted(&d, at(0, 0), "one ");
    let cell = EngineBlockPath::top(1)
        .push(EnginePathStep::Cell { row: 0, col: 1 })
        .push(EnginePathStep::Block(0));
    let d = inserted(&d, EnginePos::new(cell, 0), "two ");
    let d = inserted(&d, at(2, 0), "three ");
    let (d, host, anchor) = d.insert_text_box_at(at(3, 0), 1_371_600, 685_800);
    let d = d.with_updated_text_box(&host, anchor, vec![Block::Paragraph(Default::default())]);
    let boxed = StoryRef {
        root: engine::StoryRoot::Body,
        boxes: vec![(host, anchor)],
    };
    let story = d.story_tree(&boxed).expect("the box");
    let edited = inserted(&story, at(0, 0), "four ");
    let d = d.with_story_edit(&boxed, &edited).expect("the box");
    let (d, id) = d.insert_note_at(at(3, 6), NoteKind::Footnote);
    let note = engine::StoryRoot::Note(NoteKind::Footnote, id as i32);
    let note = StoryRef::of(note);
    let story = d.story_tree(&note).expect("the note");
    let end = story.blocks[0].as_paragraph().map_or(0, |p| p.text.len());
    let edited = inserted(&story, at(0, end as u32), "seven ");
    let d = d.with_story_edit(&note, &edited).expect("the note");
    let mut e = engine_with(d);
    for (area, text) in [
        (HeaderFooterArea::Header, "five "),
        (HeaderFooterArea::Footer, "six "),
    ] {
        let enter = Command::EnterHeaderFooter {
            page: 0,
            area,
            slot: None,
        };
        apply(&mut e, enter);
        apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        let text = text.to_owned();
        apply(&mut e, Command::InsertText { at: None, text });
        apply(&mut e, Command::ToggleTrackChanges { enabled: false });
        apply(&mut e, Command::ExitHeaderFooter);
    }
    let all = vec!["one ", "two ", "three ", "four ", "five ", "six ", "seven "];
    (e, all)
}

#[test]
fn next_goes_through_every_story_and_round_again_and_previous_back() {
    let (mut e, all) = everywhere();
    select(&mut e, bpos_top(0, 0), bpos_top(0, 0));
    let mut seen = Vec::new();
    for _ in 0..all.len() + 1 {
        let evt = go(&mut e, To::Next);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        seen.push(selected(&e).1);
    }
    assert_eq!(seen[..all.len()], all);
    assert_eq!(seen[all.len()], all[0], "round again");
    let mut back = Vec::new();
    for _ in 0..all.len() {
        go(&mut e, To::Previous);
        back.push(selected(&e).1);
    }
    back.reverse();
    assert_eq!(back, all);
    assert!(e.live_story().is_body());
}

#[test]
fn a_change_is_gone_to_from_where_the_caret_is() {
    let d = paragraphs(&["aaaa bbbb cccc"]);
    let d = inserted(&d, at(0, 10), "2");
    let d = inserted(&d, at(0, 5), "1");
    let mut e = engine_with(d);
    /* "aaaa 1bbbb 2cccc" */
    for (caret, next, previous) in [(0, "1", "2"), (8, "2", "1"), (15, "1", "2")] {
        select(&mut e, bpos_top(0, caret), bpos_top(0, caret));
        go(&mut e, To::Next);
        assert_eq!(selected(&e).1, next, "next from {caret}");
        select(&mut e, bpos_top(0, caret), bpos_top(0, caret));
        go(&mut e, To::Previous);
        assert_eq!(selected(&e).1, previous, "previous from {caret}");
    }
}

#[test]
fn a_view_that_hides_the_changes_gives_way() {
    let d = deleted(&paragraphs(&["one two three"]), at(0, 4), at(0, 8));
    for v in [V::NoMarkup, V::SimpleMarkup, V::Original] {
        let mut e = engine_with(d.clone());
        apply(&mut e, Command::SetMarkupView { view: v });
        let Event::SelectionChanged { markup_view, .. } = go(&mut e, To::Next) else {
            panic!("a selection");
        };
        assert_eq!(markup_view, V::AllMarkup);
        assert_eq!(selected(&e).1, "two ");
    }
    /* Nothing to go to: the page stays as it is. */
    let mut e = engine_with(paragraphs(&["one"]));
    apply(&mut e, Command::SetMarkupView { view: V::NoMarkup });
    go(&mut e, To::Next);
    assert_eq!(e.markup_view(), V::NoMarkup);
}

#[test]
fn accept_and_go_on_decides_one_change_after_the_other() {
    let d = paragraphs(&["aaaa bbbb cccc dddd"]);
    let d = inserted(&d, at(0, 15), "3 ");
    let d = inserted(&d, at(0, 10), "2 ");
    let d = deleted(&d, at(0, 5), at(0, 10));
    let d = inserted(&d, at(0, 0), "0 ");
    /* "[0 ]aaaa [-bbbb ][2 ]cccc [3 ]dddd" */
    let mut e = engine_with(d);
    go(&mut e, To::Next);
    assert_eq!(selected(&e).1, "0 ");
    decide(&mut e, true);
    go(&mut e, To::Next);
    assert_eq!(selected(&e).1, "bbbb 2 ", "what was replaced, with what");
    decide(&mut e, false);
    go(&mut e, To::Next);
    assert_eq!(selected(&e).1, "3 ", "the one behind it");
    decide(&mut e, true);
    assert_eq!(body_text(&e), "0 aaaa bbbb cccc 3 dddd");
    assert!(!e.has_changes());
    for text in [
        "0 aaaa bbbb cccc 3 dddd",
        "0 aaaa bbbb cccc 3 dddd",
        "0 aaaa bbbb 2 cccc 3 dddd",
    ] {
        assert_eq!(body_text(&e), text);
        apply(&mut e, Command::Undo);
    }
    assert!(!e.undo.can_undo(), "one step for each");
}

/// Issue #830's shape: two records on the same text. The one gone to is
/// decided, the other one stays.
#[test]
fn only_the_change_at_hand_is_decided() {
    let d = inserted(&paragraphs(&["one three"]), at(0, 4), "two ");
    let patch = engine::SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let target = engine::RangeTarget {
        path: EngineBlockPath::top(0),
        lo: 4,
        hi: 8,
        mark: false,
    };
    let d = d.tracked_apply_style_targets(&[target], patch, "Second", DATE);
    let mut e = engine_with(d);
    go(&mut e, To::Next);
    let ids = e.change_at_hand().expect("at hand").ids.clone();
    let first = e.undo.stored().change_by_id(ids[0]).expect("a change").kind;
    decide(&mut e, true);
    let left = e.undo.stored().changes();
    assert_eq!(left.len(), 1);
    assert_ne!(left[0].kind, first);
}

#[test]
fn a_selection_decides_what_is_in_it_and_a_caret_the_change_it_is_in() {
    let d = paragraphs(&["aaaa bbbb cccc"]);
    let d = deleted(&d, at(0, 5), at(0, 9));
    let mut e = engine_with(d.clone());
    select(&mut e, bpos_top(0, 0), bpos_top(0, 7));
    decide(&mut e, true);
    assert_eq!(body_text(&e), "aaaa bb cccc");
    let left = e.undo.stored().changes();
    assert_eq!(
        (left.len(), left[0].start.offset, left[0].end.offset),
        (1, 5, 7)
    );

    let mut e = engine_with(d);
    select(&mut e, bpos_top(0, 7), bpos_top(0, 7));
    decide(&mut e, false);
    assert_eq!(body_text(&e), "aaaa bbbb cccc");
    assert!(!e.has_changes());
    /* Nothing there: nothing is decided, and there is nothing to undo. */
    apply(&mut e, Command::Undo);
    select(&mut e, bpos_top(0, 1), bpos_top(0, 1));
    let evt = decide(&mut e, true);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert!(e.has_changes() && !e.undo.can_undo());
}

/// A header is one part on every page; going to its change opens it, going on
/// leaves it.
#[test]
fn a_story_is_entered_and_left_on_the_way() {
    let (mut e, _) = everywhere();
    for _ in 0..5 {
        go(&mut e, To::Next);
    }
    let rid = header_rid(&e);
    decide(&mut e, true);
    assert_eq!(header_rid(&e), rid, "still there");
    assert_eq!(e.undo.stored().changes().len(), 6);
    go(&mut e, To::Next);
    assert_eq!(selected(&e).1, "six ");
}

/// Issue #708 — the replay has no layout, and does not know what was at hand.
#[test]
fn a_replayed_journal_decides_the_same_changes() {
    let d = paragraphs(&["aaaa bbbb cccc"]);
    let d = inserted(&d, at(0, 10), "2 ");
    let d = deleted(&d, at(0, 5), at(0, 10));
    let mut live = engine_with(d.clone());
    let mut replayed = engine_with(d);
    replayed.layout_cfg = None;
    let run = |live: &mut Engine, replayed: &mut Engine, cmd: Command| {
        let evt = apply(live, cmd.clone());
        let ok = !matches!(evt, Event::Error { .. });
        let entry = live.journal_entry_for(&cmd, ok);
        apply(replayed, entry);
    };
    let changes = None;
    for cmd in [
        Command::SetMarkupView { view: V::NoMarkup },
        Command::GoToChange { to: To::Next },
        Command::GoToChange { to: To::Next },
        Command::ResolveSelectedChanges {
            accept: true,
            changes,
        },
        Command::GoToChange { to: To::Previous },
        Command::ResolveSelectedChanges {
            accept: false,
            changes: None,
        },
    ] {
        run(&mut live, &mut replayed, cmd);
        assert_eq!(body_text(&live), body_text(&replayed));
        assert!(live.selection == replayed.selection);
        assert_eq!(live.markup_view(), replayed.markup_view());
    }
    assert_eq!(body_text(&live), "aaaa 2 cccc");
}
