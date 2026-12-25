//! Issue #1195 — a triple-click selects a paragraph with its mark: Delete,
//! Backspace and Cut take both, what replaces the text leaves the mark.

use super::review_record_tests::{A4, assert_same_package, check, open, p, parts, save, track};
use super::story_tab_tests::apply;
use super::table_delete_command_tests::{at, grid};
use super::*;
use format_docx::test_fixtures as fx;

fn doc(body: &str) -> Vec<u8> {
    fx::settings_docx(body, A4, "", "")
}

/// A paragraph with its own look.
fn styled(ppr: &str, text: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

const CENTER: &str = "<w:jc w:val=\"center\"/>";

fn lines(e: &Engine) -> Vec<String> {
    let text = e.with_selection_doc(|d| d.to_plain_text());
    text.split('\n').map(str::to_string).collect()
}

/// Whole paragraphs, from the one at `from` to the one at `to`, as a
/// triple-click (or the drag behind one, either way) selects them.
fn paragraphs(e: &mut Engine, from: BridgeBlockPath, to: BridgeBlockPath) {
    let len = |path: &BridgeBlockPath| {
        let path = bridge_to_engine_path(path.clone());
        e.with_selection_doc(|d| d.paragraph_at_path(&path).map_or(0, |p| p.text.len()))
    };
    let end = BridgeLogicalPos {
        offset: len(&to) as u32,
        path: to,
    };
    let start = BridgeLogicalPos {
        path: from,
        offset: 0,
    };
    let evt = e.select_unit_range(start, end, SelectionUnit::Paragraph);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

fn blocks(e: &mut Engine, from: u32, to: u32) {
    paragraphs(e, bpos_top(from, 0).path, bpos_top(to, 0).path);
}

fn delete(e: &mut Engine, forward: bool) {
    let by_word = false;
    let evt = apply(e, Command::DeleteAtCaret { forward, by_word });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn ok(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn stands(e: &Engine) -> BridgeLogicalPos {
    let sel = e.selection.clone().expect("a caret");
    assert_eq!(sel.anchor, sel.caret, "nothing is selected");
    sel.caret
}

fn three() -> Vec<u8> {
    doc(&[
        p("First"),
        styled(CENTER, "Second"),
        p("Third"),
        p("Fourth"),
    ]
    .concat())
}

#[test]
fn a_paragraph_goes_with_its_mark_and_comes_back_selected() {
    for forward in [true, false] {
        let mut e = open(&three());
        let before = parts(&save(&mut e));
        blocks(&mut e, 1, 1);
        let selected = e.selection.clone();
        for _ in 0..2 {
            delete(&mut e, forward);
            assert_eq!(lines(&e), ["First", "Third", "Fourth"]);
            assert_eq!(stands(&e), bpos_top(1, 0));
            let next = e.undo.current().nth_paragraph(1).expect("a paragraph");
            assert_ne!(
                next.props.alignment,
                Some(EngineAlignment::Center),
                "its own"
            );
            /* One step; the selection is back, and Delete does it again. */
            ok(&mut e, Command::Undo);
            assert_eq!(lines(&e), ["First", "Second", "Third", "Fourth"]);
            assert_eq!(e.selection, selected);
        }
        assert!(!e.undo.can_undo());
        assert_same_package(&before, &parts(&save(&mut e)), "undone");
        ok(&mut e, Command::Redo);
        assert_eq!(lines(&e), ["First", "Third", "Fourth"]);
        assert_eq!(stands(&e), bpos_top(1, 0));

        /* Several, and the first. */
        blocks(&mut e, 0, 1);
        delete(&mut e, forward);
        assert_eq!(lines(&e), ["Fourth"]);
        assert_eq!(stands(&e), bpos_top(0, 0));
        /* The last one has nothing to go into. */
        blocks(&mut e, 0, 0);
        delete(&mut e, forward);
        assert_eq!(lines(&e), [""]);
        assert_eq!(stands(&e), bpos_top(0, 0));
    }
}

/// The last paragraph of several stays as an empty line (Google Docs).
#[test]
fn the_last_paragraph_leaves_its_line() {
    let mut e = open(&three());
    blocks(&mut e, 3, 3);
    delete(&mut e, true);
    assert_eq!(lines(&e), ["First", "Second", "Third", ""]);
    ok(&mut e, Command::Undo);
    blocks(&mut e, 2, 3);
    delete(&mut e, false);
    assert_eq!(lines(&e), ["First", "Second", ""]);
}

#[test]
fn what_replaces_the_text_keeps_the_mark() {
    let text = || "New".to_string();
    let edits = [
        Command::InsertText {
            at: None,
            text: text(),
        },
        Command::PastePlain { text: text() },
        Command::PasteHtml {
            html: "<p>New</p>".into(),
            media: Vec::new(),
        },
    ];
    for edit in edits {
        let mut e = open(&three());
        blocks(&mut e, 1, 1);
        ok(&mut e, edit.clone());
        assert_eq!(lines(&e), ["First", "New", "Third", "Fourth"], "{edit:?}");
    }
    let mut e = open(&three());
    blocks(&mut e, 1, 1);
    ok(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(lines(&e), ["First", "", "", "Third", "Fourth"]);
}

/// All of its text by the keys (Home, Shift+End) is text: Google Docs leaves
/// the line, and so do we, also where the selection is noted to reach the
/// mark. Select All empties the document as before.
#[test]
fn text_selected_by_the_keys_leaves_its_line() {
    for noted in [false, true] {
        let mut e = open(&three());
        let (start, end) = (bpos_top(1, 0), bpos_top(1, 6));
        e.store_selection(start, end, None);
        if noted {
            e.note_selection_includes_its_mark();
        }
        delete(&mut e, true);
        assert_eq!(lines(&e), ["First", "", "Third", "Fourth"]);
    }
    let mut e = open(&three());
    ok(&mut e, Command::SelectAll);
    delete(&mut e, true);
    assert_eq!(lines(&e), [""]);
}

#[test]
fn it_is_the_same_in_a_cell_and_in_every_story() {
    /* A cell with two paragraphs: the first goes whole, the last stays. */
    let two = format!("{}{}", p("upper"), p("lower"));
    let table = grid(2, 2).replacen(&p("r0c0"), &two, 1);
    let mut e = open(&doc(&format!("{}{table}{}", p("before"), p("behind"))));
    let cell = |block: u32| {
        let mut path = at(0, 0, 0).path;
        *path.steps.last_mut().expect("a step") = BridgePathStep::Block { idx: block };
        path
    };
    paragraphs(&mut e, cell(0), cell(0));
    delete(&mut e, false);
    assert_eq!(lines(&e)[1], "lower\tr0c1");
    paragraphs(&mut e, cell(0), cell(0));
    delete(&mut e, true);
    assert_eq!(lines(&e)[1], "\tr0c1");
    assert_eq!(lines(&e).last().map(String::as_str), Some("behind"));

    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    let stories = [
        band(bridge::HeaderFooterArea::Header),
        band(bridge::HeaderFooterArea::Footer),
        Command::InsertFootnote { at: None },
        Command::InsertTextBox {
            at: None,
            width_emu: 3_600_000,
            height_emu: 1_800_000,
        },
    ];
    for story in stories {
        let mut e = super::tests::test_engine_with_doc(DocumentTree::from_text("body"));
        e.selection = Some(SelectionState {
            anchor: bpos_top(0, 0),
            caret: bpos_top(0, 0),
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
        ok(&mut e, story.clone());
        assert!(e.story_active(), "{story:?}");
        for (i, text) in ["one", "two", "three"].into_iter().enumerate() {
            if i > 0 {
                ok(&mut e, Command::SplitParagraph { at: None });
            }
            let text = text.to_string();
            ok(&mut e, Command::InsertText { at: None, text });
        }
        let first = lines(&e)[0].clone();
        blocks(&mut e, 1, 1);
        delete(&mut e, true);
        assert_eq!(lines(&e), [first.as_str(), "three"], "{story:?}");
        ok(&mut e, Command::Undo);
        assert!(e.story_active(), "{story:?}");
        assert_eq!(lines(&e), [first.as_str(), "two", "three"], "{story:?}");
    }
}

/// A mark that ends a section, or the control around it, stays with what hangs
/// on it; one in front of a control does not take its first paragraph along.
#[test]
fn a_mark_that_something_hangs_on_stays() {
    let section = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>";
    let body = [p("First"), styled(section, "Second"), p("Third")].concat();
    let mut e = open(&doc(&body));
    let sections = e.undo.current().section_props().count();
    blocks(&mut e, 1, 1);
    delete(&mut e, true);
    assert_eq!(lines(&e), ["First", "", "Third"]);
    assert_eq!(e.undo.current().section_props().count(), sections);

    let control = |inside: &str| {
        format!(
            "<w:sdt><w:sdtPr><w:id w:val=\"7\"/></w:sdtPr>\
             <w:sdtContent>{inside}</w:sdtContent></w:sdt>"
        )
    };
    let body = [p("First"), control(&p("Second")), p("Third")].concat();
    let mut e = open(&doc(&body));
    blocks(&mut e, 0, 0);
    delete(&mut e, true);
    assert_eq!(lines(&e), ["Second", "Third"]);
    let xml = parts(&save(&mut e))["word/document.xml"].clone();
    let inside = xml.split("<w:sdtContent>").nth(1).expect("the control");
    let inside = inside.split("</w:sdtContent>").next().expect("its end");
    assert!(
        inside.contains("Second") && !inside.contains("Third"),
        "{xml}"
    );

    /* Two paragraphs in it: the first goes, the control stays around the
    other one. */
    let body = [
        p("First"),
        control(&[p("in"), p("it")].concat()),
        p("Third"),
    ]
    .concat();
    let mut e = open(&doc(&body));
    blocks(&mut e, 1, 1);
    delete(&mut e, true);
    assert_eq!(lines(&e), ["First", "it", "Third"]);
    blocks(&mut e, 1, 1);
    delete(&mut e, true);
    assert_eq!(lines(&e).len(), 3, "its last one stays: {:?}", lines(&e));
    assert_eq!(lines(&e)[2], "Third");
}

/// Right above a table: as Delete in the empty paragraph there (issue #756).
#[test]
fn a_paragraph_above_a_table_goes_too() {
    let body = [p("First"), p("above"), grid(2, 2), p("behind")].concat();
    for forward in [true, false] {
        let mut e = open(&doc(&body));
        blocks(&mut e, 1, 1);
        delete(&mut e, forward);
        assert_eq!(lines(&e)[..2], ["First", "r0c0\tr0c1"]);
        assert_eq!(stands(&e), bpos_top(0, 5), "the end of the text above");
        ok(&mut e, Command::Undo);
        assert_eq!(lines(&e)[1], "above");

        blocks(&mut e, 0, 1);
        delete(&mut e, forward);
        assert_eq!(lines(&e)[0], "r0c0\tr0c1");
        let mut first = at(0, 0, 0);
        first.path.steps[0] = BridgePathStep::Block { idx: 0 };
        assert_eq!(stands(&e), first, "the table starts the document");
    }
}

#[test]
fn it_is_recorded_and_rejected_whole() {
    let table = [p("First"), p("above"), grid(2, 2), p("behind")].concat();
    for (source, from, to) in [
        (three(), 1, 1),
        (three(), 0, 2),
        (doc(&table), 1, 1),
        (doc(&table), 0, 1),
    ] {
        for forward in [true, false] {
            check(&source, &|e| {
                blocks(e, from, to);
                delete(e, forward);
            });
        }
    }
    /* What the reviewer typed goes at once, with its mark. */
    let mut e = open(&three());
    let before = parts(&save(&mut e));
    track(&mut e, true);
    e.store_selection(bpos_top(1, 0), bpos_top(1, 0), None);
    let text = "mine".to_string();
    ok(&mut e, Command::InsertText { at: None, text });
    ok(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(lines(&e), ["First", "mine", "Second", "Third", "Fourth"]);
    blocks(&mut e, 1, 1);
    delete(&mut e, true);
    assert_eq!(lines(&e), ["First", "Second", "Third", "Fourth"]);
    track(&mut e, false);
    assert_same_package(&before, &parts(&save(&mut e)), "nothing is left");
}

/// `(html, cut_html)` of the copy.
fn copied(e: &mut Engine) -> (String, Option<String>) {
    let evt = apply(e, Command::GetSelectionAsClipboard { include_docx: None });
    let Event::ClipboardPayload { html, cut_html, .. } = evt else {
        panic!("{evt:?}");
    };
    (html, cut_html)
}

#[test]
fn a_cut_paragraph_is_pasted_as_a_paragraph() {
    let mut e = open(&three());
    let before = parts(&save(&mut e));
    blocks(&mut e, 1, 1);
    let (html, cut) = copied(&mut e);
    let cut = cut.expect("the cut takes the mark");
    assert!(
        !engine::html::ends_with_its_mark(&html),
        "a copy is its text"
    );
    delete(&mut e, false);
    /* Back where it was: the document it was. */
    let html = cut;
    let paste = || Command::PasteHtml {
        html: html.clone(),
        media: Vec::new(),
    };
    ok(&mut e, paste());
    assert_eq!(lines(&e), ["First", "Second", "Third", "Fourth"]);
    assert_eq!(stands(&e), bpos_top(2, 0));
    let look = |e: &Engine, i: u32| {
        let p = e.undo.current().nth_paragraph(i).expect("a paragraph");
        p.props.alignment
    };
    assert_eq!(look(&e, 1), Some(EngineAlignment::Center));
    assert_ne!(look(&e, 2), Some(EngineAlignment::Center));
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert_same_package(&before, &parts(&save(&mut e)), "taken back");

    /* Over another whole paragraph: that one's mark ends it. */
    ok(&mut e, Command::Redo);
    blocks(&mut e, 1, 1);
    ok(&mut e, paste());
    assert_eq!(lines(&e), ["First", "Second", "Fourth"]);

    /* Neither the text of a line nor the last paragraph takes a mark. */
    let mut e = open(&three());
    e.store_selection(bpos_top(1, 0), bpos_top(1, 6), None);
    assert_eq!(copied(&mut e).1, None);
    blocks(&mut e, 3, 3);
    assert_eq!(copied(&mut e).1, None);
}

/// What the journal keeps of the click is enough for the replay to delete
/// the same, and so is a snapshot taken between the two.
#[test]
fn a_recovered_session_deletes_the_same() {
    let mut live = open(&three());
    blocks(&mut live, 1, 1);
    let bytes = live.snapshot_bytes().expect("a snapshot");
    delete(&mut live, true);
    let mut again = open(&three());
    again.restore_from_bytes(&bytes).expect("restored");
    delete(&mut again, true);
    assert_eq!(lines(&again), lines(&live));
    ok(&mut again, Command::Undo);
    let bytes = again.snapshot_bytes().expect("a snapshot");
    let mut third = open(&three());
    third.restore_from_bytes(&bytes).expect("restored");
    delete(&mut third, true);
    assert_eq!(lines(&third), lines(&live));
}
