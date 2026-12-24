//! Issue #893 — a typed address becomes a link, in an undo step of its own.
//! What an address is: `engine/src/link_typed.rs`. The real keyboard:
//! `ts/e2e/typed-links.spec.ts`.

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
    block_on(e.apply(cmd))
}

fn park(e: &mut Engine, caret: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    apply(e, Command::SetSelection { range, caret });
}

fn engine(text: &str) -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(text));
    park(&mut e, bpos_top(0, text.len() as u32));
    e
}

fn key(ch: char) -> Command {
    match ch {
        '\n' => Command::SplitParagraph { at: None },
        _ => Command::InsertText {
            at: None,
            text: ch.to_string(),
        },
    }
}

fn type_keys(e: &mut Engine, text: &str) {
    for ch in text.chars() {
        let evt = apply(e, key(ch));
        assert!(!matches!(evt, Event::Error { .. }), "{ch:?}: {evt:?}");
    }
}

/// The links of the story the caret is in: text and address.
fn links(e: &Engine) -> Vec<(String, String)> {
    let doc = e.selection_doc();
    let mut out = Vec::new();
    engine::fields::for_each_paragraph_deep(&doc.blocks, &mut |_, p| {
        out.extend(p.links().into_iter().map(|l| {
            let text = p.text[l.start as usize..l.end as usize].to_owned();
            (text, l.address)
        }));
    });
    out
}

fn link(text: &str, address: &str) -> Vec<(String, String)> {
    vec![(text.to_owned(), address.to_owned())]
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.clone().expect("a caret").caret
}

const SITE: &str = "https://example.com";

#[test]
fn a_space_makes_the_address_a_link_and_one_undo_gives_the_text_back() {
    let mut e = engine("");
    type_keys(&mut e, "See https://example.com/a.");
    assert_eq!(links(&e), [], "it may go on");
    let depth = e.undo.depth();
    type_keys(&mut e, " ");
    assert_eq!(
        links(&e),
        link("https://example.com/a", "https://example.com/a")
    );
    assert_eq!(
        e.undo.depth(),
        depth + 1,
        "the space is typing, the link a step"
    );
    assert_eq!(caret(&e), bpos_top(0, 27));

    apply(&mut e, Command::Undo);
    assert_eq!(links(&e), []);
    assert_eq!(
        e.undo.current().to_plain_text(),
        "See https://example.com/a. "
    );
    assert_eq!(caret(&e), bpos_top(0, 27));
    apply(&mut e, Command::Redo);
    assert_eq!(links(&e).len(), 1);

    /* What comes next is typing, no link and not in its look. */
    type_keys(&mut e, "now ");
    assert_eq!(links(&e).len(), 1);
    let doc = e.undo.current().clone();
    let p = doc.blocks[0].as_paragraph().expect("a paragraph").clone();
    let look = |at| p.style_at(at).char_style;
    assert_eq!(look(5).as_deref(), Some("Hyperlink"));
    assert_eq!((look(1), look(28)), (None, None));
    apply(&mut e, Command::Undo);
    assert_eq!(
        e.undo.current().to_plain_text(),
        "See https://example.com/a. "
    );
    assert_eq!(links(&e).len(), 1);
}

#[test]
fn enter_ends_an_address_too() {
    let mut e = engine("");
    type_keys(&mut e, "me@example.com\n");
    assert_eq!(links(&e), link("me@example.com", "mailto:me@example.com"));
    assert_eq!(caret(&e), bpos_top(1, 0));
    apply(&mut e, Command::Undo);
    assert_eq!(links(&e), []);
    assert_eq!(e.undo.current().blocks.len(), 2, "the new paragraph stays");
    apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current().blocks.len(), 1);
    assert_eq!(e.undo.current().to_plain_text(), "me@example.com");
}

/// Undone once, it is not made again by the next word.
#[test]
fn an_undone_link_stays_away() {
    let mut e = engine("");
    type_keys(&mut e, "www.example.com ");
    assert_eq!(
        links(&e),
        link("www.example.com", "https://www.example.com")
    );
    apply(&mut e, Command::Undo);
    type_keys(&mut e, "is a site. ");
    assert_eq!(links(&e), []);
}

#[test]
fn it_works_in_a_header_and_in_a_cell() {
    let (mut e, _) = story_tab_tests::header_table_engine();
    let at = caret(&e);
    assert!(e.story_active());
    type_keys(&mut e, " https://example.com ");
    assert_eq!(links(&e), link(SITE, SITE));
    assert_eq!(caret(&e).offset, at.offset + 21);
    let body = |e: &Engine| {
        e.undo
            .current()
            .blocks
            .iter()
            .all(|b| b.as_paragraph().is_none_or(|p| p.links().is_empty()))
    };
    assert!(body(&e));
    apply(&mut e, Command::Undo);
    assert_eq!(links(&e), []);
}

/// In review mode the link is part of the insertion the typing made.
#[test]
fn in_review_mode_it_is_one_insertion() {
    let mut e = engine("old ");
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    type_keys(&mut e, "https://example.com ");
    assert_eq!(links(&e), link(SITE, SITE));
    let p = e.undo.current().blocks[0]
        .as_paragraph()
        .expect("p")
        .clone();
    let kinds: Vec<_> = p
        .revisions
        .iter()
        .map(|r| (r.kind, r.start, r.end))
        .collect();
    assert_eq!(kinds, [(engine::RevisionKind::Insert, 4, 24)]);
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(e.undo.current().to_plain_text(), "old ");
    assert_eq!(links(&e), []);

    /* Text that is there already is not marked as changed by a space. */
    let mut e = engine(SITE);
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    type_keys(&mut e, " ");
    assert_eq!(links(&e), []);
}

#[test]
fn a_paste_or_a_refused_key_makes_none() {
    let mut e = engine("");
    let text = "https://example.com ".to_owned();
    apply(&mut e, Command::PastePlain { text: text.clone() });
    apply(&mut e, Command::InsertText { at: None, text });
    assert_eq!(links(&e), []);

    let mut e = engine(SITE);
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "\u{FFFE}".into(),
        },
    );
    assert_eq!(links(&e), []);
    /* Typed over a selection, the address is ended all the same. */
    let mut e = engine("https://example.com and");
    let range = BridgeLogicalRange {
        start: bpos_top(0, 19),
        end: bpos_top(0, 23),
    };
    let caret = range.end.clone();
    apply(&mut e, Command::SetSelection { range, caret });
    type_keys(&mut e, " ");
    assert_eq!(links(&e), link(SITE, SITE));
}

/// A replay (`Command::Recover`, nothing laid out) makes the same steps.
#[cfg(feature = "fuzz-native")]
#[test]
fn a_replayed_session_has_the_same_links_and_steps() {
    let session: Vec<Command> = "a https://example.com b me@example.com\nc"
        .chars()
        .map(key)
        .collect();
    let mut live = tests::test_engine_with_doc(DocumentTree::from_text(""));
    let snapshot = live.snapshot_bytes().expect("snapshot");
    park(&mut live, bpos_top(0, 0));
    let mut log_tail = vec![Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(0, 0),
            end: bpos_top(0, 0),
        },
        caret: bpos_top(0, 0),
    }];
    for cmd in session {
        apply(&mut live, cmd.clone());
        log_tail.push(cmd);
    }
    let mut again = tests::test_engine_with_doc(DocumentTree::from_text(""));
    let evt = apply(
        &mut again,
        Command::Recover {
            snapshot,
            log_tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    assert_eq!(links(&live).len(), 2);
    loop {
        assert_eq!(links(&live), links(&again));
        assert_eq!(
            live.undo.current().to_plain_text(),
            again.undo.current().to_plain_text()
        );
        assert_eq!(live.undo.depth(), again.undo.depth());
        assert_eq!(caret(&live), caret(&again));
        if !live.undo.can_undo() {
            break;
        }
        apply(&mut live, Command::Undo);
        apply(&mut again, Command::Undo);
    }
}
