//! Issue #910 — "Show hidden text": what the page, the caret and the edits are
//! while it is on, and that nothing else learns of it. The text while it is off
//! is `hidden_view_tests`; edits under the switch are compared with a layout
//! made in full in `incremental_layout_tests`.

use super::*;
use crate::varied_documents::{Rng, With, nothing_hidden, varied_document};
use engine::{Block, NoteKind};
use render::scene::{DisplayCmd, build_single_page_scene};

const SECRET: &str = "SECRET";

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match Box::pin(fut).as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn run(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// The switch of the marks and the one of hidden text.
fn show(e: &mut Engine, enabled: bool, hidden_text: bool) -> Event {
    let names = Default::default();
    let marks = Command::SetFormattingMarks {
        enabled,
        names,
        hidden_text,
    };
    run(e, marks)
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
                style: SpanStyle {
                    vanish: Some(true),
                    ..Default::default()
                },
            });
        }
    }
    p
}

/// "AB", hidden "SECRET", "CD", and a line below it.
fn seam() -> DocumentTree {
    let line = runs(&[("AB", false), (SECRET, true), ("CD", false)]);
    DocumentTree::from_blocks([line, runs(&[("below", false)])].map(Block::Paragraph))
}

/// Laid out and painted, as the shell's first paint does it.
fn painted(doc: DocumentTree) -> Engine {
    let mut e = tests::test_engine_with_doc(doc);
    e.maybe_repaint_result().expect("a paint");
    e
}

fn read(body: &str) -> DocumentTree {
    let sect = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>";
    let bytes = format_docx::test_fixtures::settings_docx(body, sect, "", "");
    format_docx::read_docx(&bytes).expect("read").document
}

fn geometry(e: &Engine) -> String {
    format!("{:?}", e.document_geometry().expect("geometry"))
}

fn pages(e: &Engine) -> Vec<PageBox> {
    let snap = e.layout_snapshot.borrow();
    snap.as_ref().expect("a layout").pages.clone()
}

fn caret_to(e: &mut Engine, at: BridgeLogicalPos) {
    select(e, at.clone(), at);
}

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    run(e, Command::SetSelection { range, caret });
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

fn press(e: &mut Engine, direction: MoveDirection) -> u32 {
    let extend = false;
    run(e, Command::MoveCaret { direction, extend });
    caret(e).offset
}

fn type_text(e: &mut Engine, text: &str) {
    let text = text.to_string();
    run(e, Command::InsertText { at: None, text });
}

fn delete(e: &mut Engine, forward: bool, by_word: bool) {
    run(e, Command::DeleteAtCaret { forward, by_word });
}

/// The paragraphs of the body, what is hidden of them in brackets.
fn shape(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let paragraphs = doc.blocks.iter().filter_map(Block::as_paragraph);
    let show = |p: &engine::Paragraph| {
        let mut out = p.text.clone();
        for (lo, hi) in doc.hidden_text().ranges(p).iter().rev() {
            out.insert(*hi as usize, ']');
            out.insert(*lo as usize, '[');
        }
        out
    };
    paragraphs.map(show).collect()
}

fn mirror(e: &Engine) -> String {
    format!("{:?}", e.build_a11y_nodes())
}

/// The boxes of the pages, without the note each paragraph keeps of the text
/// it was made from: a field that counts the pages has its last number there,
/// or its new one (`field_layout`), whichever the page shows.
fn drawn(e: &Engine) -> String {
    let all = format!("{:?}", pages(e));
    let mut parts = all.split("ParagraphSource { text: ");
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |out, part| {
        out + part.split_once(", end: ").map_or(part, |(_, rest)| rest)
    })
}

/// The switch lays the page out as if nothing were hidden, and back again as
/// it was: boxes, caret stops, the numbers of the notes.
#[test]
fn the_page_is_the_one_where_nothing_is_hidden() {
    let mut other = 0;
    for seed in 0..4 {
        let doc = varied_document(&mut Rng::new(seed), 24, With::EVERYTHING);
        let bare = geometry(&painted(nothing_hidden(&doc)));
        let mut e = painted(doc);
        let (before, boxes) = (geometry(&e), drawn(&e));
        for (marks, text) in [(false, true), (true, false), (true, true)] {
            show(&mut e, marks, text);
            assert!(geometry(&e) == bare, "seed {seed}: {marks} {text}");
        }
        other += usize::from(before != bare);
        show(&mut e, false, false);
        assert!(geometry(&e) == before, "seed {seed}: off again");
        let now = drawn(&e);
        let at = boxes.bytes().zip(now.bytes()).position(|(a, b)| a != b);
        let at = at.unwrap_or(0);
        let there = now.get(at.saturating_sub(300)..at + 60);
        assert!(now == boxes, "seed {seed}: off again: {there:?}");
    }
    assert!(other > 1, "nothing was hidden");
}

/// Dots stand under the hidden letters and nowhere else; they go on from one
/// run to the next, and lie lower where the text has a line of its own.
#[test]
fn dots_stand_under_what_is_hidden() {
    let dots = |body: &str| -> Vec<kurbo::Rect> {
        let doc = read(body);
        let plain = painted(nothing_hidden(&doc));
        let mut e = painted(doc);
        show(&mut e, false, true);
        let scene = |e: &Engine| build_single_page_scene(&pages(e)[0]).cmds;
        let mut left = scene(&plain).into_iter().peekable();
        let mut out = Vec::new();
        for cmd in scene(&e) {
            match cmd {
                cmd if left.peek() == Some(&cmd) => drop(left.next()),
                DisplayCmd::FillRect { rect, .. } => out.push(rect),
                other => panic!("{other:?}"),
            }
        }
        assert!(left.next().is_none(), "something is not painted any more");
        out
    };
    let run = |props: &str, text: &str| {
        format!("<w:r><w:rPr>{props}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    };
    let line = |runs: [String; 3]| format!("<w:p>{}</w:p>", runs.concat());
    let hidden = "<w:vanish/>";
    assert!(dots(&line([run("", "a"), run("", "b"), run("", "c")])).is_empty());

    let one = dots(&line([run("", "ab "), run(hidden, SECRET), run("", "c")]));
    assert!(one.len() > 20, "{one:?}");
    /* In two runs of another look they are the same row. */
    let red = "<w:vanish/><w:color w:val=\"FF0000\"/>";
    let two = [run("", "ab "), run(hidden, "SEC"), run(red, "RET")];
    let two = dots(&line(two));
    let steps = |of: &[kurbo::Rect]| -> Vec<i64> {
        let pairs = of.windows(2);
        pairs.map(|w| (w[1].x0 - w[0].x0).round() as i64).collect()
    };
    assert!(steps(&two).iter().all(|s| *s == steps(&one)[0]), "{two:?}");

    let lined = "<w:u w:val=\"single\"/><w:vanish/>";
    let lined = dots(&line([run("", "ab "), run(lined, SECRET), run("", "c")]));
    assert_eq!(lined.len(), one.len());
    assert!(lined[0].y0 > one[0].y1, "below the line of the text");
}

/// The arrows stop at every letter, a click between two of them stays there,
/// and Backspace, Delete and Ctrl+Backspace take what they stand at.
#[test]
fn the_caret_walks_through_it() {
    let mut e = painted(seam());
    caret_to(&mut e, bpos_top(0, 1));
    assert_eq!(press(&mut e, MoveDirection::Right), 2);
    let past = press(&mut e, MoveDirection::Right);
    assert_eq!(past, 9, "over what does not show");

    show(&mut e, false, true);
    caret_to(&mut e, bpos_top(0, 1));
    let stops: Vec<u32> = (0..8)
        .map(|_| press(&mut e, MoveDirection::Right))
        .collect();
    assert_eq!(stops, [2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(press(&mut e, MoveDirection::Left), 8);

    delete(&mut e, false, false);
    assert_eq!(shape(&e)[0], "AB[SECRE]CD");
    caret_to(&mut e, bpos_top(0, 3));
    delete(&mut e, true, false);
    assert_eq!(shape(&e)[0], "AB[SCRE]CD");
    delete(&mut e, false, true);
    assert_eq!(shape(&e)[0], "[CRE]CD", "the word in front of the caret");
    for _ in 0..3 {
        run(&mut e, Command::Undo);
    }
    assert_eq!(shape(&e)[0], "AB[SECRET]CD");
}

/// A letter typed among hidden ones is one of them, one step to take back; at
/// its front it is the text's in front of it.
#[test]
fn what_is_typed_in_it_is_hidden() {
    let mut e = painted(seam());
    show(&mut e, false, true);
    for (at, typed) in [(5, "AB[SECxyRET]CD"), (8, "AB[SECRETxy]CD")] {
        caret_to(&mut e, bpos_top(0, at));
        type_text(&mut e, "x");
        type_text(&mut e, "y");
        assert_eq!(shape(&e)[0], typed);
        run(&mut e, Command::Undo);
        assert_eq!(shape(&e)[0], "AB[SECRET]CD");
    }
    caret_to(&mut e, bpos_top(0, 2));
    type_text(&mut e, "x");
    assert_eq!(shape(&e)[0], "ABx[SECRET]CD");
    run(&mut e, Command::Undo);

    /* Enter parts it, and the document is the one it was after one Undo. */
    caret_to(&mut e, bpos_top(0, 5));
    run(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(shape(&e), ["AB[SEC]", "[RET]CD", "below"]);
    assert_eq!(caret(&e), bpos_top(1, 0));
    run(&mut e, Command::Undo);
    assert_eq!(shape(&e), ["AB[SECRET]CD", "below"]);

    /* Off again: typing at the seam shows, as it always did. */
    caret_to(&mut e, bpos_top(0, 5));
    show(&mut e, false, false);
    type_text(&mut e, "z");
    let shown = shape(&e)[0].clone();
    assert!(shown.contains('z') && !shown.contains("zE"), "{shown}");
}

/// In a cell, a header, a footer, a note and a text box; a row and a whole
/// paragraph that took no room take some.
#[test]
fn it_shows_in_every_story() {
    let mut rng = Rng::new(5);
    let doc = varied_document(&mut rng, 40, With::EVERYTHING);
    /* All of it, the marks of the paragraphs and the rows with them. */
    let hidden = doc.map_paragraphs(&|p| {
        let mut p = p.clone();
        let mut spans = Vec::new();
        let mut at = 0;
        let end = p.text.len() as u32;
        let style = SpanStyle::default();
        let tail = engine::StyleRun {
            start: end,
            end,
            style: style.clone(),
        };
        for s in p.spans.drain(..).chain([tail]) {
            let (start, end, style) = (at, s.start, style.clone());
            at = s.end;
            spans.extend([engine::StyleRun { start, end, style }, s]);
        }
        spans.retain(|s| s.start < s.end);
        for s in &mut spans {
            s.style.vanish = Some(true);
        }
        p.spans = spans;
        p.mark_style.get_or_insert_default().vanish = Some(true);
        p
    });
    let bare = painted(nothing_hidden(&hidden));
    let mut e = painted(hidden);
    assert!(pages(&e).len() < pages(&bare).len());
    show(&mut e, false, true);
    assert!(geometry(&e) == geometry(&bare));
    let bands = |e: &Engine| -> Vec<(usize, usize)> {
        let count = |b: &Option<layout::HeaderFooterBox>| b.as_ref().map_or(0, |b| b.blocks.len());
        let pages = pages(e);
        pages
            .iter()
            .map(|p| (count(&p.header), count(&p.footer)))
            .collect()
    };
    assert_eq!(bands(&e), bands(&bare));
}

/// The number of a note in hidden text counts while the text shows, and a file
/// or a copy never knows it.
#[test]
fn a_hidden_note_counts_on_the_screen_only() {
    let mut e = painted(DocumentTree::from_text("one two three"));
    for at in [3, 7] {
        run(&mut e, Command::ExitHeaderFooter);
        let at = Some(bpos_top(0, at));
        run(&mut e, Command::InsertFootnote { at });
    }
    run(&mut e, Command::ExitHeaderFooter);
    let text = shape(&e)[0].clone();
    let at = text.find('\u{FFFC}').expect("a reference") as u32;
    select(&mut e, bpos_top(0, at), bpos_top(0, at + 3));
    let attrs = TextAttrsPatch {
        effects: Some(bridge::TextEffectsPatch {
            hidden: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    };
    run(&mut e, Command::ApplyFormatting { range: None, attrs });
    let numbers = |e: &Engine| -> Vec<String> {
        let mut out: Vec<String> = e
            .painted_note_markers(e.undo.current())
            .into_iter()
            .filter(|(n, _)| n.kind == NoteKind::Footnote)
            .map(|(_, marker)| marker)
            .collect();
        out.sort();
        out
    };
    assert_eq!(numbers(&e), ["1"]);
    let html = |e: &mut Engine| {
        let format = DocFormat::Html;
        match run(e, Command::SaveDocument { format }) {
            Event::DocumentSaved { bytes, .. } => String::from_utf8(bytes).expect("utf-8"),
            other => panic!("{other:?}"),
        }
    };
    let file = html(&mut e);
    show(&mut e, false, true);
    assert_eq!(numbers(&e), ["1", "2"]);
    assert_eq!(html(&mut e), file);
}

/// Nothing a user takes away has a letter of it: the PDF, the web page, the
/// plain text, a copy. The `.docx` is the one it was, and so are the numbers of
/// the document's words.
#[test]
fn nothing_that_leaves_the_editor_has_it() {
    let body = "<w:p><w:r><w:t xml:space=\"preserve\">seen </w:t></w:r><w:r><w:rPr><w:vanish/>\
        </w:rPr><w:t>SECRET</w:t></w:r></w:p><w:p><w:pPr><w:rPr><w:vanish/></w:rPr></w:pPr><w:r>\
        <w:rPr><w:vanish/></w:rPr><w:t>SECRET</w:t></w:r></w:p><w:tbl><w:tblGrid>\
        <w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:rPr><w:vanish/></w:rPr>\
        <w:t>SECRET</w:t></w:r><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>";
    let taken = |marks: bool, text: bool| -> Vec<Vec<u8>> {
        let mut e = painted(read(body));
        show(&mut e, marks, text);
        assert_eq!(mirror(&e).contains(SECRET), marks || text);
        run(&mut e, Command::SelectAll);
        let mut out = Vec::new();
        for conformance in [PdfConformance::A1b, PdfConformance::Ua1] {
            let page_background = None;
            let pdf = Command::ExportPdf {
                conformance,
                page_background,
            };
            match run(&mut e, pdf) {
                Event::PdfExported { bytes, .. } => out.push(bytes),
                other => panic!("{other:?}"),
            }
        }
        for format in [DocFormat::Html, DocFormat::PlainText, DocFormat::Docx] {
            match run(&mut e, Command::SaveDocument { format }) {
                Event::DocumentSaved { bytes, .. } => out.push(bytes),
                other => panic!("{other:?}"),
            }
        }
        let include_docx = Some(true);
        let copied = run(&mut e, Command::GetSelectionAsClipboard { include_docx });
        out.push(format!("{copied:?}").into_bytes());
        out.push(format!("{:?}", e.undo.current().text_counts()).into_bytes());
        out
    };
    let off = taken(false, false);
    let text = format_pdf::test_support::extracted_text(&off[0]).concat();
    assert!(text.contains("seen") && !text.contains(SECRET), "{text}");
    for (marks, text) in [(false, true), (true, false)] {
        for (i, (off, on)) in off.iter().zip(taken(marks, text)).enumerate() {
            assert!(*off == on, "{i} is another one with {marks} {text}");
        }
    }
}

/// The view is of the screen: no step to undo, no change to save, and there
/// through Undo, Redo, another document and a restored session.
#[test]
fn it_is_a_view() {
    let shown = |e: &Engine| mirror(e).contains(SECRET);
    let mut e = painted(seam());
    caret_to(&mut e, bpos_top(0, 0));
    type_text(&mut e, "a");
    let (seq, step) = (e.mutation_seq, e.undo.revision());
    let page = e.page_revision();
    show(&mut e, false, true);
    assert_eq!((e.mutation_seq, e.undo.revision()), (seq, step));
    assert!(e.page_revision() > page, "the mirror is read again");
    assert!(shown(&e));
    type_text(&mut e, "b");
    run(&mut e, Command::Undo);
    assert!(shown(&e) && !e.undo.can_undo(), "one step for both letters");
    run(&mut e, Command::Redo);
    assert!(shown(&e));

    let page = e.page_revision();
    show(&mut e, true, false);
    assert!(shown(&e));
    assert_eq!(e.page_revision(), page, "the marks show it too");
    show(&mut e, false, false);
    assert!(!shown(&e));
}

/// A document that hides nothing is not laid out again.
#[test]
fn it_costs_a_document_without_it_nothing() {
    let mut e = painted(DocumentTree::from_text("nothing here"));
    let page = e.page_revision();
    let kept = |e: &Engine| {
        e.layout_snapshot
            .borrow()
            .as_ref()
            .map(|s| s.pages.as_ptr())
    };
    let before = kept(&e);
    show(&mut e, false, true);
    assert_eq!(kept(&e), before);
    assert_eq!(e.page_revision(), page);
}

/// Find goes by what one sees.
#[test]
fn find_finds_it_while_it_shows() {
    let mut e = painted(seam());
    let find = |e: &mut Engine| {
        let query = bridge::FindQuery {
            text: SECRET.into(),
            ..Default::default()
        };
        let (first_row, rows) = (0, 10);
        let found = Command::Find {
            query,
            first_row,
            rows,
        };
        match run(e, found) {
            Event::FindResults { count, .. } => count,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(find(&mut e), 0);
    show(&mut e, false, true);
    assert_eq!(find(&mut e), 1);
}

/// In review mode a letter among hidden ones is a tracked one, and rejecting it
/// gives the text back as it was.
#[test]
fn it_is_reviewed_like_other_text() {
    let mut e = painted(seam());
    show(&mut e, false, true);
    let paragraph = |e: &Engine| {
        let p = e.undo.current().blocks[0].as_paragraph().cloned();
        let p = p.expect("a paragraph");
        (p.text, p.spans, p.mark_style, p.revisions)
    };
    let before = paragraph(&e);
    run(&mut e, Command::ToggleTrackChanges { enabled: true });
    caret_to(&mut e, bpos_top(0, 5));
    type_text(&mut e, "x");
    delete(&mut e, true, false);
    assert!(e.undo.current().has_revisions());
    assert_eq!(shape(&e)[0], "AB[SECxRET]CD");
    run(&mut e, Command::RejectAllRevisions);
    assert_eq!(shape(&e)[0], "AB[SECRET]CD");
    assert_eq!(paragraph(&e), before);
}

/// What was typed in hidden text went by the switch: a crash replays it the
/// same, from a snapshot made while it was on and from the rows of the log.
#[test]
fn a_crash_finds_the_edits_as_they_were() {
    let typing = |e: &mut Engine| -> Vec<Command> {
        let (mark, back) = (bpos_top(0, 5), bpos_top(0, 4));
        let step = |at: &BridgeLogicalPos| Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at.clone(),
        };
        let insert = |text: &str| Command::InsertText {
            at: None,
            text: text.into(),
        };
        let (forward, by_word) = (false, false);
        let rows = vec![
            step(&mark),
            insert("x"),
            step(&back),
            Command::DeleteAtCaret { forward, by_word },
            insert("y"),
        ];
        for cmd in &rows {
            run(e, cmd.clone());
        }
        rows
    };
    let marks = |hidden_text| Command::SetFormattingMarks {
        enabled: false,
        names: Default::default(),
        hidden_text,
    };
    for told_first in [true, false] {
        let mut live = painted(seam());
        let mut log = Vec::new();
        if told_first {
            run(&mut live, marks(true));
        }
        let snapshot = live.snapshot_bytes().expect("a snapshot");
        if !told_first {
            run(&mut live, marks(true));
            log.push(marks(true));
        }
        log.extend(typing(&mut live));
        assert_eq!(shape(&live)[0], "AB[SyCxRET]CD");
        log.push(marks(false));
        run(&mut live, marks(false));

        /* The engine after a crash has no font and no page yet. */
        let mut next = tests::test_engine_with_doc(DocumentTree::from_text(""));
        next.restore_from_bytes(&snapshot).expect("restored");
        next.layout_cfg = None;
        for cmd in log {
            block_on(next.apply(cmd));
        }
        assert_eq!(shape(&next), shape(&live), "told first: {told_first}");
        assert!(!next.format_marks.shows_hidden_text());
        assert!(!next.undo.stored().hidden_shown);
    }
}

/// Issue #1189 — a small text over a word can be hidden like any other: it comes
/// and goes with the view, and the word is laid out anew for it. Issue #1505 —
/// also where nothing else in the document is hidden.
#[test]
fn a_hidden_small_text_over_a_word_comes_with_the_view() {
    let word = "<w:p><w:r><w:ruby><w:rubyPr><w:hps w:val=\"20\"/></w:rubyPr>\
         <w:rt><w:r><w:rPr><w:vanish/></w:rPr><w:t>up</w:t></w:r></w:rt>\
         <w:rubyBase><w:r><w:t>WORD</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>";
    let more = "<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>hidden</w:t></w:r><w:r><w:t>seen</w:t></w:r></w:p>";
    for body in [word.to_owned(), format!("{word}{more}")] {
        let mut e = painted(read(&body));
        let small = |e: &Engine| match &pages(e)[0].blocks[0] {
            LayoutBlock::Paragraph(p) => p.lines[0].runs.guides().len(),
            LayoutBlock::Table(_) => unreachable!("a paragraph"),
        };
        assert_eq!(small(&e), 0);
        for shown in [true, false, true] {
            show(&mut e, shown, shown);
            assert_eq!(small(&e), usize::from(shown), "{shown}");
        }
    }
}

/// Whether the lines of the page have [`SECRET`] in them.
fn shows_the_secret(e: &Engine) -> bool {
    let lines = e.document_geometry().expect("geometry");
    let place = |byte| lines[0].slots.iter().find(|s| s.byte == byte).map(|s| s.x);
    place(2) != place(8) && place(4).is_some()
}

/// A page that shows changes another way than they are stored is made of the
/// stored document: the switch reaches that, and stays when the page goes.
#[test]
fn the_switch_works_in_every_view_of_the_changes() {
    use bridge::MarkupView::{AllMarkup, NoMarkup, Original};
    for view in [NoMarkup, Original] {
        let mut e = painted(seam());
        caret_to(&mut e, bpos_top(1, 0));
        run(&mut e, Command::ToggleTrackChanges { enabled: true });
        type_text(&mut e, "new ");
        run(&mut e, Command::SetMarkupView { view });
        for on in [true, false, true] {
            show(&mut e, on, on);
            assert_eq!(e.in_view(|e| shows_the_secret(e)), on, "{view:?}");
        }
        run(&mut e, Command::SetMarkupView { view: AllMarkup });
        assert!(shows_the_secret(&e), "{view:?}");
    }
}
