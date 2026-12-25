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

/// A selection that ends at the very start of a line does not reach it (issue
/// #901), however many paragraphs of the file that line is made of.
#[test]
fn a_command_leaves_the_line_a_selection_ends_in_front_of() {
    let doc = paragraphs(&["one", "two", "three"]);
    let mut e = engine_with(deleted(&doc, pos(1, 0), pos(2, 3)));
    view(&mut e, V::NoMarkup);
    assert_eq!(copied(&mut e), "one\nee");
    select(&mut e, bpos_top(0, 1), bpos_top(2, 0));
    let (range, align) = (None, BridgeAlignment::Center);
    apply(&mut e, Command::SetParagraphAlign { range, align });
    let set = |i| {
        e.undo
            .stored()
            .nth_paragraph(i)
            .expect("a line")
            .props
            .alignment
    };
    assert_eq!(
        [0, 1, 2].map(set),
        [Some(engine::Alignment::Center), None, None]
    );
}

/// The keys that switch ask the line on the page: a second paragraph of the
/// file in it, struck mark and all, shows nothing of how it is set.
#[test]
fn a_key_that_switches_goes_by_the_line_that_shows() {
    use bridge::SelectionFormat as F;
    use engine::Alignment::{Center, Start};
    use engine::numbering::ListSynthesisKind;
    let centred = |d: DocumentTree| d.set_alignment(pos(1, 0), pos(1, 0), Center);
    let listed =
        |d: DocumentTree| d.toggle_list_on_range(pos(1, 0), pos(1, 0), ListSynthesisKind::Bullet);
    type Shown = fn(&engine::Paragraph) -> bool;
    let aligned: Shown = |p| p.props.alignment.unwrap_or(Start) == Center;
    let in_list: Shown = |p| p.list_item.is_some();
    let lines = || paragraphs(&["one", "two"]);
    for (doc, op, on) in [
        (centred(lines()), F::AlignCenter, aligned),
        (listed(lines()), F::BulletList, in_list),
    ] {
        let mut e = engine_with(deleted(&doc, pos(0, 3), pos(1, 0)));
        e.tracking_changes = true;
        view(&mut e, V::NoMarkup);
        assert_eq!(copied(&mut e), "onetwo");
        /* The caret is in "two"; the line looks like "one". */
        for shows in [true, false] {
            caret(&mut e, 1, 1);
            apply(&mut e, Command::FormatSelection { op });
            let line = e.undo.stored().resolve_all_revisions(true);
            let line = line.nth_paragraph(0).expect("the line");
            assert_eq!(line.text, "onetwo");
            assert_eq!(on(line), shows, "{op:?}");
        }
    }
}

/// A double-clicked word leaves the space in front of the next word (issue
/// #605): of the next one on the page.
#[test]
fn a_word_typed_over_stops_in_front_of_the_word_that_shows() {
    let last_word_gone = ("one two three", 8..13, "one x");
    let one_space_gone = ("one two  three", 8..9, "one x three");
    for (text, gone, left) in [last_word_gone, one_space_gone] {
        let doc = deleted(&paragraphs(&[text]), pos(0, gone.start), pos(0, gone.end));
        for tracking in [false, true] {
            let mut e = engine_with(doc.clone());
            e.tracking_changes = tracking;
            view(&mut e, V::NoMarkup);
            select(&mut e, bpos_top(0, 4), bpos_top(0, 8));
            e.note_words();
            type_text(&mut e, "x");
            assert_eq!(copied(&mut e), left, "{text}, tracking {tracking}");
        }
    }
}

/// A word of one line of the page may stand in several paragraphs of the file.
#[test]
fn a_word_goes_whole_across_a_deleted_paragraph_mark() {
    let doc = paragraphs(&["see one", "", "two more"]);
    let doc = deleted(&doc, pos(0, 7), pos(2, 0));
    let backwards = (false, bpos_top(2, 3), "see  more");
    let forwards = (true, bpos_top(0, 4), "see more");
    for (forward, at, left) in [backwards, forwards] {
        for tracking in [false, true] {
            let mut e = engine_with(doc.clone());
            e.tracking_changes = tracking;
            view(&mut e, V::NoMarkup);
            assert_eq!(copied(&mut e), "see onetwo more");
            select(&mut e, at.clone(), at.clone());
            let by_word = true;
            apply(&mut e, Command::DeleteAtCaret { forward, by_word });
            assert_eq!(copied(&mut e), left, "tracking {tracking}");
            apply(&mut e, Command::Undo);
            assert_eq!(copied(&mut e), "see onetwo more", "one step");
            assert!(!e.undo.can_undo());
        }
    }
}

/// New text goes on the text beside it on the page, whatever stands between
/// them in the file.
#[test]
fn typed_text_looks_like_the_text_that_shows_beside_it() {
    let bold = engine::SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let doc = paragraphs(&["Bold", "", "plain"]).apply_style(pos(0, 0), pos(0, 4), bold);
    let doc = deleted(&doc, pos(0, 4), pos(1, 0));
    let bold_x = |e: &Engine| {
        let doc = e.undo.stored();
        let mut lines = (0..).map_while(|i| doc.nth_paragraph(i));
        let line = lines.find(|p| p.text.contains('x')).expect("typed");
        let at = line.text.find('x').expect("typed") as u32;
        line.style_at(at).bold == Some(true)
    };
    for (shown_as, bold) in [(V::NoMarkup, true), (V::AllMarkup, false)] {
        let mut e = engine_with(doc.clone());
        e.tracking_changes = true;
        view(&mut e, shown_as);
        /* From the end of the line on. */
        select(&mut e, bpos_top(1, 0), bpos_top(2, 5));
        type_text(&mut e, "x");
        assert_eq!(bold_x(&e), bold, "{shown_as:?}");
    }
    /* Delete at the end of the line, then typing. */
    let mut e = engine_with(doc);
    e.tracking_changes = true;
    view(&mut e, V::NoMarkup);
    caret(&mut e, 0, 4);
    let (forward, by_word) = (true, false);
    apply(&mut e, Command::DeleteAtCaret { forward, by_word });
    type_text(&mut e, "x");
    assert_eq!(copied(&mut e), "Boldxplain");
    assert!(bold_x(&e));
}

/// Enter in a list item without text ends the list. Whether it has text says
/// the page.
#[test]
fn enter_ends_the_list_in_an_item_that_looks_empty() {
    /* Issue #1320 — struck text that shows makes it no other item. */
    for shown_as in [V::NoMarkup, V::AllMarkup] {
        let mut e = engine_with(paragraphs(&["one", "two"]));
        select(&mut e, bpos_top(0, 0), bpos_top(1, 3));
        apply(
            &mut e,
            Command::ToggleList {
                range: None,
                kind: bridge::ListKind::Bullet,
            },
        );
        e.tracking_changes = true;
        view(&mut e, shown_as);
        select(&mut e, bpos_top(1, 0), bpos_top(1, 3));
        backspace(&mut e);
        apply(&mut e, Command::SplitParagraph { at: None });
        let doc = e.undo.stored().resolve_all_revisions(true);
        let lines = (0..).map_while(|i| doc.nth_paragraph(i));
        let listed = lines.filter(|p| p.list_item.is_some()).count();
        assert_eq!(listed, 1, "{shown_as:?}");
        let before = e.undo.stored().resolve_all_revisions(false);
        assert_eq!(before.to_plain_text(), "one\ntwo");
        let two = before.nth_paragraph(1).expect("an item");
        assert!(two.list_item.is_some(), "a rejection brings it back");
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
    assert_eq!(copied(&mut e), "gone\nbody");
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
