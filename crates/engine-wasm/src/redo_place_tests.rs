//! Issue #1259 — a redone step leads to its own place, also out of the note,
//! the header, the footer or the text box a redone step before it opened, and so
//! does the last one: the caret stands behind what came back. Undo does the
//! same (issue #1354, `undo_place_tests.rs`), and both as in Word for the web.

use super::story_tab_tests::engine_with;
use super::undo_story_tests::{body_text, ok, p, place, put_caret, session, type_text};
use super::*;
use bridge::HeaderFooterArea as Area;

/// `Report`, `Last`.
fn report() -> DocumentTree {
    DocumentTree::from_blocks(vec![p("Report"), p("Last")])
}

fn enter(area: Area) -> Command {
    Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    }
}

/// What a writer can put in, or open, beside the text: it takes the caret.
fn beside() -> Vec<(&'static str, Command)> {
    let text_box = Command::InsertTextBox {
        at: None,
        width_emu: 1_371_600,
        height_emu: 685_800,
    };
    vec![
        ("footnote", Command::InsertFootnote { at: None }),
        ("endnote", Command::InsertEndnote { at: None }),
        ("header", enter(Area::Header)),
        ("footer", enter(Area::Footer)),
        ("text box", text_box),
    ]
}

/// ` one` behind `Report`, `part` with `inside` in it, and out of it again.
fn write_beside(part: Command, tracked: bool) -> Vec<Command> {
    vec![
        Command::ToggleTrackChanges { enabled: tracked },
        put_caret(0, 6),
        type_text(" one"),
        part,
        type_text("inside"),
        Command::ExitHeaderFooter,
    ]
}

/// `cmds`, then Undo as long as there is something to take back, then Redo as
/// long as there is something to bring again, then `more`.
fn there_and_back(cmds: Vec<Command>, more: Vec<Command>) -> Engine {
    let mut counting = engine_with(report());
    for cmd in &cmds {
        ok(&mut counting, cmd.clone());
    }
    let steps = counting.undo.depth() as usize - 1;
    assert!(steps >= 3, "{steps}");
    let all = cmds
        .into_iter()
        .chain(vec![Command::Undo; steps])
        .chain(vec![Command::Redo; steps])
        .chain(more)
        .collect();
    let e = session(report(), all);
    assert!(!e.undo.can_redo());
    e
}

/// The text of every part beside the body.
fn beside_text(e: &Engine) -> String {
    let doc = e.undo.current();
    let mut all = String::new();
    for story in doc.story_refs() {
        if story.is_body() {
            continue;
        }
        for block in doc.story_blocks(&story).into_iter().flatten() {
            if let Some(p) = block.as_paragraph() {
                all.push_str(&p.text);
            }
        }
    }
    all.replace(engine::text_input::OBJECT_SENTINEL, "")
        .trim()
        .to_string()
}

#[test]
fn what_is_typed_after_the_last_redo_goes_into_the_text() {
    for (name, part) in beside() {
        for tracked in [false, true] {
            let mut cmds = write_beside(part.clone(), tracked);
            cmds.extend([
                put_caret(1, 4),
                type_text(" two"),
                Command::SplitParagraph { at: None },
                type_text("three"),
            ]);
            let e = there_and_back(cmds, vec![type_text("X")]);
            assert_eq!(body_text(&e, 2), "threeX", "{name}, tracked: {tracked}");
            assert_eq!(beside_text(&e), "inside", "{name}, tracked: {tracked}");
            assert_eq!(place(&e), (None, false, (2, 6)), "{name}");
            assert!(e.stashed_body_selection.is_none(), "{name}");
        }
    }
}

/// The last thing written was the note, and the writer had left it: the last
/// Redo opens it again, the caret behind its text (measured in Word for the web,
/// issue #1354), and the text waits where it was left.
#[test]
fn the_last_redo_ends_behind_what_came_back() {
    for (name, part) in beside() {
        for tracked in [false, true] {
            let cmds = write_beside(part.clone(), tracked);
            let mut before = engine_with(report());
            for cmd in &cmds {
                ok(&mut before, cmd.clone());
            }
            let left = place(&before);
            assert_eq!((left.0, left.1), (None, false), "{name}: in the text");
            let mut e = there_and_back(cmds, vec![type_text("X")]);
            assert!(e.story_active(), "{name}, tracked: {tracked}");
            assert_eq!(beside_text(&e), "insideX", "{name}, tracked: {tracked}");
            ok(&mut e, Command::ExitHeaderFooter);
            assert_eq!(place(&e), left, "{name}, tracked: {tracked}");
        }
    }
}

/// Undoing that begins in the note ends there, at the end of what comes back.
#[test]
fn redo_in_the_part_that_is_written_stays_there() {
    for (name, part) in beside() {
        let mut cmds = write_beside(part, false);
        cmds.pop();
        let mut e = there_and_back(cmds, vec![type_text("X")]);
        assert_eq!(beside_text(&e), "insideX", "{name}");
        assert!(e.story_active(), "{name}");
        /* And the text waits where the part was put in. */
        ok(&mut e, Command::ExitHeaderFooter);
        ok(&mut e, type_text("Y"));
        assert!(body_text(&e, 0).starts_with("Report one"), "{name}");
        assert!(body_text(&e, 0).contains("Y"), "{name}");
    }
}

/// On the way each step is seen where it was made: the note with its text,
/// the text behind it.
#[test]
fn each_redone_step_shows_its_own_place() {
    let mut cmds = write_beside(Command::InsertFootnote { at: None }, false);
    cmds.extend([put_caret(1, 4), type_text(" two")]);
    cmds.extend(vec![Command::Undo; 4]);
    let mut e = session(report(), cmds);
    assert_eq!(place(&e), (None, false, (0, 6)));
    ok(&mut e, Command::Redo);
    assert_eq!(place(&e), (None, false, (0, 10)), "behind ` one`");
    ok(&mut e, Command::Redo);
    assert!(matches!(e.active_story, StoryTarget::Note { .. }));
    e.pending_announcements.clear();
    ok(&mut e, Command::Redo);
    assert!(matches!(e.active_story, StoryTarget::Note { .. }));
    let told = std::mem::take(&mut e.pending_announcements);
    assert!(
        told.is_empty(),
        "nothing new to say in the same note: {told:?}"
    );
    /* What is typed in between belongs to the note, and ends the way forth. */
    let mut typed = engine_with(DocumentTree::from_text("stale"));
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    typed.restore_from_bytes(&snapshot).expect("restored");
    ok(&mut typed, type_text("X"));
    assert_eq!(beside_text(&typed), "insideX");
    assert!(!typed.undo.can_redo());

    let evt = ok(&mut e, Command::Redo);
    assert_eq!(place(&e), (None, false, (1, 8)), "behind ` two`");
    let Event::SelectionChanged { editing_story, .. } = evt else {
        panic!("{evt:?}");
    };
    assert!(editing_story.is_none());
}

/// The other way: from the text a step of the note's own text is taken back in
/// the note, and the one that put it in where it was put in.
#[test]
fn undo_from_the_text_goes_into_the_note_and_to_where_it_was_put_in() {
    for (name, part) in beside() {
        let mut cmds = write_beside(part, false);
        cmds.push(put_caret(1, 2));
        let made = cmds.len();
        cmds.extend([Command::Undo, Command::Undo]);
        let mut half = engine_with(report());
        for cmd in &cmds[..=made] {
            ok(&mut half, cmd.clone());
        }
        assert!(half.story_active(), "{name}: its text");
        assert_eq!(beside_text(&half), "", "{name}");
        ok(&mut half, type_text("X"));
        assert_eq!(beside_text(&half), "X", "{name}");
        ok(&mut half, Command::ExitHeaderFooter);
        assert_eq!(
            place(&half),
            (None, false, (1, 2)),
            "{name}: the text waits"
        );
        let e = session(report(), cmds);
        assert_eq!(body_text(&e, 0), "Report one", "{name}");
        assert_eq!(place(&e), (None, false, (0, 10)), "{name}: itself");
    }
}

/// Undone, written on, undone and redone: the new steps are what comes back.
#[test]
fn writing_in_between_starts_a_new_way_forth() {
    for (name, part) in beside() {
        let mut cmds = write_beside(part, false);
        cmds.extend([
            put_caret(1, 4),
            type_text(" two"),
            Command::Undo,
            Command::Undo,
            Command::ExitHeaderFooter,
            put_caret(1, 4),
            type_text(" new"),
        ]);
        let e = there_and_back(cmds, vec![type_text("X")]);
        assert_eq!(body_text(&e, 1), "Last newX", "{name}");
        assert_eq!(beside_text(&e), "", "{name}");
    }
}

/// A header the user opened by hand: a step of the text leads into the text,
/// one of the header back.
#[test]
fn a_header_opened_in_between_is_left_for_a_step_of_the_text() {
    let mut doc = report();
    doc.headers.insert("h1".into(), vec![p("Head")]);
    doc.body_section.header_refs.default = Some("h1".into());
    let cmds = vec![
        put_caret(1, 4),
        type_text(" two"),
        enter(Area::Header),
        put_caret(0, 4),
        type_text("!"),
        Command::Undo,
        Command::Undo,
    ];
    let mut e = session(doc, cmds);
    assert_eq!(body_text(&e, 1), "Last");
    assert_eq!(place(&e), (None, false, (1, 4)), "the header is left");
    ok(&mut e, Command::Redo);
    assert_eq!(place(&e), (None, false, (1, 8)));
    ok(&mut e, Command::Redo);
    assert_eq!(beside_text(&e), "Head!");
    assert_eq!(place(&e), (None, true, (0, 5)));
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(place(&e), (None, false, (1, 8)), "the text waits behind it");
}

/// One header on every page: whoever has gone to that of another page stays
/// on it, with the caret where the step was.
#[test]
fn the_same_header_on_another_page_stays_on_that_page() {
    let mut doc = DocumentTree::from_text("one\u{000C}\ntwo\u{000C}\nthree");
    doc.headers.insert("h1".into(), vec![p("Head")]);
    doc.body_section.header_refs.default = Some("h1".into());
    let mut e = engine_with(doc);
    ok(&mut e, enter(Area::Header));
    ok(&mut e, put_caret(0, 2));
    ok(&mut e, type_text("!!"));
    let page = |e: &Engine| match &e.active_story {
        StoryTarget::Header { page, .. } => *page,
        _ => panic!("no header"),
    };
    let on_page = |page| Command::EnterHeaderFooter {
        page,
        area: Area::Header,
        slot: None,
    };
    ok(&mut e, on_page(2));
    assert_eq!((page(&e), place(&e).2), (2, (0, 0)));
    ok(&mut e, Command::Undo);
    assert_eq!((page(&e), place(&e).2), (2, (0, 2)));
    ok(&mut e, Command::Redo);
    assert_eq!((page(&e), place(&e).2), (2, (0, 4)));
}

/// What the screen reader hears: the part one has come into, once.
#[test]
fn a_change_of_place_is_said() {
    let mut cmds = write_beside(Command::InsertFootnote { at: None }, false);
    cmds.extend([put_caret(1, 4), type_text(" two")]);
    let mut e = engine_with(report());
    for cmd in cmds {
        ok(&mut e, cmd);
    }
    let mut said = |cmd| {
        e.pending_announcements.clear();
        ok(&mut e, cmd);
        let all = std::mem::take(&mut e.pending_announcements);
        all.into_iter().map(|(_, said)| said).collect::<Vec<_>>()
    };
    assert!(said(Command::Undo).is_empty());
    assert_eq!(said(Command::Undo), ["Editing footnote 1"]);
    assert_eq!(said(Command::Undo), ["Returned to document body"]);
    assert!(said(Command::Undo).is_empty());
    assert!(said(Command::Redo).is_empty());
    assert_eq!(said(Command::Redo), ["Editing footnote 1"]);
    assert!(said(Command::Redo).is_empty());
    assert_eq!(said(Command::Redo), ["Returned to document body"]);
}
