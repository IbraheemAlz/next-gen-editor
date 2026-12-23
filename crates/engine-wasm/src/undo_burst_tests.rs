//! Issue #774 — a typing (or deleting) burst is ONE undo step (oracle epic
//! #733, scenario H1: Word for the web undoes `one two three` typed in one
//! burst with a single Ctrl+Z, caret back at the burst's start, and Ctrl+Y
//! brings it all back with the caret at its end). The rule lives in
//! `undo_burst.rs`; the real-UI twin is `ts/e2e/undo-typing-burst.spec.ts`.
//!
//! Every test drives real `Command`s through `Engine::apply`.

use super::story_tab_tests::header_table_engine;
use super::*;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn engine(text: &str) -> Engine {
    tests::test_engine_with_doc(DocumentTree::from_text(text))
}

fn top(idx: u32, offset: u32) -> BridgeLogicalPos {
    bpos_top(idx, offset)
}

/// One `InsertText` per character, as the keyboard sends them.
fn type_keys(e: &mut Engine, text: &str) {
    for ch in text.chars() {
        apply(
            e,
            Command::InsertText {
                at: None,
                text: ch.to_string(),
            },
        );
    }
}

fn backspace(e: &mut Engine, times: usize) {
    for _ in 0..times {
        apply(
            e,
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        );
    }
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: anchor,
                end: caret.clone(),
            },
            caret,
        },
    );
}

fn park(e: &mut Engine, pos: BridgeLogicalPos) {
    select(e, pos.clone(), pos);
}

fn press(e: &mut Engine, direction: MoveDirection) {
    apply(
        e,
        Command::MoveCaret {
            direction,
            extend: false,
        },
    );
}

fn text(e: &Engine, idx: u32) -> String {
    e.undo
        .current()
        .paragraph_text(idx)
        .unwrap_or_default()
        .to_string()
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    let sel = e.selection.as_ref().expect("a selection");
    assert_eq!(sel.anchor, sel.caret, "a collapsed caret");
    sel.caret.clone()
}

fn undo(e: &mut Engine) {
    apply(e, Command::Undo);
}

fn redo(e: &mut Engine) {
    apply(e, Command::Redo);
}

/// H1 exactly: a new paragraph, `one two three` typed in one burst, ONE
/// Ctrl+Z takes it all (caret back at the paragraph start), ONE Ctrl+Y
/// brings it all back (caret at its end). Enter stays a step of its own.
#[test]
fn a_typing_burst_is_one_undo_step() {
    let mut e = engine("Intro");
    park(&mut e, top(0, 5));
    apply(&mut e, Command::SplitParagraph { at: None });
    let after_enter = e.undo.depth();
    type_keys(&mut e, "one two three");
    assert_eq!(text(&e, 1), "one two three");
    assert_eq!(e.undo.depth(), after_enter + 1, "the burst is one step");
    undo(&mut e);
    assert_eq!(text(&e, 1), "", "one Ctrl+Z takes the whole burst");
    assert_eq!(caret(&e), top(1, 0), "caret back where the burst started");
    redo(&mut e);
    assert_eq!(text(&e, 1), "one two three");
    assert_eq!(
        caret(&e),
        top(1, 13),
        "caret at the end of the redone burst"
    );
    undo(&mut e);
    undo(&mut e);
    assert_eq!(e.undo.current().paragraph_count(), 1, "then the Enter");
    assert_eq!(text(&e, 0), "Intro");
}

/// A caret move ends the burst — even one that comes back to the very
/// position the burst left (Left then Right), and a click (`SetSelection`)
/// on the caret's own position.
#[test]
fn a_caret_move_or_click_ends_the_burst() {
    let mut e = engine("");
    let base = e.undo.depth();
    type_keys(&mut e, "ab");
    press(&mut e, MoveDirection::Left);
    press(&mut e, MoveDirection::Right);
    assert_eq!(caret(&e), top(0, 2));
    type_keys(&mut e, "cd");
    park(&mut e, top(0, 4));
    type_keys(&mut e, "ef");
    assert_eq!(text(&e, 0), "abcdef");
    assert_eq!(e.undo.depth(), base + 3, "three bursts");
    undo(&mut e);
    assert_eq!((text(&e, 0), caret(&e)), ("abcd".to_string(), top(0, 4)));
    undo(&mut e);
    assert_eq!((text(&e, 0), caret(&e)), ("ab".to_string(), top(0, 2)));
    undo(&mut e);
    assert_eq!((text(&e, 0), caret(&e)), (String::new(), top(0, 0)));
}

/// Another command kind ends the burst and is a step of its own: a
/// Backspace, Enter, a paste, formatting (a collapsed Ctrl+B arms the
/// sticky format and still ends the burst).
#[test]
fn delete_enter_paste_and_formatting_end_the_burst() {
    let mut e = engine("");
    let base = e.undo.depth();
    type_keys(&mut e, "abc"); /* +1 */
    backspace(&mut e, 1); /* +1 */
    type_keys(&mut e, "d"); /* +1 */
    apply(&mut e, Command::SplitParagraph { at: None }); /* +1 */
    type_keys(&mut e, "ef"); /* +1 */
    apply(
        &mut e,
        Command::PastePlain {
            text: "P".to_string(),
        },
    ); /* +1 */
    type_keys(&mut e, "gh"); /* +1 */
    apply(
        &mut e,
        Command::ToggleFormatting {
            attr: bridge::FormattingToggle::Bold,
            underline_style: None,
        },
    );
    type_keys(&mut e, "ij"); /* +1 */
    assert_eq!(text(&e, 0), "abd");
    assert_eq!(text(&e, 1), "efPghij");
    assert_eq!(e.undo.depth(), base + 8);
    undo(&mut e);
    assert_eq!(text(&e, 1), "efPgh", "the bold burst alone");
    undo(&mut e);
    assert_eq!(text(&e, 1), "efP");
    undo(&mut e);
    assert_eq!(text(&e, 1), "ef", "the paste alone");
    undo(&mut e);
    undo(&mut e);
    assert_eq!(e.undo.current().paragraph_count(), 1, "the Enter alone");
    undo(&mut e);
    assert_eq!(text(&e, 0), "ab", "the `d` alone");
    undo(&mut e);
    assert_eq!(text(&e, 0), "abc", "the Backspace alone");
    undo(&mut e);
    assert_eq!(text(&e, 0), "");
}

/// A Backspace burst is one step too (separate from typing, and from a
/// Delete or a Ctrl+Backspace burst): Undo puts every character back with
/// the caret where the burst started, Redo deletes them again.
#[test]
fn a_backspace_burst_is_one_step() {
    let mut e = engine("Hello brave world");
    park(&mut e, top(0, 17));
    let base = e.undo.depth();
    backspace(&mut e, 5);
    assert_eq!(text(&e, 0), "Hello brave ");
    assert_eq!(e.undo.depth(), base + 1);
    /* Ctrl+Backspace is a burst of its own kind. */
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: true,
        },
    );
    assert_eq!(text(&e, 0), "Hello ");
    /* So is Delete. */
    park(&mut e, top(0, 0));
    for _ in 0..2 {
        apply(
            &mut e,
            Command::DeleteAtCaret {
                forward: true,
                by_word: false,
            },
        );
    }
    assert_eq!(text(&e, 0), "llo ");
    assert_eq!(e.undo.depth(), base + 3);
    undo(&mut e);
    assert_eq!((text(&e, 0), caret(&e)), ("Hello ".to_string(), top(0, 0)));
    undo(&mut e);
    assert_eq!(
        (text(&e, 0), caret(&e)),
        ("Hello brave ".to_string(), top(0, 12))
    );
    undo(&mut e);
    assert_eq!(
        (text(&e, 0), caret(&e)),
        ("Hello brave world".to_string(), top(0, 17)),
        "the Backspace burst undone at once, caret where it started"
    );
    redo(&mut e);
    assert_eq!(
        (text(&e, 0), caret(&e)),
        ("Hello brave ".to_string(), top(0, 12))
    );
}

/// View commands and read-backs between two keystrokes (the shell's
/// scroll / paint / probes) do not end the burst.
#[test]
fn view_commands_and_read_backs_do_not_end_the_burst() {
    let mut e = engine("");
    let base = e.undo.depth();
    let rect = BridgeRect {
        x: 0.0,
        y: 0.0,
        w: 800.0,
        h: 600.0,
    };
    type_keys(&mut e, "a");
    apply(&mut e, Command::SetViewport { rect });
    type_keys(&mut e, "b");
    apply(
        &mut e,
        Command::RequestPaint {
            viewport: rect,
            dirty: None,
        },
    );
    apply(&mut e, Command::RequestStats);
    apply(&mut e, Command::GetImageRects);
    apply(&mut e, Command::RequestAccessibilityDelta);
    let _ = e.snapshot_bytes().expect("snapshot");
    type_keys(&mut e, "c");
    assert_eq!(e.undo.depth(), base + 1);
    undo(&mut e);
    assert_eq!(text(&e, 0), "");
}

/// The Tab key in body text resolves to a typed tab (#664,
/// `Engine::resolve_tab_key`, before the burst is decided) and is part of
/// the typing burst, like a Shift+Enter line break.
#[test]
fn a_tab_and_a_soft_break_in_body_text_are_typing() {
    let mut e = engine("");
    let base = e.undo.depth();
    type_keys(&mut e, "a");
    apply(&mut e, Command::TabKey { shift: false });
    type_keys(&mut e, "b\u{2028}c");
    assert_eq!(text(&e, 0), "a\tb\u{2028}c");
    assert_eq!(e.undo.depth(), base + 1);
    undo(&mut e);
    assert_eq!(text(&e, 0), "");
}

/// Undo / Redo end the burst: typing after an Undo (or a Redo) is a new
/// step, never folded into the step history brought back.
#[test]
fn typing_after_undo_or_redo_starts_a_new_burst() {
    let mut e = engine("");
    type_keys(&mut e, "ab");
    undo(&mut e);
    type_keys(&mut e, "c");
    assert_eq!(text(&e, 0), "c");
    undo(&mut e);
    assert_eq!(text(&e, 0), "");
    redo(&mut e);
    assert_eq!(text(&e, 0), "c");
    type_keys(&mut e, "d");
    undo(&mut e);
    assert_eq!(text(&e, 0), "c", "the redone step stays whole");
}

/// The bounded depth counts bursts: a long burst takes one slot, and 120
/// bursts keep the newest 100 states.
#[test]
fn the_depth_bound_counts_bursts() {
    let mut e = engine("");
    type_keys(&mut e, &"x".repeat(150));
    assert_eq!(e.undo.depth(), 2, "150 keystrokes, one step");
    for i in 0..120u32 {
        park(&mut e, top(0, 150 + i));
        type_keys(&mut e, "y");
    }
    assert_eq!(e.undo.depth(), UNDO_CAP as u32);
    undo(&mut e);
    assert_eq!(text(&e, 0).len(), 150 + 119);
}

/// Typing over a selection opens the burst: its one Undo restores the
/// replaced text and the selection.
#[test]
fn typing_over_a_selection_undoes_to_the_selection() {
    let mut e = engine("Hello world");
    select(&mut e, top(0, 6), top(0, 11));
    let base = e.undo.depth();
    type_keys(&mut e, "there");
    assert_eq!(text(&e, 0), "Hello there");
    assert_eq!(e.undo.depth(), base + 1);
    undo(&mut e);
    assert_eq!(text(&e, 0), "Hello world");
    let sel = e.selection.clone().expect("selection");
    assert_eq!((sel.anchor, sel.caret), (top(0, 6), top(0, 11)));
}

/// Review mode: the tracked insertions of a burst are one step too.
#[test]
fn a_tracked_typing_burst_is_one_step() {
    let mut e = engine("Base");
    park(&mut e, top(0, 4));
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let base = e.undo.depth();
    type_keys(&mut e, " more");
    assert_eq!(text(&e, 0), "Base more");
    assert!(!revision_rows(e.undo.current()).is_empty());
    assert_eq!(e.undo.depth(), base + 1);
    undo(&mut e);
    assert_eq!(text(&e, 0), "Base");
    assert!(revision_rows(e.undo.current()).is_empty());
}

/// An IME commit is one step of its own: the composition ends the typing
/// burst before it, and typing after the commit starts a new one.
#[test]
fn an_ime_commit_is_its_own_step() {
    let mut e = engine("");
    let base = e.undo.depth();
    type_keys(&mut e, "ab");
    apply(&mut e, Command::BeginComposition { at: None });
    apply(
        &mut e,
        Command::UpdateComposition {
            text: "xy".to_string(),
            target_range: None,
        },
    );
    apply(&mut e, Command::EndComposition { commit: true });
    type_keys(&mut e, "c");
    assert_eq!(text(&e, 0), "abxyc");
    assert_eq!(e.undo.depth(), base + 3);
    undo(&mut e);
    assert_eq!(text(&e, 0), "abxy");
    undo(&mut e);
    assert_eq!((text(&e, 0), caret(&e)), ("ab".to_string(), top(0, 2)));
    undo(&mut e);
    assert_eq!(text(&e, 0), "");
}

/// A burst in a header story is one step, and a burst never spans two
/// cells (the caret jumped, so the second cell starts a new one).
#[test]
fn a_header_burst_is_one_step() {
    let (mut e, rid) = header_table_engine();
    let cell_text = |e: &Engine, col: u32| -> String {
        let tree = DocumentTree::from_blocks(e.undo.current().headers[&rid].clone());
        tree.paragraph_at_path(&engine::BlockPath {
            steps: vec![
                engine::PathStep::Block(0),
                engine::PathStep::Cell { row: 0, col },
                engine::PathStep::Block(0),
            ],
        })
        .map(|p| p.text.clone())
        .unwrap_or_default()
    };
    let base = e.undo.depth();
    type_keys(&mut e, "left");
    assert_eq!(e.undo.depth(), base + 1);
    assert_eq!(cell_text(&e, 0), "left");
    undo(&mut e);
    assert_eq!(cell_text(&e, 0), "");
    assert!(e.story_active(), "still editing the header");
}

/// A snapshot taken mid-burst carries the open burst: the restored engine
/// continues it (one step), and its Undo returns to the burst's start.
#[test]
fn a_snapshot_mid_burst_keeps_the_burst_open() {
    let mut live = engine("");
    type_keys(&mut live, "ab");
    let bytes = live.snapshot_bytes().expect("snapshot");
    let mut restored = engine("");
    restored.restore_from_bytes(&bytes).expect("restore");
    for e in [&mut live, &mut restored] {
        type_keys(e, "cd");
        assert_eq!(text(e, 0), "abcd");
        assert_eq!(e.undo.depth(), 2, "one burst");
        undo(e);
        assert_eq!((text(e, 0), caret(e)), (String::new(), top(0, 0)));
        redo(e);
        assert_eq!(caret(e), top(0, 4));
    }
    /* A snapshot taken after the burst ended restores it closed. */
    park(&mut live, top(0, 4));
    let bytes = live.snapshot_bytes().expect("snapshot");
    let mut closed = engine("");
    closed.restore_from_bytes(&bytes).expect("restore");
    type_keys(&mut closed, "e");
    assert_eq!(closed.undo.depth(), 3);
}

/// Issue #774 — crash recovery replays the event log through `apply`, so
/// the grouping must be a pure function of the logged commands: replaying
/// the whole session onto its base snapshot, or the tail onto a snapshot
/// taken in the middle of a burst, rebuilds the same undo steps — the
/// same depth, and the same text and caret at every Undo.
#[cfg(feature = "fuzz-native")]
#[test]
fn fuzz_native_replay_rebuilds_the_same_undo_steps() {
    fn insert(text: &str) -> Command {
        Command::InsertText {
            at: None,
            text: text.to_string(),
        }
    }
    let delete = |forward: bool| Command::DeleteAtCaret {
        forward,
        by_word: false,
    };
    let mut session: Vec<Command> = Vec::new();
    session.extend("one two".chars().map(|c| insert(&c.to_string())));
    let mid_burst = session.len() - 3;
    session.push(Command::SplitParagraph { at: None });
    session.extend("three".chars().map(|c| insert(&c.to_string())));
    session.push(Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(0, 3),
            end: bpos_top(0, 3),
        },
        caret: bpos_top(0, 3),
    });
    session.extend([delete(false), delete(false), delete(true)]);
    session.extend("XY".chars().map(|c| insert(&c.to_string())));

    let mut live = Engine::new_headless(DocumentTree::from_text(""));
    let base = live.snapshot_bytes().expect("base snapshot");
    let mut mid = Vec::new();
    for (i, cmd) in session.iter().cloned().enumerate() {
        if i == mid_burst {
            mid = live.snapshot_bytes().expect("mid-burst snapshot");
        }
        let evt = live.apply_sync(cmd);
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    }
    let fonts = live.fonts.clone();
    let recover = |snapshot: Vec<u8>, tail: Vec<Command>| {
        let mut e = Engine::new_headless(DocumentTree::from_text(""));
        let evt = e.apply_sync(Command::Recover {
            snapshot,
            log_tail: tail,
            renderer_downgrade: None,
            package: None,
        });
        assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
        e.fonts = fonts.clone();
        e
    };
    let full = recover(base, session.clone());
    let tail = recover(mid, session[mid_burst..].to_vec());

    /* base, "one two", Enter, "three", Backspace x2, Delete, "XY" */
    assert_eq!(live.undo_depth(), 7);
    let walk = |mut e: Engine| {
        let mut states = vec![(
            e.undo.current().to_plain_text(),
            e.selection.clone().map(|s| s.caret),
        )];
        while e.undo.can_undo() {
            let evt = e.apply_sync(Command::Undo);
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            states.push((
                e.undo.current().to_plain_text(),
                e.selection.clone().map(|s| s.caret),
            ));
        }
        (e.undo_depth(), states)
    };
    let (depth, live_states) = walk(live);
    assert_eq!(depth, 7);
    let (full_depth, full_states) = walk(full);
    assert_eq!(full_depth, depth, "replay from the base: same steps");
    assert_eq!(full_states, live_states);
    /* The mid-burst snapshot's undo window holds every step of this short
    session, so the tail replay must match it whole too. */
    let (tail_depth, tail_states) = walk(tail);
    assert_eq!(tail_depth, depth, "replay from a mid-burst snapshot");
    assert_eq!(tail_states, live_states);
}
