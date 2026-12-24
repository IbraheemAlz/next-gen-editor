//! Issue #1322 — what a screen reader is told after a key. The twin in the page
//! is `ts/e2e/caret-reading.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use MoveDirection as D;
use bridge::{PathStep, SpokenPart};

/// The messages since the last look, each as one sentence.
fn told(e: &mut Engine) -> Vec<String> {
    e.announcements()
        .into_iter()
        .map(|evt| match evt {
            Event::Announcement { message, .. } => message,
            other => panic!("{other:?}"),
        })
        .collect()
}

fn ok(e: &mut Engine, cmd: Command) {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
}

/// The ONE message of a command, or nothing.
fn said(e: &mut Engine, cmd: Command) -> String {
    ok(e, cmd);
    let mut all = told(e);
    assert!(all.len() < 2, "one message for one key: {all:?}");
    all.pop().unwrap_or_default()
}

fn key(direction: D) -> Command {
    let extend = false;
    Command::MoveCaret { direction, extend }
}

fn select(direction: D) -> Command {
    let extend = true;
    Command::MoveCaret { direction, extend }
}

/// What each of the keys says.
fn keys(e: &mut Engine, all: &[D]) -> Vec<String> {
    all.iter().map(|d| said(e, key(*d))).collect()
}

fn at(steps: Vec<PathStep>, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset,
    }
}

fn top(idx: u32, offset: u32) -> BridgeLogicalPos {
    at(vec![PathStep::Block { idx }], offset)
}

fn in_cell(row: u32, col: u32) -> BridgeLogicalPos {
    let block = |idx| PathStep::Block { idx };
    at(vec![block(1), PathStep::Cell { row, col }, block(0)], 0)
}

fn over(a: BridgeLogicalPos, b: BridgeLogicalPos) -> Command {
    Command::SetSelection {
        caret: b.clone(),
        range: BridgeLogicalRange { start: a, end: b },
    }
}

/// One paragraph per line of `text`, the caret at `pos`, the reading on and
/// everything about that place heard.
/// A paragraph for every line of `text`.
pub(super) fn paragraphs(text: &str) -> DocumentTree {
    let mut lines = text.split('\n');
    let mut doc = seeded_document(lines.next().unwrap_or(""));
    for line in lines {
        doc.blocks
            .push_back(seeded_document(line).blocks[0].clone());
    }
    doc
}

fn reads(text: &str, pos: BridgeLogicalPos) -> Engine {
    let mut e = engine_with(paragraphs(text));
    listens(&mut e, pos);
    e
}

fn listens(e: &mut Engine, pos: BridgeLogicalPos) {
    ok(e, over(pos.clone(), pos.clone()));
    switch(e, false);
    ok(e, over(pos.clone(), pos));
    told(e);
}

fn switch(e: &mut Engine, passed: bool) {
    ok(e, Command::SetCaretReading { on: true, passed });
    /* The place the caret is at has been heard. */
    ok(e, key(D::LineHome));
    told(e);
}

fn typed(e: &mut Engine, text: &str) -> String {
    let (at, text) = (None, text.into());
    said(e, Command::InsertText { at, text })
}

#[test]
fn nothing_is_said_until_somebody_switches_it_on() {
    let mut e = engine_with(DocumentTree::from_text("Hello world"));
    ok(&mut e, over(top(0, 0), top(0, 0)));
    told(&mut e);
    for d in [D::Right, D::WordRight, D::LineEnd, D::DocHome] {
        ok(&mut e, key(d));
        ok(&mut e, select(d));
        assert_eq!(told(&mut e), [""; 0], "{d:?}");
    }
    ok(&mut e, key(D::DocHome));
    let (on, passed) = (true, false);
    assert_eq!(
        said(&mut e, Command::SetCaretReading { on, passed }),
        "Screen reader support is on"
    );
    assert_eq!(said(&mut e, key(D::Right)), "e");
    let on = false;
    assert_eq!(
        said(&mut e, Command::SetCaretReading { on, passed }),
        "Screen reader support is off"
    );
    assert_eq!(said(&mut e, key(D::Right)), "");
    /* A crash starts over: the shell switches it on again. */
    let on = true;
    ok(&mut e, Command::SetCaretReading { on, passed });
    e.reset_session_state();
    assert!(e.caret_reading.is_none());
}

#[test]
fn left_and_right_say_the_letter_the_caret_stands_at() {
    let mut e = reads("aB c.\nd", top(0, 0));
    assert_eq!(
        keys(&mut e, &[D::Right; 7]),
        [
            "capital B",
            "space",
            "c",
            "period",
            "end of paragraph",
            "d",
            "end of paragraph"
        ]
    );
    assert_eq!(said(&mut e, key(D::Right)), "end of the document");
    assert_eq!(
        keys(&mut e, &[D::Left; 7]),
        [
            "d",
            "end of paragraph",
            "period",
            "c",
            "space",
            "capital B",
            "a"
        ]
    );
    assert_eq!(said(&mut e, key(D::Left)), "start of the document, a");
}

/// VoiceOver says what the caret went over; on the way back it is the same.
#[test]
fn on_a_mac_the_letter_gone_over_is_said() {
    let mut e = engine_with(DocumentTree::from_text("ab cd"));
    ok(&mut e, over(top(0, 0), top(0, 0)));
    switch(&mut e, true);
    assert_eq!(keys(&mut e, &[D::Right, D::Right]), ["a", "b"]);
    assert_eq!(said(&mut e, key(D::Left)), "b");
    assert_eq!(said(&mut e, key(D::WordRight)), "b");
}

#[test]
fn a_letter_of_arabic_is_said_with_its_marks() {
    let mut e = reads("كَتّب", top(0, 0));
    /* Left goes on in the text. */
    assert_eq!(
        keys(&mut e, &[D::Left; 3]),
        ["ت, shadda", "ب", "end of paragraph"]
    );
    assert_eq!(keys(&mut e, &[D::Right; 3]), ["ب", "ت, shadda", "ك, fatha"]);
}

#[test]
fn ctrl_and_the_arrows_say_the_word() {
    let mut e = reads("one two\nthree", top(0, 0));
    assert_eq!(
        keys(&mut e, &[D::WordRight, D::WordRight, D::WordRight]),
        ["two", "end of paragraph", "three"]
    );
    assert_eq!(said(&mut e, key(D::WordLeft)), "end of paragraph");
    assert_eq!(said(&mut e, key(D::WordLeft)), "two");
    assert_eq!(said(&mut e, key(D::ParagraphDown)), "three");
    assert_eq!(said(&mut e, key(D::ParagraphUp)), "one two");
}

#[test]
fn up_and_down_say_the_line() {
    let mut e = reads("first line\n\nthird", top(0, 0));
    assert_eq!(
        keys(&mut e, &[D::Down, D::Down, D::Up, D::Up]),
        ["blank", "third", "blank", "first line"]
    );
    assert_eq!(said(&mut e, key(D::LineEnd)), "end of line, first line");
    assert_eq!(said(&mut e, key(D::LineHome)), "start of line, first line");
    assert_eq!(said(&mut e, key(D::DocEnd)), "end of the document, third");
    assert_eq!(
        said(&mut e, key(D::DocHome)),
        "start of the document, first line"
    );
    /* Of a long paragraph the line the caret is on, not all of it. */
    let long = "word ".repeat(200);
    let mut e = reads(&long, top(0, 0));
    let line = said(&mut e, key(D::Down));
    assert!(line.starts_with("word word") && line.len() < 200, "{line}");
}

#[test]
fn shift_says_what_was_selected_and_what_was_given_back() {
    let mut e = reads("Hello brave world\nsecond", top(0, 0));
    assert_eq!(said(&mut e, select(D::Right)), "capital H, selected");
    assert_eq!(
        said(&mut e, select(D::WordRight)),
        "ello , selected".replace(" ,", ",")
    );
    assert_eq!(said(&mut e, select(D::Left)), "space, unselected");
    /* Over the anchor to the other side. */
    let mut e = reads("Hello brave world\nsecond", top(0, 6));
    ok(&mut e, over(top(0, 6), top(0, 6)));
    told(&mut e);
    assert_eq!(said(&mut e, select(D::WordRight)), "brave, selected");
    assert_eq!(
        said(&mut e, select(D::LineHome)),
        "brave, unselected, Hello, selected"
    );
    assert_eq!(said(&mut e, key(D::Right)), "unselected, b");
    assert_eq!(
        said(&mut e, Command::SelectAll),
        "Hello brave world second, selected"
    );
    /* A long one is counted. */
    let long = vec!["word ".repeat(50); 30].join("\n");
    let mut e = reads(&long, top(0, 0));
    assert_eq!(said(&mut e, Command::SelectAll), "1500 words selected");
    assert_eq!(said(&mut e, select(D::Left)), "space, unselected");
}

#[test]
fn a_deletion_says_what_went() {
    let mut e = reads("Hello world\nnext", top(0, 0));
    let delete = |forward, by_word| Command::DeleteAtCaret { forward, by_word };
    assert_eq!(said(&mut e, delete(true, false)), "capital H, deleted");
    assert_eq!(said(&mut e, delete(true, true)), "ello, deleted");
    ok(&mut e, key(D::LineEnd));
    told(&mut e);
    assert_eq!(said(&mut e, delete(false, false)), "d, deleted");
    assert_eq!(said(&mut e, delete(true, false)), "paragraph mark, deleted");
    /* A typed letter is echoed by the screen reader itself. */
    assert_eq!(typed(&mut e, "x"), "");
    /* What Undo brings back is the line. */
    assert_eq!(said(&mut e, Command::Undo), "worlnext");
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    told(&mut e);
    ok(&mut e, key(D::LineHome));
    told(&mut e);
    let struck = said(&mut e, delete(true, false));
    assert_eq!(struck, "w, marked as deleted");
    assert_eq!(
        said(&mut e, key(D::LineHome)),
        "start of line, deleted, w, end of the change, orlnext"
    );
}

#[test]
fn a_heading_a_list_and_a_table_are_named_when_the_caret_comes_in() {
    let mut e = reads("one\nTitle\nfirst\nlast", top(1, 0));
    let id = Some("Heading2".to_string());
    ok(
        &mut e,
        Command::ApplyStyle {
            range: None,
            style_id: id,
        },
    );
    ok(&mut e, over(top(2, 0), top(2, 0)));
    let kind = bridge::ListKind::Bullet;
    ok(&mut e, Command::ToggleList { range: None, kind });
    listens(&mut e, top(0, 0));
    assert_eq!(
        keys(&mut e, &[D::Down, D::Down, D::Down]),
        ["heading 2, Title", "•, first", "out of the list, last"]
    );
    /* Inside, only the text. */
    ok(&mut e, over(top(1, 0), top(1, 0)));
    told(&mut e);
    assert_eq!(said(&mut e, key(D::Right)), "i");

    let mut e = reads("before\nafter", top(0, 0));
    let at = top(1, 0).path;
    let (rows, cols) = (2, 3);
    ok(&mut e, Command::InsertTable { at, rows, cols });
    for (row, col, text) in [(0, 0, "name"), (0, 1, "price")] {
        ok(&mut e, over(in_cell(row, col), in_cell(row, col)));
        typed(&mut e, text);
    }
    listens(&mut e, top(0, 0));
    assert_eq!(
        said(&mut e, key(D::Down)),
        "table with 2 rows and 3 columns, row 1, column 1, name"
    );
    assert_eq!(said(&mut e, key(D::Right)), "a");
    let next = said(&mut e, Command::TabKey { shift: false });
    assert_eq!(next, "row 1, column 2, price, selected");
    assert_eq!(
        said(&mut e, key(D::Down)),
        "row 2, column 2, unselected, blank"
    );
    assert_eq!(said(&mut e, key(D::Down)), "out of the table, after");
}

#[test]
fn links_changes_and_comments_are_named_where_they_begin_and_end() {
    let mut e = reads("a link b\nx new y\none two three", top(0, 0));
    ok(&mut e, over(top(0, 2), top(0, 6)));
    let url = "https://example.com/".into();
    let target = Some(bridge::LinkAddress::Url { url });
    ok(&mut e, Command::SetLink { target, text: None });
    ok(&mut e, over(top(2, 4), top(2, 7)));
    let (text, author) = ("why".into(), "me".into());
    let range = None;
    ok(
        &mut e,
        Command::InsertComment {
            range,
            text,
            author,
        },
    );
    listens(&mut e, top(0, 0));
    assert_eq!(keys(&mut e, &[D::Right, D::Right]), ["space", "link, l"]);
    assert_eq!(said(&mut e, key(D::WordRight)), "end of link, b");
    assert_eq!(
        said(&mut e, key(D::LineHome)),
        "start of line, a, link, link, end of link, b"
    );
    listens(&mut e, top(2, 0));
    assert_eq!(said(&mut e, key(D::WordRight)), "comment, two");
    assert_eq!(said(&mut e, key(D::WordRight)), "end of the comment, three");
    /* Somebody's insertion. */
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    ok(&mut e, over(top(1, 2), top(1, 2)));
    told(&mut e);
    assert_eq!(typed(&mut e, "very "), "");
    assert_eq!(
        said(&mut e, key(D::LineHome)),
        "start of line, x, inserted, very, end of the change, new y"
    );
}

#[test]
fn a_picture_and_a_note_are_said_as_what_they_are() {
    let mut e = reads("ab", top(0, 0));
    ok(&mut e, over(top(0, 1), top(0, 1)));
    let bytes = format_pdf::test_images::png_rgba(2, 2, &[200; 16]);
    let mime = "image/png".into();
    let (width, height) = (8, 8);
    let image = bridge::ImageBlob {
        bytes,
        mime,
        width,
        height,
    };
    let (fit, more) = (bridge::ImageFit::Original, Vec::new());
    ok(
        &mut e,
        Command::InsertImage {
            at: None,
            image,
            fit,
            more,
            pasted: false,
        },
    );
    let alt = Command::SetImageAltText {
        path: top(0, 0).path,
        at: 1,
        text: "A red fox".into(),
        decorative: false,
        story: Vec::new(),
    };
    ok(&mut e, alt);
    listens(&mut e, top(0, 0));
    assert_eq!(said(&mut e, key(D::Right)), "picture, A red fox");
    ok(&mut e, key(D::LineEnd));
    ok(&mut e, Command::InsertFootnote { at: None });
    ok(&mut e, Command::ExitHeaderFooter);
    listens(&mut e, top(0, 0));
    let line = said(&mut e, key(D::LineEnd));
    assert_eq!(
        line,
        "end of line, a, picture, A red fox, b, footnote reference"
    );
}

/// The words the engine has for a header or a note stand in front, in the
/// same message.
#[test]
fn a_header_and_a_note_are_named_in_the_one_message() {
    let mut e = reads("body text", top(0, 0));
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    let header = said(&mut e, enter);
    assert!(header.starts_with("Editing header"), "{header}");
    assert!(header.ends_with("blank"), "{header}");
    assert_eq!(typed(&mut e, "Top"), "");
    assert_eq!(said(&mut e, key(D::Left)), "p");
    let body = said(&mut e, Command::ExitHeaderFooter);
    assert_eq!(body, "Returned to document body, body text");
}

/// Hidden text is no letter, and what No Markup hides is not read.
#[test]
fn the_page_as_it_is_shown_is_what_is_read() {
    let mut e = reads("one two", top(0, 0));
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    ok(&mut e, over(top(0, 0), top(0, 4)));
    let (forward, by_word) = (true, false);
    ok(&mut e, Command::DeleteAtCaret { forward, by_word });
    listens(&mut e, top(0, 0));
    assert_eq!(
        said(&mut e, key(D::LineEnd)),
        "end of line, deleted, one, end of the change, two"
    );
    let view = bridge::MarkupView::NoMarkup;
    ok(&mut e, Command::SetMarkupView { view });
    told(&mut e);
    assert_eq!(said(&mut e, key(D::LineHome)), "start of line, two");
}

/// Document text and the engine's words travel apart: the shell translates
/// the words and names the language of the text.
#[test]
fn words_and_text_are_told_apart() {
    let mut e = reads("أهلا\nx", top(1, 0));
    ok(&mut e, key(D::Up));
    let [Event::Announcement { spoken, .. }] = &e.announcements()[..] else {
        panic!("one message");
    };
    let text = SpokenPart::Text {
        text: "أهلا".into(),
        languages: Vec::new(),
        goes_on: false,
    };
    assert_eq!(spoken[..], [text]);
    ok(&mut e, key(D::LineEnd));
    let [Event::Announcement { spoken, .. }] = &e.announcements()[..] else {
        panic!("one message");
    };
    let text = "end of line".into();
    assert_eq!(spoken[0], SpokenPart::Words { text });
}

/// A key in the middle of a long document: what it costs with the reading on
/// and off. `cargo test --release -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn profile_a_key_in_a_long_document() {
    let mut doc = DocumentTree::from_text("Heading");
    for i in 0..6_000 {
        let text = format!("Paragraph {i}: {}", "the quick brown fox ".repeat(12));
        doc.blocks
            .push_back(seeded_document(&text).blocks[0].clone());
    }
    let mut e = engine_with(doc);
    let place = top(3_000, 40);
    ok(&mut e, over(place.clone(), place.clone()));
    let mut times = Vec::new();
    for on in [false, true] {
        let passed = false;
        ok(&mut e, Command::SetCaretReading { on, passed });
        for d in [D::Right, D::Down, D::WordRight] {
            ok(&mut e, over(place.clone(), place.clone()));
            let start = std::time::Instant::now();
            for _ in 0..50 {
                ok(&mut e, key(d));
                told(&mut e);
            }
            times.push((on, d, start.elapsed().as_secs_f64() * 1000.0 / 50.0));
        }
    }
    println!("ms a key: {times:.2?}");
}
