//! Issue #608 — who selects a whole paragraph has its mark, and a mark that
//! is selected alone takes formatting at once.
//!
//! Every selection is made by the command the shell sends for the gesture;
//! what it holds is read off what a font size does to the marks and to the
//! height of the lines.

use super::*;
use crate::picture_command_tests::with_object;
use crate::review_record_tests::{A4, check, done, open, p, save, track};
use crate::story_tab_tests::{apply, engine_with};
use bridge::{
    ClearFormattingScope, FormattingToggle, HeaderFooterArea, MarkupView, SelectionFormat,
};
use format_docx::test_fixtures as fixtures;

const SMALL: f32 = 8.0;

fn doc_of(body: &str) -> Vec<u8> {
    fixtures::settings_docx(body, A4, "", "")
}

/// The paragraphs `text`, a picture of one inch at `at` in the `block`-th.
fn with_picture(text: &[&str], block: u32, at: u32) -> DocumentTree {
    let png = engine::ImageBlob {
        content_type: "image/png".into(),
        data: format_pdf::test_images::png_rgba(2, 2, &[200; 16]).into(),
    };
    let place = EnginePos::new(EngineBlockPath::top(block), at);
    DocumentTree::from_paragraphs(text.iter().map(|t| t.to_string()))
        .insert_inline_image_at(place, png, 914_400, 914_400)
}

/// Three paragraphs of one line each.
fn three() -> Engine {
    open(&doc_of(&[p("alpha"), p("beta"), p("gamma")].concat()))
}

/// "one", a table of one cell ("cell"), "two".
fn around_a_table() -> Engine {
    let table = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
         <w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{}</w:tc></w:tr></w:tbl>",
        p("cell")
    );
    open(&doc_of(&[p("one"), table, p("two")].concat()))
}

fn cell_pos(offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row: 0, col: 0 },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

/// On line `line` of the paragraph at `at`: `by` line heights behind the end
/// of its text along the reading direction, in front of it when negative.
fn past_end(e: &Engine, at: &BridgeLogicalPos, line: usize, by: f32) -> BridgePoint {
    let geom = e.document_geometry().expect("geometry");
    let l = geom.iter().filter(|l| l.path == at.path).nth(line);
    let l = l.expect("the paragraph has that line");
    let stops = l.slots.iter().map(|s| s.x);
    let x = if l.rtl {
        stops.fold(l.start_x, f32::min) - by * l.height
    } else {
        stops.fold(l.start_x, f32::max) + by * l.height
    };
    BridgePoint {
        x,
        y: l.y_top + l.height / 2.0,
    }
}

/// On the first letter of the paragraph at `at`.
fn first_letter(e: &Engine, at: &BridgeLogicalPos) -> BridgePoint {
    let geom = e.document_geometry().expect("geometry");
    let l = geom.iter().find(|l| l.path == at.path).expect("its line");
    let x = slot_x_for_byte(l, 0);
    BridgePoint {
        x: if l.rtl { x - 1.0 } else { x + 1.0 },
        y: l.y_top + l.height / 2.0,
    }
}

/// The pointer goes down at `from` and is pulled over `stops`.
fn drag(e: &mut Engine, from: BridgePoint, stops: &[BridgePoint]) {
    done(apply(e, Command::PlaceCaretAtPoint { page: 0, at: from }));
    for at in stops {
        let at = *at;
        done(apply(e, Command::ExtendSelectionToPoint { page: 0, at }));
    }
}

fn press(e: &mut Engine, direction: MoveDirection, extend: bool) {
    done(apply(e, Command::MoveCaret { direction, extend }));
}

fn caret_at(e: &mut Engine, at: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    done(apply(e, Command::SetSelection { range, caret: at }));
}

fn sized(font_size: f32) -> Command {
    Command::ApplyFormatting {
        range: None,
        attrs: TextAttrsPatch {
            font_size: Some(font_size),
            ..Default::default()
        },
    }
}

fn mark_size(e: &Engine, at: &BridgeLogicalPos) -> Option<f32> {
    let doc = e.selection_doc();
    let para = doc.paragraph_at_path(&bridge_to_engine_path(at.path.clone()));
    para.expect("paragraph").mark_style.as_deref()?.font_size
}

/// The marks of the top-level paragraphs that take the size 8 now.
fn marks_reached(e: &mut Engine) -> Vec<bool> {
    done(apply(e, sized(SMALL)));
    let doc = e.selection_doc();
    (0..doc.blocks.len() as u32)
        .filter(|&i| doc.nth_paragraph(i).is_some())
        .map(|i| mark_size(e, &bpos_top(i, 0)) == Some(SMALL))
        .collect()
}

fn line_height(e: &Engine, at: &BridgeLogicalPos) -> f32 {
    let geom = e.document_geometry().expect("geometry");
    let line = geom.iter().find(|l| l.path == at.path);
    line.expect("its line").height
}

/// A drag from the first letter to behind the end of the text takes the mark;
/// one that stops at the last letter does not. The line is as high as its text
/// either way: beside text the mark has no height (issue #1232).
#[test]
fn a_drag_past_the_end_of_a_paragraph_takes_its_mark() {
    let mut e = three();
    let at = bpos_top(1, 0);
    let before = line_height(&e, &at);
    let (from, to) = (first_letter(&e, &at), past_end(&e, &at, 0, 0.3));
    drag(&mut e, from, &[to]);
    let sel = e.selection.clone().expect("selection");
    assert_eq!((sel.anchor, sel.caret), (at.clone(), bpos_top(1, 4)));
    assert_eq!(marks_reached(&mut e), [false, true, false]);
    assert!(line_height(&e, &at) < before * 0.8);

    let mut e = three();
    let (from, to) = (first_letter(&e, &at), past_end(&e, &at, 0, 0.1));
    drag(&mut e, from, &[to]);
    assert_eq!(e.selection.clone().expect("selection").caret.offset, 4);
    assert_eq!(marks_reached(&mut e), [false; 3]);
    assert!(line_height(&e, &at) < before * 0.8);
}

/// The mark is selected as long as the pointer is on it.
#[test]
fn the_pointer_that_comes_back_leaves_the_mark() {
    for (stops, taken) in [(&[0.5, -1.0][..], false), (&[0.5, 0.0], false)]
        .into_iter()
        .chain([(&[0.5, -1.0, 3.0][..], true)])
    {
        let mut e = three();
        let at = bpos_top(1, 0);
        let from = first_letter(&e, &at);
        let stops: Vec<_> = stops.iter().map(|by| past_end(&e, &at, 0, *by)).collect();
        drag(&mut e, from, &stops);
        assert_eq!(marks_reached(&mut e), [false, taken, false], "{stops:?}");
    }
}

/// Only a paragraph that is selected from its first letter on gives its mark,
/// and only to a drag towards it.
#[test]
fn part_of_a_paragraph_leaves_its_mark() {
    let mut e = three();
    let at = bpos_top(1, 0);
    let (inside, past) = (past_end(&e, &at, 0, -0.8), past_end(&e, &at, 0, 2.0));
    drag(&mut e, inside, &[past]);
    let sel = e.selection.clone().expect("selection");
    assert!(sel.anchor.offset > 0 && sel.caret.offset == 4, "{sel:?}");
    assert_eq!(marks_reached(&mut e), [false; 3]);

    let mut e = three();
    let start = first_letter(&e, &at);
    drag(&mut e, past, &[start]);
    let sel = e.selection.clone().expect("selection");
    assert_eq!((sel.anchor.offset, sel.caret.offset), (4, 0));
    assert_eq!(marks_reached(&mut e), [false; 3]);
}

/// What nobody sees at either end is neither text left out in front nor text
/// not reached yet: hidden words, the place of a floating picture (#987).
#[test]
fn hidden_text_and_a_floating_picture_at_the_ends_do_not_count() {
    let hidden = "<w:r><w:rPr><w:vanish/></w:rPr><w:t>hidden</w:t></w:r>";
    let word = "<w:r><w:t>beta</w:t></w:r>";
    let page = |runs: &str| {
        let middle = format!("<w:p>{runs}</w:p>");
        open(&doc_of(&[p("alpha"), middle, p("gamma")].concat()))
    };
    let floating = |at: u32| {
        let doc = with_picture(&["alpha", "beta", "gamma"], 1, at);
        engine_with(with_object(&doc, 1, |io| io.anchor = Some(Box::default())))
    };
    let at = bpos_top(1, 0);
    for (name, mut e) in [
        ("hidden in front", page(&[hidden, word].concat())),
        ("hidden behind", page(&[word, hidden].concat())),
        ("a picture in front", floating(0)),
        ("a picture behind", floating(4)),
    ] {
        let (from, to) = (first_letter(&e, &at), past_end(&e, &at, 0, 0.5));
        drag(&mut e, from, &[to]);
        assert_eq!(marks_reached(&mut e), [false, true, false], "{name}: drag");

        done(apply(&mut e, Command::Undo));
        caret_at(&mut e, at.clone());
        press(&mut e, MoveDirection::LineEnd, true);
        assert_eq!(marks_reached(&mut e), [false, true, false], "{name}: key");
    }
}

/// Over several paragraphs the last one is whole, wherever the first one is
/// entered; every mark in between is crossed as before.
#[test]
fn a_drag_over_several_paragraphs_takes_the_last_mark_too() {
    for (by, last) in [(0.5, true), (0.0, false)] {
        let mut e = three();
        let from = past_end(&e, &bpos_top(0, 0), 0, -0.8);
        let to = past_end(&e, &bpos_top(2, 0), 0, by);
        drag(&mut e, from, &[to]);
        assert_eq!(marks_reached(&mut e), [true, true, last]);
    }
}

/// Right to left the text ends at the left.
#[test]
fn a_right_to_left_paragraph_ends_at_the_left() {
    let source = doc_of(
        "<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:t>alpha beta</w:t></w:r></w:p>\
         <w:p><w:pPr><w:bidi/></w:pPr></w:p>",
    );
    let at = bpos_top(0, 0);
    for (by, taken) in [(0.5, true), (0.1, false)] {
        let mut e = open(&source);
        let to = past_end(&e, &at, 0, by);
        caret_at(&mut e, at.clone());
        done(apply(
            &mut e,
            Command::ExtendSelectionToPoint { page: 0, at: to },
        ));
        assert_eq!(e.selection.clone().expect("selection").caret.offset, 10);
        assert_eq!(marks_reached(&mut e), [taken, false]);
    }
}

/// The end of a line that wraps is not the end of its paragraph.
#[test]
fn a_wrapped_line_is_no_whole_paragraph() {
    let words = "several words that fill more than one line of the page ".repeat(3);
    let source = doc_of(&[p(words.trim_end()), p("next")].concat());
    let at = bpos_top(0, 0);
    for (line, taken) in [(0, false), (1, true)] {
        let mut e = open(&source);
        let to = past_end(&e, &at, line, 1.0);
        let from = first_letter(&e, &at);
        drag(&mut e, from, &[to]);
        assert_eq!(marks_reached(&mut e), [taken, false], "line {line}");

        let mut e = open(&source);
        for _ in 0..line {
            press(&mut e, MoveDirection::Down, true);
        }
        press(&mut e, MoveDirection::LineEnd, true);
        assert_eq!(marks_reached(&mut e), [taken, false], "Shift+End, {line}");
    }
}

/// A drag inside a cell takes the mark like anywhere else. One that comes
/// from outside the table holds whole rows, and Delete still empties them
/// instead of taking them away.
#[test]
fn a_cell_gives_its_mark_to_a_drag_of_its_own() {
    let mut e = around_a_table();
    let (from, to) = (
        first_letter(&e, &cell_pos(0)),
        past_end(&e, &cell_pos(0), 0, 1.0),
    );
    drag(&mut e, from, &[to]);
    done(apply(&mut e, sized(SMALL)));
    assert_eq!(mark_size(&e, &cell_pos(0)), Some(SMALL));

    let mut e = around_a_table();
    let from = first_letter(&e, &bpos_top(0, 0));
    drag(&mut e, from, &[to]);
    assert_eq!(e.mark_selection, None);
    let forward = true;
    let by_word = false;
    done(apply(&mut e, Command::DeleteAtCaret { forward, by_word }));
    let left = e.undo.current();
    assert!(left.blocks.iter().any(|b| b.as_table().is_some()));
    assert_eq!(left.to_plain_text().trim(), "two", "the row is emptied");
}

/// Measured in Word for the web: Home, Shift+End over a paragraph of one line
/// takes the mark along. So does Ctrl+Shift+End, and what it selects from the
/// start of the document is what Select All selects.
#[test]
fn the_end_keys_take_the_mark() {
    use MoveDirection as D;
    let end = bpos_top(1, 4);
    let cases: [(&str, BridgeLogicalPos, D, [bool; 3]); 6] = [
        (
            "Shift+End",
            bpos_top(1, 0),
            D::LineEnd,
            [false, true, false],
        ),
        ("from inside", bpos_top(1, 1), D::LineEnd, [false; 3]),
        ("Ctrl+Shift+End", bpos_top(0, 0), D::DocEnd, [true; 3]),
        ("Shift+Home", end.clone(), D::LineHome, [false; 3]),
        ("from the end", end, D::LineEnd, [false; 3]),
        ("a letter at a time", bpos_top(2, 4), D::Right, [false; 3]),
    ];
    for (what, from, key, taken) in cases {
        let mut e = three();
        caret_at(&mut e, from);
        press(&mut e, key, true);
        assert_eq!(marks_reached(&mut e), taken, "{what}");
    }

    let mut e = three();
    press(&mut e, D::DocEnd, true);
    let by_keys = (e.selection.clone(), e.mark_selection.clone());
    done(apply(&mut e, Command::SelectAll));
    assert_eq!(by_keys, (e.selection.clone(), e.mark_selection.clone()));
}

/// The four ways to select an empty paragraph's mark alone, each in a
/// document that has nothing else on that line.
fn lone_marks() -> Vec<(&'static str, Engine, BridgeLogicalPos)> {
    let mut all = Vec::new();

    let mut e = open(&doc_of("<w:p/>"));
    done(apply(&mut e, Command::SelectAll));
    all.push(("Select All", e, bpos_top(0, 0)));

    let empty = bpos_top(1, 0);
    let mut e = open(&doc_of(&[&p("one"), "<w:p/>", &p("two")].concat()));
    let at = past_end(&e, &empty, 0, 0.0);
    done(apply(&mut e, Command::SelectParagraphAt { at }));
    all.push(("triple-click", e, empty));

    let cell = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid>\
                <w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>";
    let mut e = open(&doc_of(&[&p("one"), cell, &p("two")].concat()));
    let at = past_end(&e, &cell_pos(0), 0, 0.0);
    done(apply(&mut e, Command::SelectCellAt { at }));
    all.push(("a cell", e, cell_pos(0)));

    let mut e = three();
    let (page, area, slot) = (0, HeaderFooterArea::Header, None);
    done(apply(
        &mut e,
        Command::EnterHeaderFooter { page, area, slot },
    ));
    done(apply(&mut e, Command::SelectAll));
    all.push(("a header", e, bpos_top(0, 0)));
    all
}

/// A size chosen for a mark that is selected alone is there at once: the
/// empty line has the height, one step takes it back, the same size again is
/// none, and the text typed there has it.
#[test]
fn a_mark_selected_alone_takes_formatting_at_once() {
    for (what, mut e, at) in lone_marks() {
        let before = line_height(&e, &at);
        let steps = e.undo.revision();
        done(apply(&mut e, sized(SMALL)));
        assert_eq!(mark_size(&e, &at), Some(SMALL), "{what}");
        assert!(line_height(&e, &at) < before * 0.8, "{what}");
        assert!(e.pending_format.is_none(), "{what}: nothing waits");
        assert_ne!(e.undo.revision(), steps, "{what}");

        let steps = e.undo.revision();
        done(apply(&mut e, sized(SMALL)));
        assert_eq!(e.undo.revision(), steps, "{what}: no step for nothing");
        let toggle = Command::ToggleFormatting {
            attr: FormattingToggle::Bold,
            underline_style: None,
        };
        for on in [true, false] {
            match apply(&mut e, toggle.clone()) {
                Event::SelectionChanged { attrs_at_caret, .. } => {
                    assert_eq!(attrs_at_caret.bold, on, "{what}");
                    assert_eq!(attrs_at_caret.font_size, SMALL, "{what}");
                }
                other => panic!("{what}: {other:?}"),
            }
        }
        for _ in 0..3 {
            done(apply(&mut e, Command::Undo));
        }
        assert_eq!(mark_size(&e, &at), None, "{what}: undone");
        assert_eq!(line_height(&e, &at), before, "{what}: undone");
    }
}

#[test]
fn text_typed_over_a_formatted_mark_looks_like_it() {
    let (_, mut e, at) = lone_marks().swap_remove(0);
    done(apply(&mut e, sized(SMALL)));
    let text = "typed".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    let doc = e.undo.current();
    assert_eq!(
        doc.nth_paragraph(0).unwrap().style_at(0).font_size,
        Some(SMALL)
    );
    assert_eq!(e.mark_selection, None);
    assert_eq!(mark_size(&e, &at), Some(SMALL));
}

/// The keys that go by what is there: larger and smaller, Ctrl+Space.
#[test]
fn a_mark_selected_alone_follows_the_formatting_keys() {
    for (what, mut e, at) in lone_marks() {
        done(apply(&mut e, sized(20.0)));
        let step = |op| Command::FormatSelection { op };
        done(apply(&mut e, step(SelectionFormat::FontPointUp)));
        assert_eq!(mark_size(&e, &at), Some(21.0), "{what}");
        done(apply(&mut e, step(SelectionFormat::FontPointDown)));
        assert_eq!(mark_size(&e, &at), Some(20.0), "{what}");
        let scope = ClearFormattingScope::Character;
        done(apply(&mut e, Command::ClearFormatting { scope }));
        assert_eq!(mark_size(&e, &at), None, "{what}");
        assert!(e.pending_format.is_none(), "{what}");
    }
}

/// A caret that only stands in an empty paragraph selects nothing: the
/// formatting waits for the text, the line stays (measured, G3).
#[test]
fn a_bare_caret_in_an_empty_paragraph_waits_for_the_text() {
    let mut e = open(&doc_of("<w:p/>"));
    let at = bpos_top(0, 0);
    let before = line_height(&e, &at);
    done(apply(&mut e, sized(SMALL)));
    assert_eq!(mark_size(&e, &at), None);
    assert_eq!(line_height(&e, &at), before);
    assert!(e.pending_format.is_some());

    /* Select All, then a click: the caret stands there again. */
    let (_, mut e, at) = lone_marks().swap_remove(1);
    let point = past_end(&e, &at, 0, 0.0);
    let other = first_letter(&e, &bpos_top(0, 0));
    for at in [other, point] {
        done(apply(&mut e, Command::PlaceCaretAtPoint { page: 0, at }));
    }
    done(apply(&mut e, sized(SMALL)));
    assert_eq!(mark_size(&e, &at), None);
}

/// Review mode records what happens to the mark, and Reject All gives back
/// the document it was.
#[test]
fn review_mode_records_the_mark() {
    let body = [&p("one"), "<w:p/>", &p("two")].concat();
    check(&doc_of(&body), &|e| {
        let at = past_end(e, &bpos_top(1, 0), 0, 0.0);
        done(apply(e, Command::SelectParagraphAt { at }));
        done(apply(e, sized(SMALL)));
    });
    check(&doc_of(&body), &|e| {
        let at = bpos_top(2, 0);
        let (from, to) = (first_letter(e, &at), past_end(e, &at, 0, 1.0));
        drag(e, from, &[to]);
        done(apply(e, sized(SMALL)));
    });
}

/// In a view of review mode the page is another document: the note goes with
/// the selection there and back.
#[test]
fn the_note_survives_a_review_view() {
    let mut e = three();
    track(&mut e, true);
    caret_at(&mut e, bpos_top(0, 5));
    let text = " more".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    let view = MarkupView::NoMarkup;
    done(apply(&mut e, Command::SetMarkupView { view }));
    let at = bpos_top(1, 0);
    let (from, to) = (first_letter(&e, &at), past_end(&e, &at, 0, 1.0));
    drag(&mut e, from, &[to]);
    assert_eq!(marks_reached(&mut e), [false, true, false]);
}

/// Crash recovery: the drag is journalled as the selection it made, with the
/// mark in it, so the size replayed over it reaches the mark again.
#[test]
fn a_recovery_replays_the_drag_with_its_mark() {
    let source = doc_of(&[p("alpha"), p("beta")].concat());
    let at = bpos_top(1, 0);
    let mut live = engine_with(DocumentTree::from_text(""));
    let mut journal = Vec::new();
    let mut run = |e: &mut Engine, cmd: Command| {
        done(apply(e, cmd.clone()));
        journal.push(e.journal_entry_for(&cmd, true));
    };
    let bytes = source.clone();
    run(&mut live, Command::LoadDocx { bytes });
    let (from, to) = (first_letter(&live, &at), past_end(&live, &at, 0, 1.0));
    run(&mut live, Command::PlaceCaretAtPoint { page: 0, at: from });
    run(
        &mut live,
        Command::ExtendSelectionToPoint { page: 0, at: to },
    );
    run(&mut live, sized(SMALL));
    assert_eq!(mark_size(&live, &at), Some(SMALL));

    let mut back = engine_with(DocumentTree::from_text(""));
    let evt = apply(
        &mut back,
        Command::Recover {
            snapshot: Vec::new(),
            log_tail: journal,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    assert_eq!(mark_size(&back, &at), Some(SMALL));
    assert_eq!(save(&mut back), save(&mut live));
}

/// What is coloured of the selection from `a` to `b`: from where to where on
/// each line.
fn coloured(e: &mut Engine, a: BridgeLogicalPos, b: BridgeLogicalPos) -> Vec<(f32, f32)> {
    let range = BridgeLogicalRange {
        start: a,
        end: b.clone(),
    };
    spans(&apply(e, Command::SetSelection { range, caret: b }))
}

fn spans(reply: &Event) -> Vec<(f32, f32)> {
    match reply {
        Event::SelectionChanged { rects, .. } => rects.iter().map(|r| (r.x, r.x + r.w)).collect(),
        other => panic!("{other:?}"),
    }
}

/// Where the text of every line begins and ends, and how wide a mark behind it
/// is coloured.
fn texts(e: &Engine) -> Vec<(f32, f32, f32)> {
    let geom = e.document_geometry().expect("geometry");
    let text = |l: &LineGeom| {
        let stops = || l.slots.iter().map(|s| s.x);
        let (from, to) = (
            stops().fold(l.start_x, f32::min),
            stops().fold(l.start_x, f32::max),
        );
        let letters = l.runs.first().and_then(|r| r.caret);
        (from, to, letters.map_or(l.height, |(a, b)| a + b) / 4.0)
    };
    geom.iter().map(text).collect()
}

/// A selected blank line shows its mark, or it looks as if it was not selected,
/// and so does a paragraph that is selected from its first letter on: a space
/// wide, behind the text, in a paragraph from right to left on its left side.
#[test]
fn the_selected_mark_can_be_seen() {
    let bidi = |text: &str| p(text).replacen("<w:p>", "<w:p><w:pPr><w:bidi/></w:pPr>", 1);
    let breaks = "<w:p><w:r><w:t>one</w:t><w:br/><w:br/><w:t>two</w:t></w:r></w:p>";
    let body = [
        &p("one"),
        "<w:p/>",
        &bidi("two"),
        &bidi(""),
        breaks,
        "<w:p/>",
    ]
    .concat();
    let mut e = open(&doc_of(&body));
    let texts = texts(&e);
    let behind = |line: usize| {
        let (from, to, mark) = texts[line];
        (from, to + mark)
    };
    let left_of = |line: usize| {
        let (from, to, mark) = texts[line];
        (from - mark, to)
    };
    let alone = |line: usize| (texts[line].0, texts[line].1);
    let all = [
        behind(0),
        behind(1),
        left_of(2),
        left_of(3),
        alone(4),
        behind(5),
        behind(6),
    ];
    assert_eq!(coloured(&mut e, bpos_top(0, 0), bpos_top(5, 0)), all);
    assert!(all.iter().all(|(from, to)| to - from > 2.0), "{all:?}");

    /* The selection ends in front of a mark, or begins inside the paragraph. */
    let (_, end, _) = texts[0];
    let word = coloured(&mut e, bpos_top(0, 0), bpos_top(0, 3));
    assert_eq!(word, [alone(0)]);
    let rest = coloured(&mut e, bpos_top(0, 1), bpos_top(2, 0));
    assert_eq!((rest.len(), rest[0].1, rest[1]), (2, end, behind(1)));
    assert!(coloured(&mut e, bpos_top(0, 3), bpos_top(1, 0)).is_empty());

    /* The blank line between two line breaks, with its break and without. */
    let sep = engine::text_input::LINE_BREAK.len_utf8() as u32;
    let blank = coloured(&mut e, bpos_top(4, 0), bpos_top(4, 3 + sep));
    assert_eq!(blank, [alone(4)]);
    let blank = coloured(&mut e, bpos_top(4, 3 + sep), bpos_top(4, 3 + 2 * sep));
    assert_eq!(blank, [behind(5)]);

    /* Who selects the last mark sees it: Shift+End, Ctrl+A. */
    caret_at(&mut e, bpos_top(0, 0));
    let (direction, extend) = (MoveDirection::LineEnd, true);
    let reply = apply(&mut e, Command::MoveCaret { direction, extend });
    assert_eq!(spans(&reply), [behind(0)]);
    let reply = spans(&apply(&mut e, Command::SelectAll));
    assert_eq!((&reply[..7], reply[7]), (&all[..], behind(7)));
}

/// Behind a picture the mark is as wide as behind letters: the line is tall, a
/// space on it is not.
#[test]
fn the_mark_behind_a_picture_is_no_wider() {
    let mut e = engine_with(with_picture(&["", "word"], 0, 0));
    let texts = texts(&e);
    assert!(texts[0].1 - texts[0].0 > 50.0, "{texts:?}");
    let all = spans(&apply(&mut e, Command::SelectAll));
    let mark = |line: usize| all[line].1 - texts[line].1;
    assert!(mark(1) > 2.0, "{all:?} {texts:?}");
    assert!((mark(0) - mark(1)).abs() < 0.01, "{all:?} {texts:?}");
}
