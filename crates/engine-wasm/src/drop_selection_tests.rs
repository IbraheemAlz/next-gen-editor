//! Issue #1239 — selected text dragged to another place: what is moved and
//! what copied, one undo step, every story, review mode, and what refuses.
//! The place is given as the journal gives it; that a point on the page finds
//! it is told in a browser (`ts/e2e/drag-text.spec.ts`).

use crate::review_record_tests::{A4, check, open, p, save, track};
use crate::review_table_tests::grid;
use crate::story_tab_tests::{apply, engine_with};
use crate::*;
use bridge::{ErrorKind, HeaderFooterArea};
use format_docx::test_fixtures as fixtures;

fn cell(table: u32, row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    let block = |idx| BridgePathStep::Block { idx };
    let steps = vec![block(table), BridgePathStep::Cell { row, col }, block(0)];
    let path = BridgeBlockPath { steps };
    BridgeLogicalPos { path, offset }
}

fn drop_at(to: BridgeLogicalPos, copy: bool) -> Command {
    Command::DropSelection {
        page: 0,
        at: BridgePoint { x: 0.0, y: 0.0 },
        copy,
        to: Some(to),
    }
}

#[track_caller]
fn run(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn select(e: &mut Engine, start: BridgeLogicalPos, caret: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start,
        end: caret.clone(),
    };
    run(e, Command::SetSelection { range, caret });
}

fn words(p: &engine::Block) -> String {
    match p {
        engine::Block::Paragraph(p) => p.text.clone(),
        engine::Block::Table(t) => {
            let row = |r: &engine::TableRow| {
                let texts = r.cells.iter().flat_map(|c| &c.blocks).map(words);
                texts.collect::<Vec<_>>().join(" ")
            };
            let rows = t.rows.iter().map(row).collect::<Vec<_>>();
            format!("[{}]", rows.join(", "))
        }
    }
}

/// What the document, or the open story, reads.
fn read(e: &Engine) -> String {
    e.with_selection_doc(|d| d.blocks.iter().map(words).collect::<Vec<_>>().join("|"))
}

fn selected(e: &mut Engine) -> String {
    let evt = apply(
        e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        },
    );
    let Event::ClipboardPayload { plain, .. } = evt else {
        panic!("{evt:?}");
    };
    plain
}

fn ends(e: &Engine) -> (BridgeLogicalPos, BridgeLogicalPos) {
    let sel = e.selection.as_ref().expect("a selection");
    (sel.anchor.clone(), sel.caret.clone())
}

fn lines(texts: &[&str]) -> Engine {
    let line = |text: &&str| {
        engine::Block::Paragraph(engine::Paragraph {
            text: (*text).to_owned(),
            ..Default::default()
        })
    };
    let mut doc = DocumentTree::new();
    doc.blocks = texts.iter().map(line).collect();
    engine_with(doc)
}

fn two_lines() -> Engine {
    lines(&["one two three four", "five six seven"])
}

/// One step takes it all back, the selection with it, and one brings it again.
#[track_caller]
fn one_step(e: &mut Engine, before: &str, was: (BridgeLogicalPos, BridgeLogicalPos)) {
    let (after, now) = (read(e), ends(e));
    run(e, Command::Undo);
    assert_eq!((read(e).as_str(), ends(e)), (before, was));
    run(e, Command::Redo);
    assert_eq!((read(e), ends(e)), (after, now));
}

#[test]
fn a_word_goes_forward_and_backward_in_its_line() {
    let mut e = two_lines();
    let was = (bpos_top(0, 4), bpos_top(0, 8));
    select(&mut e, was.0.clone(), was.1.clone());
    run(&mut e, drop_at(bpos_top(0, 14), false));
    assert_eq!(read(&e), "one three two four|five six seven");
    assert_eq!(selected(&mut e), "two ");
    assert_eq!(ends(&e), (bpos_top(0, 10), bpos_top(0, 14)));
    one_step(&mut e, "one two three four|five six seven", was);
    run(&mut e, drop_at(bpos_top(0, 0), false));
    assert_eq!(read(&e), "two one three four|five six seven");
    assert_eq!(ends(&e), (bpos_top(0, 0), bpos_top(0, 4)));
}

#[test]
fn a_word_goes_into_another_paragraph_with_its_look() {
    let mut e = two_lines();
    select(&mut e, bpos_top(0, 4), bpos_top(0, 8));
    run(
        &mut e,
        Command::ToggleFormatting {
            attr: bridge::FormattingToggle::Bold,
            underline_style: None,
        },
    );
    let was = ends(&e);
    run(&mut e, drop_at(bpos_top(1, 9), false));
    assert_eq!(read(&e), "one three four|five six two seven");
    assert_eq!(selected(&mut e), "two ");
    let bold = |e: &Engine, at: u32| {
        let doc = e.undo.current();
        let p = doc.nth_paragraph(1).expect("the line");
        let run = p.spans.iter().find(|r| r.start <= at && at < r.end);
        run.is_some_and(|r| r.style.bold == Some(true))
    };
    assert_eq!(
        [bold(&e, 5), bold(&e, 9), bold(&e, 14)],
        [false, true, false]
    );
    one_step(&mut e, "one two three four|five six seven", was);
}

#[test]
fn with_ctrl_it_stays_there_too() {
    let mut e = two_lines();
    let was = (bpos_top(0, 4), bpos_top(0, 8));
    select(&mut e, was.0.clone(), was.1.clone());
    run(&mut e, drop_at(bpos_top(1, 0), true));
    assert_eq!(read(&e), "one two three four|two five six seven");
    assert_eq!(ends(&e), (bpos_top(1, 0), bpos_top(1, 4)));
    one_step(&mut e, "one two three four|five six seven", was);
}

/// From the middle of one paragraph to the middle of the next one, behind both.
#[test]
fn text_over_a_paragraph_end_goes_with_the_end() {
    let mut e = lines(&["alpha beta", "gamma delta", "last one"]);
    let was = (bpos_top(0, 6), bpos_top(1, 6));
    select(&mut e, was.0.clone(), was.1.clone());
    run(&mut e, drop_at(bpos_top(2, 5), false));
    assert_eq!(read(&e), "alpha delta|last beta|gamma one");
    assert_eq!(ends(&e), (bpos_top(1, 5), bpos_top(2, 6)));
    one_step(&mut e, "alpha beta|gamma delta|last one", was);
}

/// A paragraph taken as such (a triple-click) stays one, and is one still.
#[test]
fn a_whole_paragraph_keeps_its_mark() {
    let mut e = lines(&["first", "second", "third"]);
    e.selection = Some(SelectionState {
        anchor: bpos_top(0, 0),
        caret: bpos_top(0, 5),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e.note_mark(true);
    run(&mut e, drop_at(bpos_top(2, 0), false));
    assert_eq!(read(&e), "second|first|third");
    assert_eq!(ends(&e), (bpos_top(1, 0), bpos_top(1, 5)));
    /* And back again: the selection holds the mark. */
    run(&mut e, drop_at(bpos_top(0, 0), false));
    assert_eq!(read(&e), "first|second|third");
    /* In front of the next one is where it is. */
    let step = e.undo.current_step();
    run(&mut e, drop_at(bpos_top(1, 0), false));
    assert_eq!(e.undo.current_step(), step);
    run(&mut e, Command::Undo);
    run(&mut e, Command::Undo);
    assert_eq!(read(&e), "first|second|third");
}

#[test]
fn nothing_happens_inside_the_selection_or_without_one() {
    let mut e = two_lines();
    let was = (bpos_top(0, 4), bpos_top(0, 8));
    select(&mut e, was.0.clone(), was.1.clone());
    let step = e.undo.current_step();
    let same = |e: &Engine| {
        assert_eq!(read(e), "one two three four|five six seven");
        assert_eq!(e.undo.current_step(), step);
    };
    for to in 4..=8 {
        run(&mut e, drop_at(bpos_top(0, to), false));
        same(&e);
    }
    for to in 5..=7 {
        run(&mut e, drop_at(bpos_top(0, to), true));
        same(&e);
    }
    assert_eq!(ends(&e), was);
    select(&mut e, bpos_top(1, 2), bpos_top(1, 2));
    run(&mut e, drop_at(bpos_top(0, 0), false));
    same(&e);
    /* A copy right behind it is a copy. */
    select(&mut e, was.0, was.1);
    run(&mut e, drop_at(bpos_top(0, 8), true));
    assert_eq!(read(&e), "one two two three four|five six seven");
}

#[test]
fn arabic_text_goes_whole() {
    let mut e = lines(&["ذهب الولد إلى المدرسة", "مساء الخير"]);
    let text = "ذهب الولد إلى المدرسة";
    let from = text.find("الولد").expect("the word") as u32;
    let to = text.find("إلى").expect("the next") as u32;
    select(&mut e, bpos_top(0, from), bpos_top(0, to));
    let was = ends(&e);
    let there = "مساء ".len() as u32;
    run(&mut e, drop_at(bpos_top(1, there), false));
    assert_eq!(read(&e), "ذهب إلى المدرسة|مساء الولد الخير");
    assert_eq!(selected(&mut e), "الولد ");
    one_step(&mut e, "ذهب الولد إلى المدرسة|مساء الخير", was);
}

fn with_a_table() -> Vec<u8> {
    fixtures::settings_docx(&(p("Before it.") + &grid() + &p("After it.")), A4, "", "")
}

#[test]
fn into_a_cell_and_out_of_it() {
    let mut e = open(&with_a_table());
    let before = read(&e);
    select(&mut e, bpos_top(0, 0), bpos_top(0, 7));
    let was = ends(&e);
    run(&mut e, drop_at(cell(1, 1, 1, 0), false));
    let inside = read(&e);
    assert!(inside.starts_with("it.|["), "{inside}");
    assert_eq!(selected(&mut e), "Before ");
    assert_eq!(ends(&e).0, cell(1, 1, 1, 0));
    one_step(&mut e, &before, was);
    run(&mut e, drop_at(bpos_top(2, 0), false));
    let out = read(&e);
    assert!(
        out.starts_with("it.|[") && out.ends_with("|Before After it."),
        "{out}"
    );
}

#[test]
fn a_header_keeps_it_in_the_header() {
    let mut e = open(&with_a_table());
    run(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    run(
        &mut e,
        Command::InsertText {
            at: None,
            text: "Report draft 2026".into(),
        },
    );
    select(&mut e, bpos_top(0, 7), bpos_top(0, 13));
    let was = ends(&e);
    run(&mut e, drop_at(bpos_top(0, 0), false));
    assert_eq!(read(&e), "draft Report 2026");
    one_step(&mut e, "Report draft 2026", was);
}

/// ... and so do a note and a text box. The body is not touched.
#[test]
fn notes_and_text_boxes_keep_it_too() {
    let body = |e: &Engine| {
        let doc = e.undo.current();
        doc.blocks.iter().map(words).collect::<Vec<_>>()
    };
    let at = Some(bpos_top(0, 6));
    let text_box = Command::InsertTextBox {
        at: at.clone(),
        width_emu: 1_828_800,
        height_emu: 914_400,
    };
    for enter in [
        Command::InsertFootnote { at: at.clone() },
        Command::InsertEndnote { at },
        text_box,
    ] {
        let mut e = open(&with_a_table());
        run(&mut e, enter);
        assert!(e.active_story.part().is_some());
        run(
            &mut e,
            Command::InsertText {
                at: None,
                text: "Report draft 2026".into(),
            },
        );
        let (before, around) = (read(&e), body(&e));
        let start = before.find("Report").expect("the text") as u32;
        select(&mut e, bpos_top(0, start + 7), bpos_top(0, start + 13));
        let was = ends(&e);
        run(&mut e, drop_at(bpos_top(0, start), false));
        assert_eq!(
            read(&e),
            before.replace("Report draft 2026", "draft Report 2026")
        );
        assert_eq!(selected(&mut e), "draft ");
        assert_eq!(body(&e), around);
        one_step(&mut e, &before, was);
    }
}

/// Reject All is the package before, byte for byte; Accept All is the document
/// a drag makes without review mode.
#[test]
fn review_mode_records_both_ends() {
    for (to, copy) in [
        (bpos_top(2, 6), false),
        (bpos_top(2, 6), true),
        (cell(1, 1, 1, 0), false),
        (bpos_top(0, 0), false),
    ] {
        check(&with_a_table(), &|e| {
            select(e, bpos_top(0, 7), bpos_top(0, 9));
            run(e, drop_at(to.clone(), copy));
        });
    }
}

const LOCKED: &str = "<w:sdt><w:sdtPr><w:id w:val=\"7\"/><w:lock w:val=\"contentLocked\"/>\
     </w:sdtPr><w:sdtContent><w:p><w:r><w:t>Fixed words</w:t></w:r></w:p></w:sdtContent></w:sdt>";

#[test]
fn a_locked_control_takes_nothing_and_gives_nothing() {
    let source = fixtures::settings_docx(&(p("Free words") + LOCKED + &p("End")), A4, "", "");
    let mut e = open(&source);
    let same = |e: &mut Engine, evt: Event| {
        let Event::Error { kind, .. } = &evt else {
            panic!("{evt:?}");
        };
        assert_eq!(*kind, Some(ErrorKind::ControlContentLocked), "{evt:?}");
        assert_eq!(read(e), "Free words|Fixed words|End");
        assert!(!e.undo.can_undo() && !e.undo.can_redo());
    };
    select(&mut e, bpos_top(0, 0), bpos_top(0, 5));
    for copy in [false, true] {
        let evt = apply(&mut e, drop_at(bpos_top(1, 3), copy));
        same(&mut e, evt);
        assert_eq!(ends(&e), (bpos_top(0, 0), bpos_top(0, 5)));
    }
    select(&mut e, bpos_top(1, 0), bpos_top(1, 6));
    let evt = apply(&mut e, drop_at(bpos_top(2, 0), false));
    same(&mut e, evt);
    /* A copy takes nothing away. */
    run(&mut e, drop_at(bpos_top(2, 0), true));
    assert_eq!(read(&e), "Free words|Fixed words|Fixed End");
}

/// A document that is only read is left alone, with the reason.
#[test]
fn a_protected_document_refuses() {
    let guard = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    let mut e = open(&fixtures::settings_docx(&p("Free words"), A4, guard, ""));
    select(&mut e, bpos_top(0, 0), bpos_top(0, 5));
    let evt = apply(&mut e, drop_at(bpos_top(0, 10), false));
    let kind = Some(ErrorKind::Protected);
    assert!(
        matches!(&evt, Event::Error { kind: k, .. } if *k == kind),
        "{evt:?}"
    );
    assert_eq!(read(&e), "Free words");
}

/// The journal says the place, so a replay without a page moves the same text.
#[test]
fn the_journal_says_where_it_went() {
    let mut e = open(&with_a_table());
    select(&mut e, bpos_top(0, 0), bpos_top(0, 7));
    let cmd = drop_at(bpos_top(2, 0), false);
    run(&mut e, cmd.clone());
    let entry = e.journal_entry_for(&cmd, true);
    let Command::DropSelection { to: Some(to), .. } = &entry else {
        panic!("{entry:?}");
    };
    assert_eq!(*to, bpos_top(2, 0));
    let mut again = open(&with_a_table());
    again.layout_cfg = None;
    select_quietly(&mut again, bpos_top(0, 0), bpos_top(0, 7));
    let _ = apply(&mut again, entry);
    assert_eq!((read(&again), ends(&again)), (read(&e), ends(&e)));
    assert_eq!(save(&mut again), save(&mut e));
    /* A drop that did nothing leaves its selection to the journal. */
    let (start, _) = ends(&e);
    let inside = drop_at(start, false);
    run(&mut e, inside.clone());
    let entry = e.journal_entry_for(&inside, true);
    assert!(
        matches!(entry, Command::RestoreSelection { .. }),
        "{entry:?}"
    );
}

/// A page number goes along as the file says it: the page shows its own, and
/// what is typed behind it stands at the same place behind a crash.
#[test]
fn a_page_number_goes_as_the_file_says_it() {
    use crate::caret_in_result::tests::with_field;
    let numbered = with_field("On page ", "PAGE", "777", " it is.");
    let source = fixtures::settings_docx(&(p("There: ") + &numbered), A4, "", "");
    let mut e = open(&source);
    select(&mut e, bpos_top(1, 0), bpos_top(1, 18));
    let cmd = drop_at(bpos_top(0, 7), false);
    run(&mut e, cmd.clone());
    assert_eq!(read(&e), "There: On page 777 it is.|");
    let entry = e.journal_entry_for(&cmd, true);
    let mut again = open(&source);
    again.layout_cfg = None;
    select_quietly(&mut again, bpos_top(1, 0), bpos_top(1, 18));
    let _ = apply(&mut again, entry);
    assert_eq!((read(&again), ends(&again)), (read(&e), ends(&e)));
}

fn select_quietly(e: &mut Engine, start: BridgeLogicalPos, caret: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start,
        end: caret.clone(),
    };
    let _ = apply(e, Command::SetSelection { range, caret });
}

/// With review mode on, a second drag of the text just moved takes it whole.
#[test]
fn what_was_moved_in_review_mode_is_moved_on() {
    let mut e = open(&with_a_table());
    track(&mut e, true);
    select(&mut e, bpos_top(0, 0), bpos_top(0, 7));
    run(&mut e, drop_at(bpos_top(2, 0), false));
    assert_eq!(selected(&mut e), "Before ");
    run(&mut e, drop_at(cell(1, 0, 0, 0), false));
    assert_eq!(selected(&mut e), "Before ");
    assert!(read(&e).ends_with("|After it."), "{}", read(&e));
}
