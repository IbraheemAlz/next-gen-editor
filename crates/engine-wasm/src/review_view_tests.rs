//! Issues #47 / #67 — the page through a review view: what is laid out, that
//! every answer names a place of the document, and that working on the page
//! of a view is working on the document it shows.

use super::*;
use crate::story_tab_tests::{apply, engine_with, header_rid};
use bridge::{ErrorKind, FormattingToggle, HeaderFooterArea, MarkupView as V};
use engine::NoteKind;

const DATE: &str = "2026-12-24T07:00:00Z";
const WHO: &str = "Reviewer";

fn pos(block: u32, offset: u32) -> EnginePos {
    EnginePos::new(EngineBlockPath::top(block), offset)
}

fn paragraphs(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()))
}

fn deleted(d: &DocumentTree, start: EnginePos, end: EnginePos) -> DocumentTree {
    d.tracked_delete_range(start, end, WHO.into(), DATE.into())
}

fn inserted(d: &DocumentTree, at: EnginePos, text: &str) -> DocumentTree {
    d.tracked_insert_text(at, text, WHO.into(), DATE.into())
}

fn view(e: &mut Engine, view: V) -> Event {
    apply(e, Command::SetMarkupView { view })
}

fn select(e: &mut Engine, start: BridgeLogicalPos, caret: BridgeLogicalPos) -> Event {
    let (from, to) = ordered(start, caret.clone());
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: from,
                end: to,
            },
            caret,
        },
    )
}

fn caret(e: &mut Engine, block: u32, offset: u32) -> Event {
    select(e, bpos_top(block, offset), bpos_top(block, offset))
}

fn type_text(e: &mut Engine, text: &str) -> Event {
    let text = text.to_owned();
    apply(e, Command::InsertText { at: None, text })
}

fn backspace(e: &mut Engine) -> Event {
    apply(
        e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    )
}

fn move_caret(e: &mut Engine, direction: MoveDirection, extend: bool) -> Event {
    apply(e, Command::MoveCaret { direction, extend })
}

fn caret_at(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

/// The text the page shows, as Select All and Copy read it.
fn copied(e: &mut Engine) -> String {
    apply(e, Command::SelectAll);
    match apply(e, Command::GetSelectionAsClipboard { include_docx: None }) {
        Event::ClipboardPayload { plain, .. } => plain,
        other => panic!("{other:?}"),
    }
}

/// The lines of the page: which bytes of which paragraph, and where.
fn lines(e: &mut Engine) -> String {
    e.in_view(|e| {
        let geom = e.document_geometry().expect("laid out");
        geom.iter()
            .map(|l| {
                let slots: Vec<_> = l.slots.iter().map(|s| (s.byte, s.x)).collect();
                format!(
                    "{:?} {}..{} y {} h {} base {} {slots:?}\n",
                    l.path, l.start_byte, l.end_byte, l.y_top, l.height, l.baseline
                )
            })
            .collect()
    })
}

/// "one [del: two ]three[ins:!]" / a deleted paragraph / a table whose middle
/// row is deleted and whose last one is inserted / "end".
fn reviewed() -> DocumentTree {
    let d = paragraphs(&["one two three", "gone for good", "end"]);
    let d = d.insert_table(EngineBlockPath::top(2), 2, 2);
    let cell = |row, col| {
        EnginePos::new(
            EngineBlockPath::top(2)
                .push(EnginePathStep::Cell { row, col })
                .push(EnginePathStep::Block(0)),
            0,
        )
    };
    let d = d
        .insert_text(cell(0, 0), "a")
        .insert_text(cell(1, 0), "b")
        .insert_text(cell(1, 1), "c");
    let d = d.tracked_insert_row(EngineBlockPath::top(2), 2, WHO, DATE);
    let d = d.tracked_delete_row(EngineBlockPath::top(2), 1, WHO, DATE);
    let d = deleted(&d, pos(1, 0), EnginePos::new(cell(0, 0).path, 0));
    let d = deleted(&d, pos(0, 4), pos(0, 8));
    inserted(&d, pos(0, 13), "!")
}

#[test]
fn a_view_lays_out_the_document_it_shows() {
    let doc = reviewed();
    for (v, accept) in [
        (V::NoMarkup, true),
        (V::SimpleMarkup, true),
        (V::Original, false),
    ] {
        let mut e = engine_with(doc.clone());
        let all = lines(&mut e);
        view(&mut e, v);
        let mut plain = engine_with(doc.resolve_all_revisions(accept));
        assert_eq!(lines(&mut e), lines(&mut plain), "{v:?}");
        assert_eq!(copied(&mut e), copied(&mut plain), "{v:?}");
        assert_ne!(lines(&mut e), all);
        view(&mut e, V::AllMarkup);
        assert_eq!(lines(&mut e), all, "and back");
        assert!(!e.viewing());
    }
}

#[test]
fn a_view_is_no_edit() {
    let mut e = engine_with(reviewed());
    let saved = |e: &mut Engine| match apply(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    };
    let before = (saved(&mut e), e.mutation_seq, e.undo.depth());
    for v in [V::Original, V::NoMarkup, V::SimpleMarkup] {
        let Event::SelectionChanged {
            markup_view,
            has_changes,
            page_revision,
            ..
        } = view(&mut e, v)
        else {
            panic!("a selection");
        };
        assert_eq!(markup_view, v);
        assert!(has_changes, "hidden, not gone");
        assert!(page_revision > before.1, "the page shows another text");
        assert_eq!((saved(&mut e), e.mutation_seq, e.undo.depth()), before);
    }
}

/// The caret and every place the shell is told about are in the document:
/// block 0 is a deleted paragraph, so nothing on the page is in it.
#[test]
fn every_answer_names_a_place_of_the_document() {
    let doc = deleted(
        &paragraphs(&["all of it goes", "see https://example.com here", "last"]),
        pos(0, 0),
        pos(1, 0),
    );
    let mut e = engine_with(doc);
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(1, 4),
                end: bpos_top(1, 23),
            },
            caret: bpos_top(1, 23),
        },
    );
    let set = apply(
        &mut e,
        Command::SetLink {
            target: Some(bridge::LinkAddress::Url {
                url: "https://example.com".into(),
            }),
            text: None,
        },
    );
    assert!(matches!(set, Event::SelectionChanged { .. }), "{set:?}");
    view(&mut e, V::NoMarkup);
    let first = bpos_top(1, 0).path;
    let y = 80.0;
    let at = |x: f32| BridgePoint { x, y };
    let replies = [
        apply(&mut e, Command::HitTest { at: at(75.0) }),
        apply(
            &mut e,
            Command::PlaceCaretAtPoint {
                page: 0,
                at: at(75.0),
            },
        ),
        apply(&mut e, Command::SelectWordAt { at: at(75.0) }),
        apply(&mut e, Command::SelectParagraphAt { at: at(75.0) }),
        apply(
            &mut e,
            Command::ResolveLinkAtPoint {
                page: 0,
                at: at(130.0),
            },
        ),
        caret(&mut e, 1, 10),
        apply(&mut e, Command::SelectAll),
        apply(
            &mut e,
            Command::GetSelectionAsClipboard { include_docx: None },
        ),
    ];
    let wire = format!("{:?}", bpos_top(0, 0).path);
    for reply in &replies {
        assert!(!matches!(reply, Event::Error { .. }), "{reply:?}");
        let said = format!("{reply:?}");
        assert!(!said.contains(&wire), "{said}");
        assert!(
            said.contains(&format!("{first:?}")) || matches!(reply, Event::LinkTarget { .. }),
            "{said}"
        );
    }
    let Event::LinkTarget {
        link: Some(link), ..
    } = &replies[4]
    else {
        panic!("a link is there: {:?}", replies[4]);
    };
    assert_eq!((&link.path, link.start, link.end), (&first, 4, 23));
}

#[test]
fn typing_lands_where_the_caret_stands_on_the_page() {
    let doc = deleted(&paragraphs(&["one two three"]), pos(0, 4), pos(0, 8));
    let mut e = engine_with(doc);
    e.tracking_changes = true;
    view(&mut e, V::NoMarkup);
    /* "one |three": the caret comes from the left, from the right, and typed
    text comes out where it stands either way. */
    caret(&mut e, 0, 3);
    move_caret(&mut e, MoveDirection::Right, false);
    type_text(&mut e, "x");
    assert_eq!(copied(&mut e), "one xthree");
    caret(&mut e, 0, 10);
    move_caret(&mut e, MoveDirection::Left, false);
    type_text(&mut e, "y");
    let shown = copied(&mut e);
    assert!(shown == "one xythree" || shown == "one yxthree", "{shown}");
    /* Recorded, and undone one by one. */
    let stored = e.undo.stored().resolve_all_revisions(false);
    assert_eq!(stored.to_plain_text(), "one two three");
}

#[test]
fn backspace_takes_the_character_the_reader_sees() {
    let doc = deleted(&paragraphs(&["one two three"]), pos(0, 4), pos(0, 8));
    for tracking in [false, true] {
        let mut e = engine_with(doc.clone());
        e.tracking_changes = tracking;
        view(&mut e, V::NoMarkup);
        /* The caret in front of "three", behind the deleted "two ". */
        caret(&mut e, 0, 8);
        backspace(&mut e);
        assert_eq!(copied(&mut e), "onethree", "tracking {tracking}");
        assert!(e.undo.stored().has_revisions());
        apply(&mut e, Command::Undo);
        assert_eq!(copied(&mut e), "one three", "one step");
        assert!(!e.undo.can_undo());
    }
}

#[test]
fn a_paragraph_without_its_mark_is_one_with_the_next() {
    let doc = deleted(&paragraphs(&["one", "two"]), pos(0, 3), pos(1, 0));
    let mut e = engine_with(doc);
    view(&mut e, V::NoMarkup);
    assert_eq!(copied(&mut e), "onetwo");
    /* Backspace in front of "two" takes the "e", it does not join again. */
    caret(&mut e, 1, 0);
    backspace(&mut e);
    assert_eq!(copied(&mut e), "ontwo");
    /* A paragraph command reaches all of what looks like one paragraph. */
    caret(&mut e, 1, 1);
    let range = BridgeLogicalRange {
        start: caret_at(&e),
        end: caret_at(&e),
    };
    let align = BridgeAlignment::Center;
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(range),
            align,
        },
    );
    for n in 0..2 {
        let p = e.undo.stored().nth_paragraph(n).expect("a paragraph");
        let center = Some(engine::Alignment::Center);
        assert_eq!(p.props.alignment, center, "paragraph {n}");
    }
}

#[test]
fn the_original_is_read_only_and_says_so() {
    let mut e = engine_with(reviewed());
    view(&mut e, V::Original);
    caret(&mut e, 0, 5);
    let depth = e.undo.depth();
    let refused = [
        type_text(&mut e, "x"),
        backspace(&mut e),
        apply(
            &mut e,
            Command::ToggleFormatting {
                attr: FormattingToggle::Bold,
                underline_style: None,
            },
        ),
        apply(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 }),
    ];
    for evt in refused {
        let Event::Error { kind, message, .. } = evt else {
            panic!("refused: {evt:?}");
        };
        assert_eq!(kind, Some(ErrorKind::OriginalView), "{message}");
    }
    assert_eq!(e.undo.depth(), depth);
    /* Deciding, a comment and the switch of review mode go on. */
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    assert!(e.tracking_changes);
    let decided = apply(&mut e, Command::RejectAllRevisions);
    assert!(
        matches!(decided, Event::SelectionChanged { .. }),
        "{decided:?}"
    );
    assert!(!e.undo.stored().has_revisions());
    let evt = type_text(&mut e, "x");
    assert!(
        matches!(evt, Event::Error { .. }),
        "the view stands: {evt:?}"
    );
    view(&mut e, V::AllMarkup);
    let evt = type_text(&mut e, "x");
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

#[test]
fn a_restored_session_keeps_the_view_and_another_document_shows_all() {
    let mut e = engine_with(reviewed());
    view(&mut e, V::NoMarkup);
    caret(&mut e, 0, 8);
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    let mut other = engine_with(paragraphs(&["x"]));
    other.restore_from_bytes(&snapshot).expect("restored");
    assert_eq!(other.markup_view(), V::NoMarkup);
    assert_eq!(copied(&mut other), copied(&mut e));
    apply(&mut other, Command::CloseDocument { defaults: None });
    assert_eq!(other.markup_view(), V::AllMarkup);
}

#[test]
fn a_story_of_its_own_shows_its_changes_the_same_way() {
    let mut e = engine_with(paragraphs(&["gone", "body"]));
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    type_text(&mut e, "head old");
    e.tracking_changes = true;
    select(&mut e, bpos_top(0, 5), bpos_top(0, 8));
    type_text(&mut e, "new");
    let rid = header_rid(&e);
    view(&mut e, V::NoMarkup);
    assert_eq!(header_rid(&e), rid, "still in the header");
    assert_eq!(copied(&mut e), "head new");
    caret(&mut e, 0, 5);
    backspace(&mut e);
    assert_eq!(copied(&mut e), "headnew", "the space in front of the words");
    apply(&mut e, Command::ExitHeaderFooter);
    assert_eq!(copied(&mut e), "body", "no copy holds struck text (#1102)");
    /* A header made on a page that shows other blocks than the document. */
    let doc = deleted(&paragraphs(&["gone", "body"]), pos(0, 0), pos(1, 0));
    let mut e = engine_with(doc);
    view(&mut e, V::NoMarkup);
    let evt = apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Footer,
            slot: None,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    type_text(&mut e, "page");
    assert_eq!(copied(&mut e), "page");
    assert_eq!(e.undo.stored().footers.len(), 1);
    view(&mut e, V::AllMarkup);
    apply(&mut e, Command::ExitHeaderFooter);
    assert_eq!(copied(&mut e), "body", "no copy holds struck text (#1102)");
}

/// A note whose reference is in deleted text is on no page of the view: the
/// caret in it goes back to the body, and the document keeps it.
#[test]
fn a_story_the_page_does_not_show_is_left() {
    let (doc, _) = paragraphs(&["one two"]).insert_note_at(pos(0, 7), NoteKind::Footnote);
    let doc = deleted(&doc, pos(0, 3), pos(0, 10));
    let mut e = engine_with(doc);
    e.active_story = StoryTarget::Note {
        kind: NoteKind::Footnote,
        id: 1,
        page: 0,
        section_block: 0,
    };
    e.stashed_body_selection = e.selection.clone();
    view(&mut e, V::NoMarkup);
    assert!(e.active_story == StoryTarget::Body);
    assert_eq!(copied(&mut e), "one");
    let note = |e: &Engine| e.undo.stored().story_refs().len();
    assert_eq!(note(&e), 2, "the body and the note");
}

#[test]
fn composed_text_shows_and_lands_on_the_page() {
    let doc = deleted(&paragraphs(&["one two three"]), pos(0, 4), pos(0, 8));
    let mut e = engine_with(doc);
    e.tracking_changes = true;
    view(&mut e, V::NoMarkup);
    caret(&mut e, 0, 8);
    let at = caret_at(&e);
    let begin = Some(at.clone());
    apply(&mut e, Command::BeginComposition { at: begin });
    let evt = apply(
        &mut e,
        Command::UpdateComposition {
            text: "你".into(),
            target_range: None,
        },
    );
    let Event::CompositionUpdated { at: told, .. } = evt else {
        panic!("{evt:?}");
    };
    assert_eq!(told, at, "in the document");
    apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(copied(&mut e), "one 你three");
}

/// Issue #845 — a match reads what the page shows, and is found again.
#[test]
fn find_reads_the_page() {
    let doc = deleted(&paragraphs(&["one two three"]), pos(0, 4), pos(0, 8));
    let mut e = engine_with(doc);
    let count = |e: &mut Engine, text: &str| {
        let query = bridge::FindQuery {
            text: text.into(),
            ..Default::default()
        };
        let find = Command::Find {
            query,
            first_row: 0,
            rows: 0,
        };
        match apply(e, find) {
            Event::FindResults { count, .. } => count,
            other => panic!("{other:?}"),
        }
    };
    view(&mut e, V::NoMarkup);
    assert_eq!(count(&mut e, "one three"), 1);
    assert_eq!(count(&mut e, "two"), 0);
    view(&mut e, V::Original);
    assert_eq!(count(&mut e, "two three"), 1);
}
