//! Issue #1490 — a click ticks the check box its press hit, whatever is sent
//! behind it: the command that ticks it names no place, stands right behind
//! the press, and the engine knows which box that was.

use super::*;
use crate::replay_journal_tests::{Session, counts, point_at};
use format_docx::test_fixtures::form_fields_docx;

const TICKED: &str = "Agree: \u{2612} yes";
const EMPTY: &str = "Agree: \u{2610} yes";

/// What the page sends when the button comes up where it went down.
fn tick() -> Command {
    Command::SetControlValue {
        at: None,
        value: ControlValue::Check { checked: None },
    }
}

/// A press between the characters around `offset` of the paragraph `i`.
fn press(e: &Engine, i: usize, offset: u32, beside: f32) -> Command {
    let at = point_at(e, &bpos_top(i as u32, 0).path, offset);
    let at = BridgePoint {
        x: at.x + beside,
        ..at
    };
    Command::PlaceCaretAtPoint { page: 0, at }
}

fn on_box(e: &Engine) -> Command {
    press(e, line::CHECK, 7, 3.0)
}

fn typed(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.into(),
    }
}

fn snapshot(e: &mut Engine) -> Vec<u8> {
    e.snapshot_bytes().expect("snapshot")
}

fn recovered(snapshot: Vec<u8>, log_tail: Vec<Command>) -> (Engine, Event) {
    let mut e = assemble_engine(None, None);
    let evt = apply(
        &mut e,
        Command::Recover {
            snapshot,
            log_tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    (e, evt)
}

/// The issue: a click on the box, a click in front of it in the same line, and
/// words, all of it before the page has heard what the first press hit.
#[test]
fn the_box_is_ticked_in_front_of_what_is_typed_next() {
    let mut e = open("");
    let depth = e.undo.depth();
    let clicks = [on_box(&e), tick(), press(&e, line::CHECK, 0, 0.0), tick()];
    for cmd in clicks {
        apply(&mut e, cmd);
    }
    type_text(&mut e, "My ");
    assert_eq!(text(&e, line::CHECK), format!("My {TICKED}"));
    assert_eq!(e.undo.depth(), depth + 2, "the tick and the words");
    apply(&mut e, Command::Undo);
    assert_eq!(text(&e, line::CHECK), TICKED);
    apply(&mut e, Command::Undo);
    assert_eq!(text(&e, line::CHECK), EMPTY);
}

/// Most clicks hit no box: their end is no edit, no move, no step, and the
/// caret stays drawn where it was clicked.
#[test]
fn a_click_beside_a_box_is_nothing_more() {
    let mut e = open("");
    let elsewhere = press(&e, line::END, 3, 0.0);
    apply(&mut e, elsewhere);
    e.caret_line_hint = LineHint::Preceding;
    let before = (e.undo.depth(), e.undo.revision(), e.mutation_seq);
    let place = e.selection.clone();
    let evt = apply(&mut e, tick());
    assert!(matches!(evt, Event::Pong), "{evt:?}");
    assert_eq!(before, (e.undo.depth(), e.undo.revision(), e.mutation_seq));
    assert!(e.selection == place);
    assert!(e.caret_line_hint == LineHint::Preceding);

    /* A press on the box that became a drag ticks nothing, and the next click
    does not tick it after the fact. */
    let presses = [on_box(&e), press(&e, line::END, 3, 0.0), tick()];
    for cmd in presses {
        apply(&mut e, cmd);
    }
    assert_eq!(text(&e, line::CHECK), EMPTY);

    /* One click ticks once. */
    let once = [on_box(&e), tick(), tick()];
    for cmd in once {
        apply(&mut e, cmd);
    }
    assert_eq!(text(&e, line::CHECK), TICKED);
}

/// Two clicks are two ticks, although the second press selects a word: the box is
/// that word, before the tick and behind it.
#[test]
fn a_double_click_ticks_twice() {
    let mut e = open("");
    let Command::PlaceCaretAtPoint { page, at } = on_box(&e) else {
        unreachable!()
    };
    let word = Command::SelectUnitsInPage {
        page,
        from: at,
        to: at,
        unit: bridge::SelectionUnit::Word,
    };
    let first = [on_box(&e), tick()];
    for cmd in first {
        apply(&mut e, cmd);
    }
    assert_eq!(text(&e, line::CHECK), TICKED);
    let second = [on_box(&e), word, tick(), Command::SelectWordAt { at }];
    for cmd in second {
        apply(&mut e, cmd);
        assert_eq!(selected(&e), (7, 10), "without the space behind it");
    }
    assert_eq!(text(&e, line::CHECK), EMPTY);
}

/// The engine may die anywhere between the press and the end of the click: the
/// log says what the press hit, and so does a snapshot.
#[test]
fn a_click_replays_without_pages() {
    let mut e = open("");
    let base = snapshot(&mut e);
    let mut s = Session::new(e);
    let session = [on_box(&s.e), tick(), press(&s.e, line::CHECK, 0, 0.0)];
    for cmd in session {
        s.run(cmd);
    }
    s.run(tick());
    s.run(typed("My "));
    let want = format!("My {TICKED}");
    assert_eq!(text(&s.e, line::CHECK), want, "the live session");
    let (back, evt) = recovered(base.clone(), s.journal.clone());
    assert_eq!(text(&back, line::CHECK), want);
    assert_eq!(counts(&evt), (5, 0, 0, 0), "{evt:?}");

    /* Right behind the press: the page still has the tick. */
    let (mut back, _) = recovered(base, s.journal[..1].to_vec());
    apply(&mut back, tick());
    assert_eq!(text(&back, line::CHECK), TICKED);

    let mut e = open("");
    let press = on_box(&e);
    apply(&mut e, press);
    let between = snapshot(&mut e);
    let (back, _) = recovered(between, vec![tick()]);
    assert_eq!(text(&back, line::CHECK), TICKED);
}

/// A click into a document nobody may change is not refused: it changes
/// nothing. One on a box there is, and says why.
#[test]
fn a_click_is_refused_only_on_a_box() {
    let read_only = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    let tracked = "<w:documentProtection w:edit=\"trackedChanges\" w:enforcement=\"1\"/>";
    for (protection, ticks) in [(read_only, false), (tracked, false), (FORMS, true)] {
        let mut e = open(protection);
        let beside = [press(&e, line::END, 3, 0.0), tick()];
        let [_, evt] = beside.map(|cmd| apply(&mut e, cmd));
        assert!(matches!(evt, Event::Pong), "{protection}: {evt:?}");
        let on_it = [on_box(&e), tick()];
        let [_, evt] = on_it.map(|cmd| apply(&mut e, cmd));
        let refused = (!ticks).then_some(ErrorKind::Protected);
        assert_eq!(refusal(&evt), refused, "{protection}: {evt:?}");
        let want = if ticks { TICKED } else { EMPTY };
        assert_eq!(text(&e, line::CHECK), want, "{protection}");
    }
}

/// Without a place only a box is ticked: a list's item needs to know its list.
#[test]
fn a_value_that_no_click_gives_needs_a_place() {
    let mut e = open("");
    let press = on_box(&e);
    apply(&mut e, press);
    let evt = apply(
        &mut e,
        Command::SetControlValue {
            at: None,
            value: ControlValue::Item { index: 0 },
        },
    );
    assert_eq!(refusal(&evt), Some(ErrorKind::InvalidArgument));
}

/// A box of an old form, in a document protected for filling it in.
#[test]
fn an_old_form_field_is_ticked_the_same_way() {
    let mut e = open_docx(form_fields_docx(FORMS));
    let before = saved(&mut e);
    let clicks = [press(&e, 1, 7, 3.0), tick(), press(&e, 0, 0, 0.0), tick()];
    for cmd in clicks {
        apply(&mut e, cmd);
    }
    assert_ne!(saved(&mut e), before);
    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), before);
}
