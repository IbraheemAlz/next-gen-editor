//! Issue #1340 — footnotes become endnotes and back by command: at the caret,
//! in the open note, all at once; one undo step, the record of review mode, the
//! file. What a conversion does to a document: `engine::note_convert`. With
//! real clicks: `note-convert.spec.ts`.

use super::cell_note_tests::{caret_at, in_cell, insert, ok, typed};
use super::note_container_tests::marks_in;
use super::review_record_tests::{A4, assert_same_package, check, open, parts, save, track};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{ErrorKind, NotesToConvert as These};
use engine::NoteKind::{self, Endnote, Footnote};
use format_docx::test_fixtures::{note_reference, note_separators, note_xml, notes_docx};

const KINDS: [NoteKind; 2] = [Footnote, Endnote];

fn selected(evt: Event) -> (BridgeLogicalPos, BridgeLogicalPos) {
    match evt {
        Event::SelectionChanged { range, .. } => (range.start, range.end),
        other => panic!("no selection: {other:?}"),
    }
}

fn convert(e: &mut Engine, notes: These) -> (BridgeLogicalPos, BridgeLogicalPos) {
    selected(ok(e, Command::ConvertNotes { notes }))
}

/// What the text refers to, in its order: each note's kind and words.
fn notes(e: &Engine) -> Vec<(NoteKind, String)> {
    let doc = e.undo.stored();
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| {
        let marks = p.inline_objects.iter();
        out.extend(marks.filter_map(|o| o.kind.note_reference()).map(|note| {
            let story = doc.note_story(note).expect("the note");
            let p = story.body[0].as_paragraph().expect("its text");
            let words = p.text.trim_start_matches(['\u{FFFC}', ' ']);
            (note.kind, words.to_owned())
        }));
    });
    out
}

fn said(rows: &[(NoteKind, &str)]) -> Vec<(NoteKind, String)> {
    let row = |&(kind, words): &(NoteKind, &str)| (kind, words.to_owned());
    rows.iter().map(row).collect()
}

/// The marks the pages show.
fn marks(e: &Engine) -> Vec<String> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    pages
        .iter()
        .flat_map(|page| marks_in(&page.blocks))
        .collect()
}

fn note(e: &Engine) -> Option<NoteKind> {
    match e.active_story {
        StoryTarget::Note { kind, .. } => Some(kind),
        _ => None,
    }
}

fn behind(mark: &BridgeLogicalPos) -> BridgeLogicalPos {
    BridgeLogicalPos {
        offset: mark.offset + 3,
        ..mark.clone()
    }
}

/// "one two" in the body and in a cell under it, both with a note behind the
/// first word; where the marks stand.
fn with_notes(kind: NoteKind, text: &str) -> (Engine, [BridgeLogicalPos; 2]) {
    let mut e = engine_with(DocumentTree::from_text(text));
    let word = text.find(' ').expect("two words") as u32;
    let at = bpos_top(1, 0).path;
    let (rows, cols) = (1, 2);
    ok(&mut e, Command::InsertTable { at, rows, cols });
    let cell = in_cell(&[(1, 0, 1)], 0);
    caret_at(&mut e, &cell);
    typed(&mut e, text);
    let marks = [bpos_top(0, word), in_cell(&[(1, 0, 1)], word)];
    for (mark, words) in marks.iter().zip(["first", "second"]) {
        caret_at(&mut e, mark);
        insert(&mut e, kind, words);
    }
    (e, marks)
}

/// "one", a footnote, " two", an endnote; both parts in the file.
fn noted_file() -> Vec<u8> {
    let body = format!(
        "<w:p><w:r><w:t>one</w:t></w:r>{}<w:r><w:t xml:space=\"preserve\"> two</w:t></w:r>{}\
         </w:p>{A4}",
        note_reference("footnote", 1),
        note_reference("endnote", 1)
    );
    let part = |part| note_separators(part, "") + &note_xml(part, 1, "", part);
    notes_docx(&body, &part("footnote"), &part("endnote"), "", "")
}

#[test]
fn the_note_at_the_caret_becomes_one_of_the_other_kind() {
    for kind in KINDS {
        for text in ["one two", "واحد اثنان"] {
            let (mut e, marks) = with_notes(kind, text);
            let before = parts(&save(&mut e));
            for (i, mark) in marks.iter().enumerate() {
                let mut now = [(kind, "first"), (kind, "second")];
                now[i].0 = kind.other();
                let after = behind(mark);
                for (start, end) in [(&after, &after), (mark, mark), (mark, &after)] {
                    let (start, end) = (start.clone(), end.clone());
                    let caret = end.clone();
                    let range = BridgeLogicalRange {
                        start: start.clone(),
                        end: end.clone(),
                    };
                    ok(&mut e, Command::SetSelection { range, caret });
                    assert_eq!(convert(&mut e, These::This), (start, end));
                    assert_eq!(notes(&e), said(&now), "{text}");
                    assert_eq!(note(&e), None, "the caret stays in the text");
                    ok(&mut e, Command::Undo);
                    let undone = parts(&save(&mut e));
                    assert_same_package(&before, &undone, "undone in one step");
                    ok(&mut e, Command::Redo);
                    assert_eq!(notes(&e), said(&now));
                    /* And back, at the same place. */
                    convert(&mut e, These::This);
                    assert_eq!(notes(&e), said(&[(kind, "first"), (kind, "second")]));
                    ok(&mut e, Command::Undo);
                    ok(&mut e, Command::Undo);
                }
            }
        }
    }
}

#[test]
fn an_open_note_stays_open_as_what_it_is_now() {
    for kind in KINDS {
        for tracked in [false, true] {
            let (mut e, marks) = with_notes(kind, "one two");
            track(&mut e, tracked);
            for (i, mark) in marks.iter().enumerate() {
                caret_at(&mut e, &behind(mark));
                ok(&mut e, Command::GoToNote);
                /* Behind "fi", "se": the mark, a space, two letters. */
                let inside = bpos_top(0, 6);
                caret_at(&mut e, &inside);
                let there = convert(&mut e, These::This);
                assert_eq!(there, (inside.clone(), inside.clone()));
                assert_eq!(note(&e), Some(kind.other()));
                typed(&mut e, "X");
                let words = ["fiXrst", "seXcond"][i];
                let made = (kind.other(), words.to_owned());
                assert!(notes(&e).contains(&made), "{:?}", notes(&e));
                ok(&mut e, Command::Undo);
                assert_eq!(note(&e), Some(kind.other()));
                ok(&mut e, Command::Undo);
                assert_eq!(note(&e), Some(kind), "as it was opened");
                assert_eq!(notes(&e), said(&[(kind, "first"), (kind, "second")]));
                ok(&mut e, Command::Redo);
                assert_eq!(note(&e), Some(kind.other()));
                /* Behind the mark it has now: in review mode the second one. */
                let home = BridgeLogicalPos {
                    offset: mark.offset + if tracked { 6 } else { 3 },
                    ..mark.clone()
                };
                let back = selected(ok(&mut e, Command::GoToNote));
                assert_eq!(back, (home.clone(), home));
                assert_eq!(note(&e), None);
                ok(&mut e, Command::Undo);
                ok(&mut e, Command::ExitHeaderFooter);
            }
        }
    }
}

#[test]
fn all_notes_of_a_kind_go_and_both_kinds_change_places() {
    let mut e = engine_with(DocumentTree::from_text("one two three"));
    for (at, kind, words) in [(13, Footnote, "c"), (7, Endnote, "b"), (3, Footnote, "a")] {
        caret_at(&mut e, &bpos_top(0, at));
        insert(&mut e, kind, words);
    }
    let was = said(&[(Footnote, "a"), (Endnote, "b"), (Footnote, "c")]);
    assert_eq!(
        (notes(&e), marks(&e)),
        (was.clone(), vec!["1".into(), "i".into(), "2".into()])
    );
    let caret = bpos_top(0, 8);
    caret_at(&mut e, &caret);
    let steps = e.undo.depth();
    let all = [Endnote; 3].into_iter().zip(["a", "b", "c"]);
    let ends = said(&all.collect::<Vec<_>>());
    let all = [Footnote; 3].into_iter().zip(["a", "b", "c"]);
    let feet = said(&all.collect::<Vec<_>>());
    let swapped = said(&[(Endnote, "a"), (Footnote, "b"), (Endnote, "c")]);
    for (these, now, shown) in [
        (These::Footnotes, ends, ["i", "ii", "iii"]),
        (These::Endnotes, feet, ["1", "2", "3"]),
        (These::All, swapped, ["i", "1", "ii"]),
    ] {
        assert_eq!(convert(&mut e, these), (caret.clone(), caret.clone()));
        assert_eq!(
            (notes(&e), marks(&e)),
            (now, shown.map(String::from).to_vec())
        );
        assert_eq!(e.undo.depth(), steps + 1);
        ok(&mut e, Command::Undo);
        assert_eq!(notes(&e), was);
    }
}

#[test]
fn without_a_note_to_convert_nothing_happens() {
    for kind in KINDS {
        let (mut e, marks) = with_notes(kind, "one two");
        let caret = bpos_top(0, 0);
        caret_at(&mut e, &caret);
        let steps = e.undo.revision();
        let evt = apply(&mut e, Command::ConvertNotes { notes: These::This });
        let kind_of = |evt: &Event| match evt {
            Event::Error { kind, .. } => *kind,
            _ => None,
        };
        assert_eq!(kind_of(&evt), Some(ErrorKind::NoSuchTarget), "{evt:?}");
        /* There is none of the other kind. */
        let none = match kind {
            Footnote => These::Endnotes,
            Endnote => These::Footnotes,
        };
        assert_eq!(convert(&mut e, none), (caret.clone(), caret));
        /* A struck reference is on its way out already. */
        track(&mut e, true);
        caret_at(&mut e, &behind(&marks[0]));
        assert_eq!(e.undo.revision(), steps, "nothing was a step");
        convert(&mut e, These::This);
        let steps = e.undo.revision();
        caret_at(&mut e, &behind(&marks[0]));
        convert(&mut e, These::This);
        assert_eq!(e.undo.revision(), steps);
    }
}

#[test]
fn review_mode_records_every_way_of_it() {
    let source = noted_file();
    for these in [These::This, These::Footnotes, These::Endnotes, These::All] {
        check(&source, &|e| {
            caret_at(e, &bpos_top(0, 6));
            convert(e, these);
        });
    }
}

/// The caret goes along with the text it is in, in front of a mark that came
/// and behind it, also while the note is open.
#[test]
fn a_recorded_mark_moves_the_caret_behind_it() {
    let mut e = open(&noted_file());
    track(&mut e, true);
    for (caret, now) in [(3, 3), (6, 9), (8, 11)] {
        caret_at(&mut e, &bpos_top(0, caret));
        let (start, _) = convert(&mut e, These::All);
        assert_eq!(start, bpos_top(0, now), "from {caret}");
        ok(&mut e, Command::Undo);
    }
}

#[test]
fn a_reference_in_locked_content_stays() {
    let lock = |content: &str| {
        format!(
            "<w:sdt><w:sdtPr><w:id w:val=\"7\"/><w:lock w:val=\"contentLocked\"/></w:sdtPr>\
             <w:sdtContent>{content}</w:sdtContent></w:sdt>"
        )
    };
    let locked = format!("<w:r><w:t>one</w:t></w:r>{}", note_reference("footnote", 1));
    let body = format!(
        "<w:p>{}<w:r><w:t xml:space=\"preserve\"> two</w:t></w:r>{}</w:p>{A4}",
        lock(&locked),
        note_reference("footnote", 2)
    );
    let feet = note_separators("footnote", "")
        + &note_xml("footnote", 1, "", "a")
        + &note_xml("footnote", 2, "", "b");
    let source = notes_docx(&body, &feet, &note_separators("endnote", ""), "", "");
    let mut e = open(&source);
    caret_at(&mut e, &bpos_top(0, 6));
    let steps = e.undo.revision();
    let evt = apply(&mut e, Command::ConvertNotes { notes: These::This });
    let refused = matches!(
        evt,
        Event::Error {
            kind: Some(ErrorKind::ControlContentLocked),
            ..
        }
    );
    assert!(refused, "{evt:?}");
    assert_eq!(e.undo.revision(), steps);
    convert(&mut e, These::Footnotes);
    assert_eq!(notes(&e), said(&[(Footnote, "a"), (Endnote, "b")]));
}

/// A session that was interrupted goes on with the same notes, and saves the
/// same file.
#[test]
fn a_restored_session_knows_the_converted_notes() {
    let mut e = open(&noted_file());
    convert(&mut e, These::All);
    let snapshot = Command::Snapshot {
        seq: None,
        detach_package: None,
        known_package_hash: None,
        detach_parts: None,
    };
    let Event::Snapshot { bytes, .. } = apply(&mut e, snapshot) else {
        panic!("no snapshot");
    };
    let mut again = engine_with(DocumentTree::from_text(""));
    let recover = Command::Recover {
        snapshot: bytes,
        log_tail: vec![Command::ConvertNotes {
            notes: These::Footnotes,
        }],
        renderer_downgrade: None,
        package: None,
    };
    assert!(matches!(
        apply(&mut again, recover),
        Event::Recovered { .. }
    ));
    ok(
        &mut e,
        Command::ConvertNotes {
            notes: These::Footnotes,
        },
    );
    assert_eq!(
        notes(&again),
        said(&[(Endnote, "footnote"), (Endnote, "endnote")])
    );
    let (live, restored) = (parts(&save(&mut e)), parts(&save(&mut again)));
    assert_same_package(&live, &restored, "restored");
}

/// Issue #1332 — notes that come to the foot of the pages push the line one
/// works at behind the pages laid out so far.
#[test]
fn the_line_one_works_at_is_found_again() {
    let mut doc = DocumentTree::from_text(&"a line of text\n".repeat(400));
    for block in 0..400 {
        let path = engine::BlockPath::top(block);
        let (next, id) = doc.insert_note_at(engine::LogicalPos { path, offset: 14 }, Endnote);
        doc = next;
        let words = engine::Paragraph {
            text: "words at the end of the document ".repeat(6),
            ..Default::default()
        };
        let note = doc.endnote_stories.get_mut(&(id as i32)).expect("the note");
        note.body = vec![engine::Block::Paragraph(words)];
    }
    let mut e = engine_with(doc);
    e.lazy_layout.min_target_y = INITIAL_COLD_OPEN_BUDGET_PT;
    let caret = bpos_top(120, 3);
    caret_at(&mut e, &caret);
    e.lazy_nav_reach_pos(&caret).expect("laid out to the caret");
    let notes = These::Endnotes;
    let Event::SelectionChanged { caret: told, .. } = ok(&mut e, Command::ConvertNotes { notes })
    else {
        panic!("no selection");
    };
    let geom = e.document_geometry().expect("lines");
    let line = caret_line(&geom, &caret, LineHint::Following).expect("its page is laid out");
    let on_it = (line.y_top..line.y_top + line.height).contains(&told.y);
    assert!(on_it, "{} is not on the line at {}", told.y, line.y_top);
    let laid = e.layout_snapshot.borrow();
    assert!(!laid.as_ref().expect("a layout").info.is_full_layout);
}
