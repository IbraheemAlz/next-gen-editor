//! Issue #857 — hidden text on the page, under the keys, and in everything
//! that leaves the editor. Every test fails when the text shows (the engine
//! before this issue ignored `<w:vanish/>`).

use super::*;

const SECRET: &str = "SECRET";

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
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn off(hidden: bool) -> SpanStyle {
    SpanStyle {
        vanish: Some(hidden),
        ..Default::default()
    }
}

/// A paragraph of `(text, hidden)` pieces.
fn runs(pieces: &[(&str, bool)]) -> engine::Paragraph {
    let mut p = engine::Paragraph::default();
    for (text, hidden) in pieces {
        let start = p.text.len() as u32;
        p.text.push_str(text);
        if *hidden {
            p.spans.push(engine::StyleRun {
                start,
                end: p.text.len() as u32,
                style: off(true),
            });
        }
    }
    p
}

/// `p` with its mark hidden too.
fn gone(mut p: engine::Paragraph) -> engine::Paragraph {
    p.mark_style = Some(Box::new(off(true)));
    p
}

fn engine_of(paras: Vec<engine::Paragraph>) -> Engine {
    let blocks: Vec<_> = paras.into_iter().map(engine::Block::Paragraph).collect();
    tests::test_engine_with_doc(DocumentTree::from_blocks(blocks))
}

fn park(e: &mut Engine, at: BridgeLogicalPos) -> Event {
    select(e, at.clone(), at)
}

fn select(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) -> Event {
    let range = BridgeLogicalRange {
        start: from,
        end: to.clone(),
    };
    apply(e, Command::SetSelection { range, caret: to })
}

fn press(e: &mut Engine, direction: MoveDirection, extend: bool) -> Event {
    apply(e, Command::MoveCaret { direction, extend })
}

fn delete(e: &mut Engine, forward: bool, by_word: bool) -> Event {
    apply(e, Command::DeleteAtCaret { forward, by_word })
}

fn type_text(e: &mut Engine, text: &str) {
    let at = caret(e);
    apply(
        e,
        Command::InsertText {
            at: Some(at),
            text: text.into(),
        },
    );
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

/// `(top-level block, offset)` of the caret.
fn place(e: &Engine) -> (u32, u32) {
    let at = caret(e);
    let Some(BridgePathStep::Block { idx }) = at.path.steps.first().cloned() else {
        panic!("a block");
    };
    (idx, at.offset)
}

/// `[x, y, h]` of the caret a reply reports.
fn drawn(evt: &Event) -> [f32; 3] {
    let r = rect_of(evt);
    [r.x, r.y, r.h]
}

fn rect_of(evt: &Event) -> BridgeRect {
    match evt {
        Event::SelectionChanged { caret, .. } => *caret,
        other => panic!("expected SelectionChanged, got {other:?}"),
    }
}

fn stored(e: &Engine) -> Vec<String> {
    let text = |b: &engine::Block| b.as_paragraph().map(|p| p.text.clone());
    e.undo.current().blocks.iter().filter_map(text).collect()
}

/// `y` of the caret at the start of top-level paragraph `idx`.
fn line_y(e: &mut Engine, idx: u32) -> f32 {
    rect_of(&park(e, bpos_top(idx, 0))).y
}

#[test]
fn a_hidden_run_leaves_no_gap() {
    let mut with = engine_of(vec![runs(&[("AB", false), (SECRET, true), ("CD", false)])]);
    let mut without = engine_of(vec![runs(&[("ABCD", false)])]);
    let end = |e: &mut Engine, at: u32| rect_of(&park(e, bpos_top(0, at))).x;
    assert_eq!(end(&mut with, 10), end(&mut without, 4));
    // Both ends of the hidden run are one place, as tall as the text.
    let (b, c) = (
        park(&mut with, bpos_top(0, 2)),
        park(&mut with, bpos_top(0, 8)),
    );
    let seam = drawn(&park(&mut without, bpos_top(0, 2)));
    assert_eq!((drawn(&b), drawn(&c)), (seam, seam));
}

/// Between words read in opposite directions the two ends of a hidden one are
/// far apart: a press beside `Hello` shows the caret there, and not at the other
/// side of the Arabic word, where the hidden one begins.
#[test]
fn a_press_beside_a_hidden_word_draws_the_caret_where_it_went() {
    let run = |look: &str, text: &str| {
        format!("<w:r><w:rPr>{look}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    };
    let line = |hidden: &str| {
        let arabic = run("<w:rtl/>", "\u{633}\u{644}\u{627}\u{645} ");
        let words = [run("", "word "), arabic, hidden.into(), run("", "Hello")];
        docx(&format!("<w:p>{}</w:p>", words.concat()))
    };
    for hidden in ["", "hid "] {
        let hides = run("<w:vanish/>", hidden);
        let mut e = tests::test_engine_with_doc(line(if hidden.is_empty() { "" } else { &hides }));
        let hello = 14 + hidden.len() as u32;
        let geometry = e.document_geometry().expect("geometry");
        let slot = geometry[0].slots.iter().find(|s| s.byte == hello + 1);
        let behind_h = slot.expect("behind the H").x;
        let y = geometry[0].y_top + geometry[0].height / 2.0;
        let edge = {
            let left = geometry[0].slots.iter().filter(|s| s.x < behind_h - 1.0);
            left.map(|s| s.x).fold(0.0, f32::max)
        };
        let at = BridgePoint { x: edge + 1.0, y };
        let evt = apply(&mut e, Command::PlaceCaretAtPoint { page: 0, at });
        assert_eq!(caret(&e), bpos_top(0, hello), "{hidden:?}");
        assert!((drawn(&evt)[0] - edge).abs() < 1.5, "{hidden:?}: {evt:?}");
    }
}

#[test]
fn a_paragraph_hidden_with_its_mark_takes_no_line_and_no_spacing() {
    let spaced = |mut p: engine::Paragraph| {
        p.props.spacing.before_twips = 240;
        p.props.spacing.after_twips = 480;
        p
    };
    let plain = |t: &str| runs(&[(t, false)]);
    let hidden = || gone(runs(&[(SECRET, true)]));
    let mut with = engine_of(vec![
        plain("one"),
        spaced(hidden()),
        spaced(hidden()),
        plain("two"),
    ]);
    let mut without = engine_of(vec![plain("one"), plain("two")]);
    assert_eq!(line_y(&mut with, 3), line_y(&mut without, 1));
    // Its text alone hidden: the line stays, as tall as an empty one.
    let mut mark_shown = engine_of(vec![plain("one"), runs(&[(SECRET, true)]), plain("two")]);
    let mut empty = engine_of(vec![plain("one"), plain(""), plain("two")]);
    assert_eq!(line_y(&mut mark_shown, 2), line_y(&mut empty, 2));
}

#[test]
fn a_document_that_shows_nothing_keeps_a_line_for_the_caret() {
    let mut e = engine_of(vec![gone(runs(&[(SECRET, true)])), gone(runs(&[]))]);
    let evt = park(&mut e, bpos_top(0, 3));
    assert_eq!(place(&e), (1, 0));
    assert!(rect_of(&evt).h > 0.0);
    type_text(&mut e, "x");
    assert_eq!(stored(&e), [SECRET, "x"]);
    assert_eq!(e.undo.current().to_plain_text(), "x");
}

#[test]
fn the_arrows_step_over_hidden_text() {
    let p = || runs(&[("AB", false), (SECRET, true), ("CD", false)]);
    let mut e = engine_of(vec![p(), gone(runs(&[(SECRET, true)])), p()]);
    park(&mut e, bpos_top(0, 0));
    let mut stops = Vec::new();
    for _ in 0..6 {
        press(&mut e, MoveDirection::Right, false);
        stops.push(place(&e));
    }
    assert_eq!(stops, [(0, 1), (0, 2), (0, 9), (0, 10), (2, 0), (2, 1)]);
    // Back the same way: a step lands beside the character it crossed.
    let mut back = Vec::new();
    for _ in 0..6 {
        press(&mut e, MoveDirection::Left, false);
        back.push(place(&e));
    }
    let first = back[0];
    assert_eq!(first, (2, 0));
    assert_eq!((back[1], back[2]), ((0, 10), (0, 9)));
    assert!([(0, 2), (0, 8)].contains(&back[3]), "{back:?}");
    assert_eq!((back[4], back[5]), ((0, 1), (0, 0)));
    // Word steps read the visible word `ABCD`.
    park(&mut e, bpos_top(0, 0));
    press(&mut e, MoveDirection::WordRight, false);
    assert_eq!(place(&e), (0, 10));
    press(&mut e, MoveDirection::WordLeft, false);
    assert_eq!(place(&e), (0, 0));
}

#[test]
fn a_caret_put_into_a_hidden_paragraph_goes_to_the_next_one() {
    let mut e = engine_of(vec![
        runs(&[("one", false)]),
        gone(runs(&[(SECRET, true)])),
        runs(&[("two", false)]),
        gone(runs(&[(SECRET, true)])),
    ]);
    park(&mut e, bpos_top(1, 2));
    assert_eq!(place(&e), (2, 0));
    // Nothing shown follows the last one.
    park(&mut e, bpos_top(3, 2));
    assert_eq!(place(&e), (2, 3));
    press(&mut e, MoveDirection::DocEnd, false);
    assert_eq!(place(&e), (2, 3));
}

#[test]
fn backspace_and_delete_take_the_next_visible_character() {
    let doc = || vec![runs(&[("AB", false), (SECRET, true), ("CD", false)])];
    // Backspace from behind the hidden run, Delete from in front of it.
    for at in [2, 5, 8] {
        let mut e = engine_of(doc());
        park(&mut e, bpos_top(0, at));
        delete(&mut e, false, false);
        assert_eq!(stored(&e), ["ASECRETCD"], "Backspace at {at}");
        let mut e = engine_of(doc());
        park(&mut e, bpos_top(0, at));
        delete(&mut e, true, false);
        assert_eq!(stored(&e), ["ABSECRETD"], "Delete at {at}");
        apply(&mut e, Command::Undo);
        assert_eq!(stored(&e), ["ABSECRETCD"]);
    }
    // A word that spans it: the visible parts go, in one undo step.
    let mut e = engine_of(doc());
    park(&mut e, bpos_top(0, 10));
    delete(&mut e, false, true);
    assert_eq!(stored(&e), [SECRET]);
    apply(&mut e, Command::Undo);
    assert_eq!(stored(&e), ["ABSECRETCD"]);
}

#[test]
fn joining_paragraphs_keeps_the_hidden_ones_between_them() {
    let doc = || {
        vec![
            runs(&[("one", false)]),
            gone(runs(&[(SECRET, true)])),
            runs(&[("two", false)]),
        ]
    };
    let mut e = engine_of(doc());
    park(&mut e, bpos_top(2, 0));
    delete(&mut e, false, false);
    assert_eq!(stored(&e), ["oneSECRETtwo"]);
    assert_eq!(e.undo.current().to_plain_text(), "onetwo");
    apply(&mut e, Command::Undo);
    assert_eq!(stored(&e), ["one", SECRET, "two"]);
    let mut e = engine_of(doc());
    park(&mut e, bpos_top(0, 3));
    delete(&mut e, true, false);
    assert_eq!(stored(&e), ["oneSECRETtwo"]);
    type_text(&mut e, "+");
    assert_eq!(e.undo.current().to_plain_text(), "one+two");
}

#[test]
fn review_mode_marks_the_visible_character_deleted() {
    let mut e = engine_of(vec![runs(&[("AB", false), (SECRET, true), ("CD", false)])]);
    e.tracking_changes = true;
    park(&mut e, bpos_top(0, 8));
    delete(&mut e, false, false);
    let p = e.undo.current().blocks[0].as_paragraph().cloned().unwrap();
    let marked: Vec<(u32, u32)> = p.revisions.iter().map(|r| (r.start, r.end)).collect();
    assert_eq!((p.text.as_str(), marked), ("ABSECRETCD", vec![(1, 2)]));
}

/// In review mode my own new text goes at once, on both sides of what is
/// hidden, and Delete leaves the caret where the text was.
#[test]
fn delete_over_my_own_new_text_leaves_the_caret_there() {
    let mine = |mut p: engine::Paragraph| {
        let change = |start, end| engine::Revision {
            start,
            end,
            kind: engine::RevisionKind::Insert,
            author: "You".to_owned(),
            date: String::new(),
            id: None,
            prev_attrs: None,
            move_name: None,
        };
        p.revisions = vec![change(0, p.text.len() as u32)];
        p.mark_revisions = vec![change(0, 0)];
        p
    };
    let review = |paras: Vec<engine::Paragraph>| {
        let mut e = engine_of(paras.into_iter().map(mine).collect());
        e.tracking_changes = true;
        e
    };
    let mut e = review(vec![runs(&[
        ("foo", false),
        (SECRET, true),
        (" bar", false),
    ])]);
    park(&mut e, bpos_top(0, 0));
    delete(&mut e, true, true);
    assert_eq!(stored(&e), ["SECRETbar"]);
    type_text(&mut e, "x");
    assert_eq!(e.undo.current().to_plain_text(), "xbar");

    let mut e = review(vec![
        runs(&[("one", false)]),
        gone(runs(&[(SECRET, true)])),
        runs(&[("two", false)]),
        runs(&[("three", false)]),
    ]);
    park(&mut e, bpos_top(0, 3));
    delete(&mut e, true, false);
    assert_eq!(stored(&e), ["oneSECRETtwo", "three"]);
    type_text(&mut e, "+");
    assert_eq!(e.undo.current().to_plain_text(), "one+two\nthree");
}

#[test]
fn text_typed_beside_hidden_text_shows() {
    for at in [2, 5, 8] {
        let mut e = engine_of(vec![runs(&[("AB", false), (SECRET, true), ("CD", false)])]);
        park(&mut e, bpos_top(0, at));
        type_text(&mut e, "x");
        type_text(&mut e, "y");
        assert_eq!(e.undo.current().to_plain_text(), "ABxyCD", "at {at}");
    }
    // In front of everything, and where nothing shows yet.
    let mut e = engine_of(vec![runs(&[(SECRET, true), ("CD", false)])]);
    park(&mut e, bpos_top(0, 0));
    type_text(&mut e, "x");
    assert_eq!(e.undo.current().to_plain_text(), "xCD");
    let mut e = engine_of(vec![runs(&[(SECRET, true)])]);
    park(&mut e, bpos_top(0, 6));
    type_text(&mut e, "x");
    assert_eq!(e.undo.current().to_plain_text(), "x");
}

#[test]
fn enter_after_hidden_text_leaves_the_caret_a_line() {
    let mut e = engine_of(vec![runs(&[("one", false), (SECRET, true)])]);
    park(&mut e, bpos_top(0, 9));
    apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(place(&e).0, 1);
    type_text(&mut e, "two");
    assert_eq!(e.undo.current().to_plain_text(), "one\ntwo");
}

#[test]
fn a_selection_made_with_shift_leaves_hidden_text_at_its_ends_alone() {
    let mut e = engine_of(vec![runs(&[
        ("AB", false),
        (SECRET, true),
        ("CD", false),
        (SECRET, true),
    ])]);
    // From in front of the hidden run over `C`, then on over `D`.
    park(&mut e, bpos_top(0, 2));
    press(&mut e, MoveDirection::Right, true);
    let ends = |e: &Engine| {
        let s = e.selection.as_ref().unwrap();
        (s.anchor.offset, s.caret.offset)
    };
    assert_eq!(ends(&e), (8, 9));
    press(&mut e, MoveDirection::LineEnd, true);
    assert_eq!(ends(&e), (8, 10));
    delete(&mut e, true, false);
    assert_eq!(stored(&e), ["ABSECRETSECRET"]);
    // Between visible text it goes with it, as in Word.
    apply(&mut e, Command::Undo);
    select(&mut e, bpos_top(0, 1), bpos_top(0, 9));
    delete(&mut e, true, false);
    assert_eq!(stored(&e), ["ADSECRET"]);
}

fn docx(body: &str) -> DocumentTree {
    let bytes = format_docx::test_fixtures::docx_with_body(body);
    format_docx::read_docx(&bytes).expect("read").document
}

/// The columns of the first table of `body`, laid out.
fn columns(body: &str) -> Vec<f32> {
    let e = tests::test_engine_with_doc(docx(body));
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let table = pages[0].blocks.iter().find_map(|b| match b {
        layout::LayoutBlock::Table(t) => Some(t.columns.clone()),
        _ => None,
    });
    table.expect("a table")
}

/// Hidden text takes no room in a table either: neither a column that fits
/// its longest word nor a row.
#[test]
fn hidden_text_does_not_widen_a_column() {
    let table = |cell: &str| {
        format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="500"/><w:gridCol w:w="500"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r>{cell}</w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#
        )
    };
    let word = "Donaudampfschifffahrtsgesellschaft";
    let hidden = format!(r#"<w:r><w:rPr><w:vanish/></w:rPr><w:t>{word}</w:t></w:r>"#);
    let shown = format!(r#"<w:r><w:t>{word}</w:t></w:r>"#);
    assert_eq!(columns(&table(&hidden)), columns(&table("")));
    assert!(columns(&table(&shown))[0] > columns(&table(""))[0]);
}

#[test]
fn a_hidden_page_break_breaks_no_page() {
    let pages = |hidden: bool| {
        let e = engine_of(vec![runs(&[
            ("one", false),
            ("\u{000C}", hidden),
            ("two", false),
        ])]);
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        pages.len()
    };
    assert_eq!((pages(true), pages(false)), (1, 2));
}

/// Every line of a plain paste shows, and so do the paragraphs it makes.
#[test]
fn pasted_lines_beside_hidden_text_show() {
    let mut e = engine_of(vec![gone(runs(&[(SECRET, true)])), runs(&[("end", false)])]);
    // Reach the hidden paragraph's own end: only an address from outside
    // (or a paste over a selection that starts there) can.
    e.selection = Some(SelectionState {
        anchor: bpos_top(0, SECRET.len() as u32),
        caret: bpos_top(0, SECRET.len() as u32),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    apply(
        &mut e,
        Command::PastePlain {
            text: "a\nb\nc".into(),
        },
    );
    let seen = e.undo.current().without_hidden_text().to_plain_text();
    assert_eq!(seen.lines().collect::<Vec<_>>(), ["a", "b", "c", "end"]);
    assert_eq!(stored(&e)[0], format!("{SECRET}a"));
}

#[test]
fn a_field_put_beside_hidden_text_shows() {
    let mut e = engine_of(vec![runs(&[(SECRET, true)])]);
    let at = bpos_top(0, SECRET.len() as u32);
    apply(
        &mut e,
        Command::InsertField {
            at: Some(at),
            kind: bridge::FieldKind::Page,
        },
    );
    let seen = e.undo.current().without_hidden_text().to_plain_text();
    assert_eq!(seen.trim_end(), "1");
}

/// The caret right behind the hidden text of `SECRETend`, where only an
/// address from outside puts it: the text before it is hidden.
fn behind_hidden_text() -> Engine {
    let mut e = engine_of(vec![runs(&[(SECRET, true), ("end", false)])]);
    e.selection = Some(SelectionState {
        anchor: bpos_top(0, SECRET.len() as u32),
        caret: bpos_top(0, SECRET.len() as u32),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e
}

#[test]
fn a_text_box_put_beside_hidden_text_shows() {
    let mut e = behind_hidden_text();
    let at = caret(&e);
    let emu = 914_400;
    apply(
        &mut e,
        Command::InsertTextBox {
            at: Some(at),
            width_emu: emu,
            height_emu: emu,
        },
    );
    let doc = e.undo.current();
    let p = doc.nth_paragraph(0).expect("a paragraph");
    assert_eq!(doc.hidden_text().visible(p).text, "\u{FFFC}end");
}

/// The cells of a table inserted there take a line.
#[test]
fn a_table_put_beside_hidden_text_has_lines_to_type_in() {
    let mut e = behind_hidden_text();
    apply(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
    let doc = e.undo.current();
    let table = doc.blocks.iter().find_map(|b| match b {
        engine::Block::Table(t) => Some(t),
        engine::Block::Paragraph(_) => None,
    });
    let cell = &table.expect("a table").rows[0].cells[0];
    let p = cell.blocks[0].as_paragraph().expect("a paragraph");
    assert!(!doc.hidden_text().paragraph(p));
}

/// A list item whose text `pieces` are, after another one.
fn second_item(pieces: &[(&str, bool)]) -> Engine {
    let mut e = engine_of(vec![runs(&[("first", false)]), runs(pieces)]);
    apply(&mut e, Command::SelectAll);
    let op = bridge::SelectionFormat::NumberedList;
    apply(&mut e, Command::FormatSelection { op });
    e
}

fn level(e: &Engine, idx: u32) -> Option<u8> {
    let p = e.undo.current().nth_paragraph(idx).expect("a paragraph");
    p.list_item.map(|i| i.ilvl)
}

/// The start of an item is where its visible text starts: Home stores the
/// caret in front of the hidden text, an arrow behind it.
#[test]
fn tab_at_the_visible_start_of_an_item_changes_its_level() {
    let shown = SECRET.len() as u32;
    for (key, at) in [(MoveDirection::LineHome, 0), (MoveDirection::Left, shown)] {
        let mut e = second_item(&[(SECRET, true), ("Item", false)]);
        park(&mut e, bpos_top(1, shown + 1));
        press(&mut e, key, false);
        assert_eq!(place(&e), (1, at));
        apply(&mut e, Command::TabKey { shift: false });
        assert_eq!(level(&e, 1), Some(1), "{at}");
        assert_eq!(stored(&e)[1], format!("{SECRET}Item"), "{at}");
        apply(&mut e, Command::TabKey { shift: true });
        assert_eq!(level(&e, 1), Some(0), "{at}");
        // Behind the first letter it is a tab character.
        press(&mut e, MoveDirection::Right, false);
        apply(&mut e, Command::TabKey { shift: false });
        assert_eq!(stored(&e)[1], format!("{SECRET}I\ttem"), "{at}");
    }
}

/// An item that shows nothing ends the list, whatever it hides.
#[test]
fn enter_in_an_item_that_shows_nothing_leaves_the_list() {
    let mut e = second_item(&[(SECRET, true)]);
    park(&mut e, bpos_top(1, 0));
    apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(stored(&e), ["first", SECRET]);
    assert_eq!((level(&e, 0), level(&e, 1)), (Some(0), None));
}

/// Enter at the end of what a heading shows is Enter at its end, whichever
/// side of the hidden words the caret is stored on: the next style follows,
/// they stay in the heading, and the new paragraph has the look of the text
/// that showed.
#[test]
fn enter_behind_a_heading_leaves_its_hidden_words_there() {
    let end = 5 + SECRET.len() as u32;
    let keys = [(MoveDirection::LineEnd, end), (MoveDirection::Right, 5)];
    for (tracked, (key, at)) in [false, true].into_iter().flat_map(|t| keys.map(|k| (t, k))) {
        let mut p = runs(&[("Title", false), (SECRET, true)]);
        p.style_id = Some("Heading1".into());
        p.spans[0].style.font_size = Some(6.0);
        let mut doc = DocumentTree::from_blocks(vec![engine::Block::Paragraph(p)]);
        for (id, next) in [("Heading1", Some("Body")), ("Body", None)] {
            let style = engine::ParagraphStyle {
                id: id.into(),
                name: id.into(),
                next: next.map(str::to_string),
                ..Default::default()
            };
            doc.styles.insert(id.into(), style);
        }
        let mut e = tests::test_engine_with_doc(doc);
        if tracked {
            apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        }
        park(&mut e, bpos_top(0, 4));
        press(&mut e, key, false);
        assert_eq!(place(&e), (0, at));
        apply(&mut e, Command::SplitParagraph { at: None });
        type_text(&mut e, "text");
        let doc = e.undo.current();
        let case = format!("at {at}, tracked: {tracked}");
        assert_eq!(stored(&e), [&format!("Title{SECRET}"), "text"], "{case}");
        let new = doc.nth_paragraph(1).expect("the new paragraph");
        assert_eq!(new.style_id.as_deref(), Some("Body"), "{case}");
        assert_eq!(new.style_at(0).font_size, None, "{case}");
        let seen = doc.without_hidden_text().to_plain_text();
        assert_eq!(seen.trim_end(), "Title\ntext", "{case}");
    }
}

/// A table put in at the visible start or end of a paragraph stands above or
/// below it: no part of the paragraph that shows nothing is split off.
#[test]
fn a_table_beside_hidden_text_leaves_no_empty_line() {
    let len = SECRET.len() as u32;
    for (pieces, at, table) in [
        ([(SECRET, true), ("shown", false)], len, 0),
        ([("shown", false), (SECRET, true)], 5, 1),
    ] {
        let mut e = engine_of(vec![runs(&pieces), runs(&[("next", false)])]);
        park(&mut e, bpos_top(0, at));
        apply(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
        let blocks = &e.undo.current().blocks;
        let is_table = |b: &engine::Block| matches!(b, engine::Block::Table(_));
        assert_eq!(blocks.len(), 3, "{pieces:?}");
        assert_eq!(blocks.iter().position(is_table), Some(table), "{pieces:?}");
    }
}

/// A jump to a bookmark nobody sees lays out as many pages as one to a
/// bookmark in the text there, and leaves the caret on a line.
#[test]
fn a_jump_to_a_hidden_bookmark_does_not_lay_everything_out() {
    let pages = [false, true].map(|hidden| {
        let mut paras: Vec<_> = (0..1500).map(|_| runs(&[("line", false)])).collect();
        let place = &mut paras[300];
        if hidden {
            *place = gone(runs(&[(SECRET, true)]));
        }
        place.bookmarks = vec![engine::Bookmark {
            name: "far".into(),
            id: None,
        }];
        let mut e = engine_of(paras);
        park(&mut e, bpos_top(0, 0));
        let name = "far".to_string();
        let place = bridge::DocumentPlace::Bookmark { name };
        let evt = apply(
            &mut e,
            Command::GoToPlace {
                place,
                select: false,
            },
        );
        assert!(drawn(&evt)[2] > 0.0, "hidden: {hidden}");
        let snap = e.layout_snapshot.borrow();
        let laid = snap.as_ref().expect("a layout");
        (laid.pages.len(), laid.info.is_full_layout)
    });
    assert_eq!(pages[1], pages[0]);
}

/// A formatted paste into a paragraph whose STYLE hides text: it keeps its
/// formatting and shows.
#[test]
fn a_formatted_paste_under_a_hiding_style_shows() {
    let mut p = runs(&[(SECRET, false), ("end", false)]);
    p.style_id = Some("Notes".into());
    p.spans.push(engine::StyleRun {
        start: SECRET.len() as u32,
        end: p.text.len() as u32,
        style: off(false),
    });
    let mut doc = DocumentTree::from_blocks(vec![engine::Block::Paragraph(p)]);
    let notes = engine::ParagraphStyle {
        id: "Notes".into(),
        name: "Notes".into(),
        run: off(true),
        ..Default::default()
    };
    doc.styles.insert("Notes".into(), notes);
    let mut e = tests::test_engine_with_doc(doc);
    park(&mut e, bpos_top(0, SECRET.len() as u32));
    apply(
        &mut e,
        Command::PasteHtml {
            html: "<p>one <b>two</b> </p>".into(),
            media: Vec::new(),
        },
    );
    let doc = e.undo.current();
    let seen = doc.without_hidden_text().to_plain_text();
    assert_eq!(seen.trim_end(), "one two end");
    let p = doc.nth_paragraph(0).expect("a paragraph");
    let two = p.text.find("two").expect("pasted") as u32;
    assert_eq!(p.style_at(two).bold, Some(true));
}

/// Issue #981 — text the source of a paste hides (Word's `mso-hide:all`)
/// comes in hidden, also where the style it lands under hides text: the rest
/// of the paste shows.
#[test]
fn text_hidden_in_the_source_of_a_paste_stays_hidden() {
    let html = format!(
        "<p>one<span style='display:none;mso-hide:all'> {SECRET}</span> two</p><p>three</p>"
    );
    for style in [None, Some("Notes")] {
        let mut p = runs(&[("a b", false)]);
        p.style_id = style.map(str::to_string);
        p.spans.push(engine::StyleRun {
            start: 0,
            end: p.text.len() as u32,
            style: off(false),
        });
        let mut doc = DocumentTree::from_blocks(vec![engine::Block::Paragraph(p)]);
        let notes = engine::ParagraphStyle {
            id: "Notes".into(),
            name: "Notes".into(),
            run: off(true),
            ..Default::default()
        };
        doc.styles.insert("Notes".into(), notes);
        let mut e = tests::test_engine_with_doc(doc);
        park(&mut e, bpos_top(0, 1));
        apply(
            &mut e,
            Command::PasteHtml {
                html: html.clone(),
                media: Vec::new(),
            },
        );
        let doc = e.undo.current();
        let seen = doc.without_hidden_text().to_plain_text();
        assert_eq!(seen.trim_end(), "aone two\nthree b", "{style:?}");
        assert!(stored(&e)[0].contains(SECRET), "{style:?}");
    }
}

/// The text of an IME composition shows while it is composed.
#[test]
fn a_composition_beside_hidden_text_shows() {
    let mut e = engine_of(vec![runs(&[("one", false), (SECRET, true)])]);
    park(&mut e, bpos_top(0, 3));
    apply(&mut e, Command::BeginComposition { at: None });
    let update = Command::UpdateComposition {
        text: "kk".into(),
        target_range: None,
    };
    apply(&mut e, update);
    let (pages, ..) = e.build_pages(1.0, true, None).expect("layout");
    let Some(LayoutBlock::Paragraph(p)) = pages[0].blocks.first() else {
        panic!("a paragraph");
    };
    let glyphs = p.lines[0].runs.iter().map(|r| r.glyphs.len());
    assert_eq!(glyphs.sum::<usize>(), "onekk".len());
}

/// A page number the author hid stays hidden when the page is known and the
/// field is laid out again, in the body and in a table cell.
#[test]
fn a_hidden_page_number_stays_hidden() {
    let field = |rpr: &str| {
        let run = |inner: &str| format!("<w:r><w:rPr>{rpr}</w:rPr>{inner}</w:r>");
        [
            run(r#"<w:fldChar w:fldCharType="begin"/>"#),
            run(r#"<w:instrText xml:space="preserve"> PAGE </w:instrText>"#),
            run(r#"<w:fldChar w:fldCharType="separate"/>"#),
            run("<w:t>7</w:t>"),
            run(r#"<w:fldChar w:fldCharType="end"/>"#),
        ]
        .concat()
    };
    let text = |rpr: &str| {
        let p = format!("<w:p><w:r><w:t>at</w:t></w:r>{}</w:p>", field(rpr));
        let body = format!(
            r#"{p}<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc>{p}</w:tc></w:tr></w:tbl><w:p/>"#
        );
        let e = tests::test_engine_with_doc(docx(&body));
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Plain)
        else {
            panic!("the export");
        };
        format_pdf::test_support::extracted_text(&bytes).concat()
    };
    let letters = |rpr: &str| text(rpr).replace(char::is_whitespace, "");
    assert_eq!(letters("").len(), "at1at1".len(), "{}", letters(""));
    assert_eq!(letters("<w:vanish/>"), "atat");
}

/// The toolbar and the Font dialog say what typing there gives.
#[test]
fn the_formatting_at_a_seam_is_the_visible_texts() {
    let mut e = behind_hidden_text();
    let evt = park(&mut e, bpos_top(0, SECRET.len() as u32));
    let Event::SelectionChanged { attrs_at_caret, .. } = evt else {
        panic!("{evt:?}");
    };
    assert!(!attrs_at_caret.effects.hidden);
}

/// A document hiding `SECRET` in its body, a table cell, a link, a heading
/// and a hidden paragraph.
fn leaky() -> DocumentTree {
    let mix = || runs(&[("seen ", false), (SECRET, true), (" shown", false)]);
    let mut heading = mix();
    heading.direct_overrides.outline_level = Some(0);
    heading.props.outline_level = Some(0);
    let cell = |p: engine::Paragraph| engine::TableCell {
        blocks: vec![engine::Block::Paragraph(p)],
        ..Default::default()
    };
    let row = engine::TableRow {
        cells: vec![cell(mix()), cell(runs(&[(SECRET, true)]))],
        ..Default::default()
    };
    let table = engine::Table {
        grid: vec![3000, 3000],
        rows: vec![row].into(),
        ..Default::default()
    };
    DocumentTree::from_blocks(vec![
        engine::Block::Paragraph(heading),
        engine::Block::Paragraph(mix()),
        engine::Block::Paragraph(gone(runs(&[(SECRET, true)]))),
        engine::Block::Table(table),
        engine::Block::Paragraph(mix()),
    ])
}

#[test]
fn the_pdf_holds_no_hidden_text() {
    let e = tests::test_engine_with_doc(leaky());
    for profile in [
        format_pdf::PdfProfile::Plain,
        format_pdf::PdfProfile::A2u,
        format_pdf::PdfProfile::Ua1,
    ] {
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("ExportPdf must succeed for {profile:?}");
        };
        let text = format_pdf::test_support::extracted_text(&bytes).concat();
        assert!(text.contains("seen") && text.contains("shown"), "{text:?}");
        assert!(!text.contains(SECRET), "{profile:?}: {text:?}");
        let raw = String::from_utf8_lossy(&bytes);
        assert!(!raw.contains(SECRET), "{profile:?}: in the file");
    }
}

#[test]
fn the_accessibility_tree_holds_no_hidden_text() {
    let e = tests::test_engine_with_doc(leaky());
    let nodes = e.build_a11y_nodes();
    let said = format!("{nodes:?}");
    assert!(said.contains("seen") && said.contains("shown"));
    assert!(!said.contains(SECRET), "{said}");
    let paragraphs = nodes
        .iter()
        .filter(|n| matches!(n, A11yNode::Paragraph(_)))
        .count();
    assert_eq!(paragraphs, 3, "the hidden paragraph is not there");
}

#[test]
fn the_clipboard_holds_no_hidden_text() {
    let mut e = tests::test_engine_with_doc(leaky());
    apply(&mut e, Command::SelectAll);
    let mut evt = apply(
        &mut e,
        Command::GetSelectionAsClipboard { include_docx: None },
    );
    /* Issue #914 — but for what the shell keeps to itself. */
    let Event::ClipboardPayload { own_html, .. } = &mut evt else {
        panic!("{evt:?}");
    };
    assert!(own_html.take().is_some_and(|own| own.contains(SECRET)));
    let said = format!("{evt:?}");
    assert!(said.contains("seen") && !said.contains(SECRET), "{said}");
}
