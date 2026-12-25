//! Issue #1118 — "Different first page" and "Different odd & even" with a
//! header or footer open: ONE undo step, the empty part for the page's new
//! kind included. A replayed journal makes the same steps (issue #750:
//! `replay_journal_tests`).
//!
//! The real-UI twin is `ts/e2e/header-switch-undo.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::HeaderFooterArea;

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

/// Two pages of text.
fn two_pages() -> DocumentTree {
    let mut d = DocumentTree::from_text("one");
    d.blocks.clear();
    d.blocks.push_back(para("one\u{000C}"));
    d.blocks.push_back(para("two"));
    d
}

/// Everything one step has to give back.
#[derive(Clone, PartialEq)]
struct State {
    document: Vec<u8>,
    selection: Option<SelectionState>,
    story: StoryTarget,
}

fn state(e: &Engine) -> State {
    State {
        document: engine::snapshot::encode(e.undo.current()).expect("plain data"),
        selection: e.selection.clone(),
        story: e.active_story.clone(),
    }
}

fn typed(e: &mut Engine, text: &str) {
    let evt = apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

fn enter(e: &mut Engine, page: u32, area: HeaderFooterArea) {
    let evt = apply(
        e,
        Command::EnterHeaderFooter {
            page,
            area,
            slot: None,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

/// The text of the open header or footer, its page and its kind.
fn open_band(e: &Engine) -> (String, u32, engine::HeaderFooterRole) {
    let (page, role) = match &e.active_story {
        StoryTarget::Header { page, role, .. } | StoryTarget::Footer { page, role, .. } => {
            (*page, *role)
        }
        _ => panic!("no header or footer is open"),
    };
    let text = e.story_doc().expect("an open story").to_plain_text();
    (text, page, role)
}

/// Each switch, on the page whose kind it changes.
fn switches() -> [(Command, u32, engine::HeaderFooterRole); 2] {
    [
        (
            Command::SetTitlePage {
                enabled: true,
                slot: None,
            },
            0,
            engine::HeaderFooterRole::First,
        ),
        (
            Command::SetEvenOddHeaders {
                enabled: true,
                slot: None,
            },
            1,
            engine::HeaderFooterRole::Even,
        ),
    ]
}

/// The issue's table: one Ctrl+Z gives back the header, the unticked box and
/// the caret, one Ctrl+Y the empty header of the same page.
#[test]
fn one_undo_takes_the_switch_and_its_empty_part_back() {
    for area in [HeaderFooterArea::Header, HeaderFooterArea::Footer] {
        for (switch, page, role) in switches() {
            let mut e = engine_with(two_pages());
            enter(&mut e, page, area);
            typed(&mut e, "Head");
            for _ in 0..2 {
                apply(
                    &mut e,
                    Command::MoveCaret {
                        direction: MoveDirection::Left,
                        extend: false,
                    },
                );
            }
            let before = state(&e);
            let steps = e.undo.depth();

            let evt = apply(&mut e, switch.clone());
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
            assert_eq!(open_band(&e), (String::new(), page, role), "{switch:?}");
            assert_eq!(e.undo.depth(), steps + 1, "{area:?} {switch:?}: one step");
            let after = state(&e);

            let undone = apply(&mut e, Command::Undo);
            assert!(state(&e) == before, "{area:?} {switch:?}: one Undo");
            let Event::SelectionChanged {
                section_geometry: Some(geometry),
                ..
            } = &undone
            else {
                panic!("{undone:?}");
            };
            assert!(!geometry.title_pg && !geometry.even_odd_headers);
            apply(&mut e, Command::Redo);
            assert!(state(&e) == after, "{area:?} {switch:?}: one Redo");

            /* Typing goes on where the caret shows. */
            typed(&mut e, "First");
            assert_eq!(open_band(&e).0, "First");
            apply(&mut e, Command::Undo);
            apply(&mut e, Command::Undo);
            typed(&mut e, "X");
            assert_eq!(open_band(&e).0, "HeXad", "{area:?} {switch:?}");
        }
    }
}

/// Off again, and on with the part there: one step each, no second part.
#[test]
fn a_switch_to_a_part_that_exists_is_one_step_too() {
    for (switch, page, role) in switches() {
        let mut e = engine_with(two_pages());
        enter(&mut e, page, HeaderFooterArea::Header);
        typed(&mut e, "Head");
        apply(&mut e, switch.clone());
        typed(&mut e, "Other");
        let parts = e.undo.current().headers.len();
        let off = match switch {
            Command::SetTitlePage { .. } => Command::SetTitlePage {
                enabled: false,
                slot: None,
            },
            _ => Command::SetEvenOddHeaders {
                enabled: false,
                slot: None,
            },
        };
        for (cmd, text, kind) in [
            (off, "Head", engine::HeaderFooterRole::Default),
            (switch, "Other", role),
        ] {
            let before = state(&e);
            let steps = e.undo.depth();
            apply(&mut e, cmd.clone());
            assert_eq!(open_band(&e), (text.into(), page, kind), "{cmd:?}");
            assert_eq!(e.undo.depth(), steps + 1, "{cmd:?}: one step");
            assert_eq!(e.undo.current().headers.len(), parts, "{cmd:?}");
            apply(&mut e, Command::Undo);
            assert!(state(&e) == before, "{cmd:?}: one Undo");
            apply(&mut e, Command::Redo);
        }
    }
}

/// A word still being composed belongs to the header it was typed in, with
/// what was typed before it (issue #1230): the switch does not swallow it.
#[test]
fn a_composition_is_committed_before_the_switch() {
    for (switch, page, role) in switches() {
        let mut e = engine_with(two_pages());
        enter(&mut e, page, HeaderFooterArea::Header);
        typed(&mut e, "Head ");
        let written = e.undo.depth();
        apply(&mut e, Command::BeginComposition { at: None });
        apply(
            &mut e,
            Command::UpdateComposition {
                text: "日本".into(),
                target_range: None,
            },
        );
        apply(&mut e, switch.clone());
        assert_eq!(open_band(&e), (String::new(), page, role), "{switch:?}");
        /* What the browser still sends once the input lost the focus. */
        apply(&mut e, Command::EndComposition { commit: true });
        assert_eq!(open_band(&e).0, "", "{switch:?}");
        assert_eq!(e.undo.depth(), written + 1, "{switch:?}");
        apply(&mut e, Command::Undo);
        assert_eq!(open_band(&e).0, "Head 日本", "{switch:?}");
        apply(&mut e, Command::Undo);
        assert_eq!(open_band(&e).0, "", "{switch:?}");
    }
}

/// With the caret in the text the switches make no part and leave the caret.
#[test]
fn a_switch_from_the_text_makes_no_part() {
    for (switch, _, _) in switches() {
        let mut e = engine_with(two_pages());
        let before = state(&e);
        let steps = e.undo.depth();
        apply(&mut e, switch.clone());
        assert_eq!(e.undo.depth(), steps + 1, "{switch:?}");
        assert!(e.undo.current().headers.is_empty(), "{switch:?}");
        assert!(!e.story_active());
        apply(&mut e, Command::Undo);
        assert!(state(&e) == before, "{switch:?}");
    }
}
