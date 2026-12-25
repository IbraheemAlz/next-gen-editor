//! Issue #1354 — Ctrl+Z leads to where the step was made, whatever is open now,
//! as Ctrl+Y does (issue #1259). Measured on 25 December 2026 in Word for the
//! web and in Google Docs: a step of the text closes the header, the note or the
//! text box one is in, a step of another note opens that note, and what is typed
//! next goes where the text went. (For a step of the header Google Docs is the
//! example: Word for the web gets stuck half way there.)
//!
//! Every journey goes through [`session`]: a recovery from any point of it ends
//! in the same place.

use super::story_tab_tests::engine_with;
use super::text_box_history_tests::{point_in_box, with_box};
use super::undo_story_tests::{body_text, ok, p, place, put_caret, session, type_text};
use super::*;
use bridge::HeaderFooterArea as Area;

/// Where one can write beside the text.
const PARTS: [&str; 6] = [
    "header",
    "footer",
    "first footnote",
    "second footnote",
    "endnote",
    "text box",
];

/// The first line of the text, in it every part but the header and the footer.
const HOST: &str = "The first line of the text";

/// A document with every part, each saying its name: the notes' marks and the
/// box stand in the first line, three more lines follow, the last on page 2.
fn document() -> DocumentTree {
    thread_local!(static MADE: DocumentTree = written());
    MADE.with(DocumentTree::clone)
}

fn written() -> DocumentTree {
    let mut e = engine_with(DocumentTree::from_blocks(vec![
        p(HOST),
        p("Report"),
        p("Last\u{000C}"),
        p("behind"),
    ]));
    let note = |endnote| match endnote {
        true => Command::InsertEndnote { at: None },
        false => Command::InsertFootnote { at: None },
    };
    /* From behind, so that no place moves. */
    for (at, name, insert) in [
        (19, "endnote", note(true)),
        (14, "second footnote", note(false)),
        (9, "first footnote", note(false)),
        (
            0,
            "text box",
            Command::InsertTextBox {
                at: None,
                width_emu: 1_371_600,
                height_emu: 685_800,
            },
        ),
    ] {
        ok(&mut e, put_caret(0, at));
        ok(&mut e, insert);
        ok(&mut e, type_text(name));
        ok(&mut e, Command::ExitHeaderFooter);
    }
    let mut doc = e.undo.current().clone();
    doc.headers.insert("h1".into(), vec![p("header")]);
    doc.footers.insert("f1".into(), vec![p("footer")]);
    doc.body_section.header_refs.default = Some("h1".into());
    doc.body_section.footer_refs.default = Some("f1".into());
    doc
}

/// Into `part`, the caret behind its text: no step of its own.
fn enter(part: &str) -> Vec<Command> {
    let doc = document();
    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    let note = |nth: usize| {
        let line = doc.paragraph_text(0).expect("the first line");
        let mark = |o: &&engine::InlineObject| o.kind.note_reference().is_some();
        let objects = &doc.nth_paragraph(0).expect("the first line").inline_objects;
        let at = objects.iter().filter(mark).nth(nth).expect("a mark").at;
        assert!(line.is_char_boundary(at as usize));
        vec![put_caret(0, at), Command::GoToNote]
    };
    let mut way = match part {
        "header" => vec![band(Area::Header)],
        "footer" => vec![band(Area::Footer)],
        "first footnote" => note(0),
        "second footnote" => note(1),
        "endnote" => note(2),
        _ => {
            let (page, at) = point_in_box(&engine_with(doc), 0);
            vec![Command::PlaceCaretAtPoint { page, at }]
        }
    };
    way.push(Command::MoveCaret {
        direction: MoveDirection::DocEnd,
        extend: false,
    });
    way
}

/// The name of the open part, `None` in the text.
fn open(e: &Engine) -> Option<String> {
    let part = e.active_story.part()?;
    let of = |doc: &DocumentTree| {
        let blocks = doc.story_blocks(&part)?;
        let text = &blocks[0].as_paragraph()?.text;
        Some(text.replace(engine::text_input::OBJECT_SENTINEL, ""))
    };
    let now = of(e.undo.current()).expect("the open part is in the document");
    let name = |n: &&&str| now.trim().starts_with(**n);
    Some(
        PARTS
            .iter()
            .find(name)
            .expect("it says its name")
            .to_string(),
    )
}

fn record(tracked: bool) -> Vec<Command> {
    match tracked {
        true => vec![Command::ToggleTrackChanges { enabled: true }],
        false => vec![],
    }
}

fn undo(times: usize) -> Vec<Command> {
    vec![Command::Undo; times]
}

fn after(ways: Vec<Vec<Command>>) -> Engine {
    session(document(), ways.concat())
}

#[test]
fn a_step_of_the_text_closes_what_is_open() {
    for part in PARTS {
        for tracked in [false, true] {
            let what = format!("{part}, recorded: {tracked}");
            let made = || {
                vec![
                    record(tracked),
                    vec![put_caret(1, 6), type_text(" two")],
                    enter(part),
                ]
            };
            let e = after(made());
            assert_eq!(open(&e).as_deref(), Some(part), "{what}");
            let mut e = after([made(), vec![undo(1)]].concat());
            assert_eq!(body_text(&e, 1), "Report", "{what}");
            assert_eq!(place(&e), (None, false, (1, 6)), "{what}: undone");
            assert!(e.stashed_body_selection.is_none(), "{what}");
            ok(&mut e, type_text("X"));
            assert_eq!(body_text(&e, 1), "ReportX", "{what}");

            /* And the other way round, from the part again. */
            let again = [made(), vec![undo(1), enter(part), vec![Command::Redo]]].concat();
            let mut e = after(again);
            assert_eq!(place(&e), (None, false, (1, 10)), "{what}: redone");
            ok(&mut e, type_text("X"));
            assert_eq!(body_text(&e, 1), "Report twoX", "{what}");
        }
    }
}

#[test]
fn a_step_of_another_part_opens_that_one() {
    for (nth, part) in PARTS.into_iter().enumerate() {
        for other in [PARTS[(nth + 1) % 6], PARTS[(nth + 2) % 6]] {
            let mut e = after(vec![
                vec![put_caret(1, 3)],
                enter(part),
                vec![type_text("!!"), Command::ExitHeaderFooter],
                enter(other),
                undo(1),
            ]);
            let what = format!("{part}, from {other}");
            assert_eq!(open(&e).as_deref(), Some(part), "{what}");
            ok(&mut e, type_text("X"));
            let text = e.selection_doc().to_plain_text();
            assert!(
                text.trim_end().ends_with(&format!("{part}X")),
                "{text:?}: {what}"
            );
        }
    }
}

/// From the text further down: the part opens, on the page the step was made on,
/// and the text waits where it was left.
#[test]
fn a_step_of_a_part_is_taken_back_in_it_from_the_text() {
    for part in PARTS {
        for tracked in [false, true] {
            let what = format!("{part}, recorded: {tracked}");
            let mut e = after(vec![
                record(tracked),
                enter(part),
                vec![type_text("!!"), Command::ExitHeaderFooter, put_caret(3, 2)],
                undo(1),
            ]);
            assert_eq!(open(&e).as_deref(), Some(part), "{what}");
            let Event::SelectionChanged { editing_story, .. } = e.selection_changed() else {
                panic!("{what}");
            };
            /* Endnotes stand at the end of the document. */
            let page = u32::from(part == "endnote");
            assert_eq!(editing_story.expect("a story").page, page, "{what}");
            ok(&mut e, type_text("X"));
            let text = e.selection_doc().to_plain_text();
            assert!(
                text.trim_end().ends_with(&format!("{part}X")),
                "{text:?}: {what}"
            );
            ok(&mut e, Command::ExitHeaderFooter);
            assert_eq!(place(&e), (None, false, (3, 2)), "{what}: the text waits");
        }
    }
}

/// Word's own journey (issue #1354, question 5): a step in the text, one in the
/// header, one in a note, then all of them back and forth from the end.
#[test]
fn three_steps_in_three_places() {
    let made = || {
        vec![
            vec![put_caret(1, 6), type_text(" four")],
            enter("header"),
            vec![type_text(" hh"), Command::ExitHeaderFooter],
            enter("second footnote"),
            vec![type_text(" nn"), Command::ExitHeaderFooter],
            vec![put_caret(3, 6)],
        ]
    };
    let says = |e: &Engine| e.selection_doc().to_plain_text().trim_end().to_string();
    let undone: [(Option<&str>, &str); 3] = [
        (Some("second footnote"), "second footnote"),
        (Some("header"), "header"),
        (None, "Report"),
    ];
    for (i, (part, text)) in undone.into_iter().enumerate() {
        let e = after([made(), vec![undo(i + 1)]].concat());
        assert_eq!(open(&e).as_deref(), part, "undone {}", i + 1);
        match part {
            Some(_) => assert!(says(&e).ends_with(text), "{}", says(&e)),
            None => assert_eq!(place(&e), (None, false, (1, 6))),
        }
    }
    let redone: [(Option<&str>, &str); 3] = [
        (None, "Report four"),
        (Some("header"), "header hh"),
        (Some("second footnote"), "second footnote nn"),
    ];
    for (i, (part, text)) in redone.into_iter().enumerate() {
        let forth = vec![Command::Redo; i + 1];
        let mut e = after([made(), vec![undo(3), forth]].concat());
        assert_eq!(open(&e).as_deref(), part, "redone {}", i + 1);
        ok(&mut e, type_text("X"));
        match part {
            Some(_) => assert!(says(&e).ends_with(&format!("{text}X")), "{}", says(&e)),
            None => assert_eq!(body_text(&e, 1), format!("{text}X")),
        }
    }
}

/// A box in a box: each step in the one it was made in.
#[test]
fn a_step_of_the_outer_box_leaves_the_inner_one() {
    let mut e = engine_with(document());
    let outer = e.undo.current().text_box_addresses()[0].clone();
    let nest =
        |story: &DocumentTree| with_box(story, EnginePos::new(EngineBlockPath::top(0), 0), "inner");
    let doc = e
        .undo
        .current()
        .with_text_box_story_edit(std::slice::from_ref(&outer), nest);
    e.undo = UndoStack::new(doc.expect("the outer box"), 100);
    let story = |e: &Engine, inner: Option<u32>| {
        let inner = inner.map(|at| (EngineBlockPath::top(0), at));
        e.box_story((outer.0.clone(), outer.1, inner), 0)
    };
    let says = |e: &Engine| e.selection_doc().to_plain_text();

    e.enter_box(story(&e, Some(0)));
    ok(&mut e, put_caret(0, 0));
    ok(&mut e, type_text("in"));
    e.enter_box(story(&e, None));
    ok(&mut e, put_caret(0, 0));
    ok(&mut e, type_text("ab"));
    e.enter_box(story(&e, Some(2)));
    assert_eq!(says(&e), "ininner");

    ok(&mut e, Command::Undo);
    assert!(e.active_story.part() == story(&e, None).part(), "the outer");
    assert_eq!(place(&e).2, (0, 0));
    ok(&mut e, Command::Undo);
    assert_eq!(says(&e), "inner");
    ok(&mut e, type_text("X"));
    assert_eq!(says(&e), "Xinner");
}

/// The view goes with the caret, and the screen reader is told where it is.
#[test]
fn the_place_is_shown_and_said() {
    let mut e = engine_with(document());
    let made = [
        vec![put_caret(1, 6), type_text(" two")],
        enter("header"),
        vec![type_text("!"), Command::ExitHeaderFooter, put_caret(3, 2)],
    ];
    for cmd in made.concat() {
        ok(&mut e, cmd);
    }
    for (cmd, said) in [
        (Command::Undo, "Editing header"),
        (Command::Undo, "Returned to document body"),
        (Command::Redo, ""),
        (Command::Redo, "Editing header"),
    ] {
        e.pending_announcements.clear();
        let evt = ok(&mut e, cmd.clone());
        let told = std::mem::take(&mut e.pending_announcements);
        let told: Vec<_> = told.into_iter().map(|(_, told)| told).collect();
        match said {
            "" => assert!(told.is_empty(), "{cmd:?}: {told:?}"),
            _ => assert!(told[0].starts_with(said) && told.len() == 1, "{told:?}"),
        }
        let Event::SelectionChanged { reveal_caret, .. } = evt else {
            panic!("{evt:?}");
        };
        assert!(reveal_caret, "{cmd:?}: the view goes there");
    }
}
