//! Issue #1261 — what the switch of the formatting marks does to a document
//! (nothing), what it paints beside the page, and that a break one sees goes
//! where one clicks. Where each mark stands is `layout`'s `format_marks_tests`.

use super::*;
use crate::varied_documents::{Rng, With, nothing_hidden, varied_document};
use format_docx::test_fixtures::{protected_text_docx, settings_docx};
use layout::BreakKind;
use render::scene::{DisplayCmd, DisplayList, build_marked_scene, build_single_page_scene};

const PAGE: &str = "\u{c}";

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

fn run(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn engine(texts: &[&str]) -> Engine {
    let doc = DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()));
    tests::test_engine_with_doc(doc)
}

/// The `.docx` with this body, on a page of `columns` columns.
fn opened(body: &str, columns: u32) -> Engine {
    let sect = format!(
        "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" \
         w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" \
         w:gutter=\"0\"/><w:cols w:num=\"{columns}\" w:space=\"720\"/></w:sectPr>"
    );
    let bytes = settings_docx(body, &sect, "", "");
    tests::test_engine_with_doc(format_docx::read_docx(&bytes).expect("read").document)
}

fn names() -> bridge::FormattingMarkNames {
    bridge::FormattingMarkNames {
        page: "Page Break".into(),
        column: "Column Break".into(),
        section_next_page: "Section Break (Next Page)".into(),
        section_continuous: "Section Break (Continuous)".into(),
        section_even_page: "Section Break (Even Page)".into(),
        section_odd_page: "Section Break (Odd Page)".into(),
    }
}

fn show(e: &mut Engine, enabled: bool) -> Event {
    let names = names();
    let hidden_text = false;
    let marks = Command::SetFormattingMarks {
        enabled,
        names,
        hidden_text,
    };
    run(e, marks)
}

fn caret_to(e: &mut Engine, block: u32, offset: u32) {
    let at = bpos_top(block, offset);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    run(e, Command::SetSelection { range, caret: at });
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

fn delete(e: &mut Engine) -> Event {
    let (forward, by_word) = (true, false);
    apply(e, Command::DeleteAtCaret { forward, by_word })
}

fn texts(e: &Engine) -> Vec<String> {
    let blocks = e.undo.current().blocks.iter();
    blocks
        .filter_map(|b| b.as_paragraph().map(|p| p.text.clone()))
        .collect()
}

fn saved(e: &mut Engine) -> Vec<u8> {
    match run(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

/// Every page laid out, with its name and its picture as the painter builds
/// both.
fn pictures(e: &Engine) -> Vec<(u64, DisplayList)> {
    let marks = e.shown_marks();
    let snap = e.layout_snapshot.borrow();
    let snap = snap.as_ref().expect("a layout");
    let pages = snap.pages.iter().zip(&snap.page_paths).zip(&snap.facts);
    pages
        .map(|((page, paths), facts)| {
            let sheet = marks.as_ref().map(|m| m.sheet(page, paths));
            let shown = marks.as_ref().zip(sheet.as_ref());
            let stamp = shown.map_or(facts.stamp, |(m, s)| m.stamp(facts.stamp, s));
            let page = std::slice::from_ref(page);
            (stamp, build_marked_scene(page, 0.0, sheet.as_slice()))
        })
        .collect()
}

/// What `marked` paints that `plain` does not: everything else is the same,
/// in the same order.
fn added(plain: &DisplayList, marked: &DisplayList) -> Vec<DisplayCmd> {
    let mut out = Vec::new();
    let mut plain = plain.cmds.iter().peekable();
    for cmd in &marked.cmds {
        if plain.peek() == Some(&cmd) {
            plain.next();
        } else {
            out.push(cmd.clone());
        }
    }
    assert!(plain.next().is_none(), "a command of the page is gone");
    assert!(
        out.iter()
            .all(|c| matches!(c, DisplayCmd::DrawPath { .. } | DisplayCmd::DrawGlyphRun(_)))
    );
    out
}

/// The kinds of the breaks that `page` names, in order.
fn section_ends(e: &Engine) -> Vec<Vec<BreakKind>> {
    let marks = e.shown_marks().expect("the marks are on");
    let snap = e.layout_snapshot.borrow();
    let snap = snap.as_ref().expect("a layout");
    let pages = snap.pages.iter().zip(&snap.page_paths);
    pages
        .map(|(page, paths)| {
            let sheet = marks.sheet(page, paths);
            sheet.sections.iter().map(|(_, k)| *k).collect()
        })
        .collect()
}

/// A point far behind the text of block `block`'s line `line`, on the side
/// where it ends, and the page it is on.
fn behind(e: &Engine, block: u32, line: usize) -> (u32, BridgePoint) {
    let geom = e.document_geometry().expect("geometry");
    let path = bpos_top(block, 0).path;
    let lines: Vec<_> = geom.iter().filter(|l| l.path == path).collect();
    let l = lines[line];
    let x = if l.rtl {
        l.hit_left + 3.0
    } else {
        l.hit_left + l.hit_width - 3.0
    };
    let y = l.y_top + l.height / 2.0;
    let tops = &e.last_paint_dims.page_tops;
    let page = tops.iter().rposition(|top| *top <= y).unwrap_or(0);
    let y = y - tops.get(page).copied().unwrap_or(0.0);
    (page as u32, BridgePoint { x, y })
}

fn click_behind(e: &mut Engine, block: u32, line: usize) {
    let (page, at) = behind(e, block, line);
    run(e, Command::PlaceCaretAtPoint { page, at });
}

/// Laid out and painted, as the shell's first paint does it.
fn painted(mut e: Engine) -> Engine {
    e.maybe_repaint_result().expect("a paint");
    e
}

#[test]
fn the_marks_move_nothing_and_stand_beside_everything_else() {
    let mut marked_pages = 0;
    for seed in 0..4 {
        let doc = varied_document(&mut Rng::new(seed), 24, With::EVERYTHING);
        /* Hidden text would show (`shown_hidden_tests`). */
        let doc = nothing_hidden(&doc);
        let mut e = painted(tests::test_engine_with_doc(doc));
        let before = pictures(&e);
        let geometry = format!("{:?}", e.document_geometry().expect("geometry"));
        let laid_out = e.layout_snapshot.borrow().as_ref().map(|s| s.pages.clone());

        show(&mut e, true);
        let after = pictures(&e);
        assert_eq!(before.len(), after.len());
        for ((name, plain), (other, marked)) in before.iter().zip(&after) {
            assert_ne!(name, other, "the page is painted again");
            assert_eq!(plain.degraded, marked.degraded);
            marked_pages += usize::from(!added(plain, marked).is_empty());
        }
        let now = e.layout_snapshot.borrow().as_ref().map(|s| s.pages.clone());
        assert!(laid_out == now, "nothing was laid out again");
        let moved = format!("{:?}", e.document_geometry().expect("geometry"));
        assert!(geometry == moved, "seed {seed}: no caret stop moved");

        show(&mut e, false);
        assert!(before == pictures(&e), "the page is the one it was");
        let snap = e.layout_snapshot.borrow();
        for (page, (_, plain)) in snap.as_ref().expect("a layout").pages.iter().zip(&before) {
            assert!(*plain == build_single_page_scene(page));
        }
    }
    assert!(marked_pages > 8);
}

/// Nothing a user takes away knows of the marks: the file, the PDF, the
/// clipboard, the exports, the undo steps.
#[test]
fn no_file_copy_or_export_has_a_mark() {
    let body = "<w:p><w:r><w:t xml:space=\"preserve\">two  words</w:t><w:tab/>\
        <w:t>tab</w:t><w:br/><w:t>line</w:t><w:br w:type=\"page\"/><w:t>next</w:t></w:r></w:p>\
        <w:p><w:pPr><w:sectPr><w:type w:val=\"nextPage\"/></w:sectPr></w:pPr></w:p>\
        <w:tbl><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r>\
        <w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>";
    let taken = |on: bool| -> Vec<Vec<u8>> {
        let mut e = painted(opened(body, 1));
        if on {
            show(&mut e, true);
            assert!(
                added(
                    &pictures(&painted(opened(body, 1)))[0].1,
                    &pictures(&e)[0].1
                )
                .len()
                    > 1
            );
        }
        assert!(!e.undo.can_undo());
        run(&mut e, Command::SelectAll);
        let mut out = Vec::new();
        let conformance = PdfConformance::A1b;
        match run(
            &mut e,
            Command::ExportPdf {
                conformance,
                page_background: None,
            },
        ) {
            Event::PdfExported { bytes, .. } => out.push(bytes),
            other => panic!("{other:?}"),
        }
        for format in [DocFormat::Docx, DocFormat::Html, DocFormat::PlainText] {
            match run(&mut e, Command::SaveDocument { format }) {
                Event::DocumentSaved { bytes, .. } => out.push(bytes),
                other => panic!("{other:?}"),
            }
        }
        let include_docx = Some(true);
        let copied = run(&mut e, Command::GetSelectionAsClipboard { include_docx });
        out.push(format!("{copied:?}").into_bytes());
        out
    };
    let (off, on) = (taken(false), taken(true));
    for (what, (off, on)) in ["pdf", "docx", "html", "txt", "copy"]
        .iter()
        .zip(off.iter().zip(&on))
    {
        assert!(off == on, "{what} is another one with the marks shown");
    }
}

/// The switch is no edit: it does not count as a change, and a word typed
/// around it stays one undo step.
#[test]
fn the_switch_is_no_edit() {
    let mut e = painted(engine(&["abc"]));
    caret_to(&mut e, 0, 3);
    let type_text = |e: &mut Engine, text: &str| {
        let text = text.to_string();
        run(e, Command::InsertText { at: None, text });
    };
    type_text(&mut e, "d");
    let seq = e.document_mutation_seq();
    show(&mut e, true);
    assert_eq!(e.document_mutation_seq(), seq);
    assert_eq!(caret(&e), bpos_top(0, 4));
    type_text(&mut e, "e");
    run(&mut e, Command::Undo);
    assert_eq!(texts(&e), ["abc"]);
    /* Another document keeps it: it is the screen's. */
    run(&mut e, Command::CloseDocument { defaults: None });
    assert!(e.shown_marks().is_some());
}

/// The start of the program tells the engine before it has a page.
#[test]
fn an_engine_without_a_page_takes_the_switch() {
    let mut e = engine(&["abc"]);
    e.layout_cfg = None;
    let names = names();
    let enabled = true;
    let hidden_text = false;
    let marks = Command::SetFormattingMarks {
        enabled,
        names,
        hidden_text,
    };
    let evt = apply(&mut e, marks);
    assert!(matches!(evt, Event::Pong), "{evt:?}");
    assert!(e.shown_marks().is_some());
}

/// A key paints the page it changes again, and no other one; a mark that is
/// another one gives its page another name.
#[test]
fn a_key_paints_its_own_page() {
    let mut e = painted(engine(&["one two", "three", "four", "five"]));
    for block in [1, 3] {
        caret_to(&mut e, block, 0);
        run(&mut e, Command::InsertPageBreak { at: None });
    }
    show(&mut e, true);
    e.maybe_repaint_result().expect("a paint");
    let stamps = |e: &Engine| -> Vec<u64> { pictures(e).into_iter().map(|p| p.0).collect() };
    let before = stamps(&e);
    assert_eq!(before.len(), 3);
    assert_eq!(before, stamps(&e), "the same page has the same name");
    caret_to(&mut e, 0, 7);
    let text = " x".to_string();
    run(&mut e, Command::InsertText { at: None, text });
    let after = stamps(&e);
    let same: Vec<bool> = before.iter().zip(&after).map(|(a, b)| a == b).collect();
    assert_eq!(same, [false, true, true]);

    let mut words = names();
    words.page = "Seitenumbruch".into();
    let marks = Command::SetFormattingMarks {
        enabled: true,
        names: words,
        hidden_text: false,
    };
    run(&mut e, marks);
    let renamed = stamps(&e);
    assert!(after.iter().zip(&renamed).all(|(a, b)| a != b));
}

#[test]
fn a_section_break_is_named_after_the_section_behind_it() {
    use bridge::SectionBreakKind as K;
    let kinds = [K::NextPage, K::Continuous, K::EvenPage, K::OddPage];
    let mut e = engine(&["a", "b", "c", "d", "e"]);
    for (block, kind) in kinds.into_iter().enumerate().rev() {
        let at = Some(bpos_top(block as u32, 1));
        run(&mut e, Command::InsertSectionBreak { at, kind });
    }
    show(&mut e, true);
    let ends: Vec<BreakKind> = section_ends(&e).into_iter().flatten().collect();
    assert_eq!(ends, BreakKind::ALL[2..], "and the last section has none");
}

/// The lines of letters the marks add to the first page.
fn names_on_first_page(e: &mut Engine) -> usize {
    show(e, false);
    let plain = pictures(e).remove(0).1;
    show(e, true);
    let marked = pictures(e).remove(0).1;
    let added = added(&plain, &marked);
    let is_name = |c: &&DisplayCmd| matches!(c, DisplayCmd::DrawGlyphRun(_));
    added.iter().filter(is_name).count()
}

/// Every kind of break in the middle of "eins" and "zwei", as a file has it or
/// as the editor makes it: a click behind the letters of its line and Delete.
#[test]
fn a_break_goes_where_one_clicks() {
    let run_of = |parts: &str| format!("<w:p><w:r>{parts}</w:r></w:p>");
    let around = |br: &str| run_of(&format!("<w:t>eins</w:t>{br}<w:t>zwei</w:t>"));
    let arabic = "<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>واحد</w:t>\
        <w:br w:type=\"page\"/><w:t>اثنان</w:t></w:r></w:p>";
    let cases: [(&str, String, usize, &str); 4] = [
        ("page", around("<w:br w:type=\"page\"/>"), 1, "einszwei"),
        ("column", around("<w:br w:type=\"column\"/>"), 1, "einszwei"),
        ("line", around("<w:br/>"), 0, "einszwei"),
        ("arabic page", arabic.to_string(), 1, "واحداثنان"),
    ];
    for (what, body, named, joined) in cases {
        let mut e = painted(opened(&body, 2));
        let before = texts(&e);
        assert_eq!(names_on_first_page(&mut e).min(1), named, "{what}");
        click_behind(&mut e, 0, 0);
        let first = joined.len()
            - before[0]
                .split(['\u{c}', '\u{e}', '\u{2028}'])
                .nth(1)
                .unwrap()
                .len();
        assert_eq!(
            caret(&e),
            bpos_top(0, first as u32),
            "{what}: in front of it"
        );
        assert!(!matches!(delete(&mut e), Event::Error { .. }));
        assert_eq!(texts(&e), [joined], "{what}");
        run(&mut e, Command::Undo);
        assert_eq!(texts(&e), before, "{what}: one step");
    }
}

/// A press that slips is a click. A drag out of the letters, or on to the next
/// line, takes the break in.
#[test]
fn a_drag_takes_the_break_in_and_a_click_that_slips_does_not() {
    let mut e = painted(opened(
        "<w:p><w:r><w:t>eins</w:t><w:br w:type=\"page\"/><w:t>zwei</w:t></w:r></w:p>",
        1,
    ));
    let drag = |e: &mut Engine, (page, at): (u32, BridgePoint)| {
        run(e, Command::ExtendSelectionToPoint { page, at });
        let s = e.selection.as_ref().expect("a selection");
        (s.anchor.offset, s.caret.offset)
    };
    click_behind(&mut e, 0, 0);
    let (page, mut at) = behind(&e, 0, 0);
    at.x -= 2.0;
    assert_eq!(drag(&mut e, (page, at)), (4, 4));
    caret_to(&mut e, 0, 1);
    assert_eq!(drag(&mut e, (page, at)), (1, 5));
    click_behind(&mut e, 0, 0);
    let next = behind(&e, 0, 1);
    assert_eq!(drag(&mut e, next), (4, 9));
}

/// The break the editor makes stands in a paragraph of its own; a section's is
/// the end of its paragraph.
#[test]
fn a_break_made_here_goes_where_one_clicks() {
    let mut e = painted(engine(&["eins", "zwei"]));
    show(&mut e, true);
    caret_to(&mut e, 0, 4);
    run(&mut e, Command::InsertPageBreak { at: None });
    let with_break = texts(&e);
    let at = with_break.iter().position(|t| t == PAGE).expect("a break") as u32;
    assert_eq!(e.last_paint_dims.page_count, 2);
    click_behind(&mut e, at, 0);
    assert_eq!(caret(&e), bpos_top(at, 0));
    assert!(!matches!(delete(&mut e), Event::Error { .. }));
    assert!(!texts(&e).iter().any(|t| t.contains(PAGE)));
    assert_eq!(e.last_paint_dims.page_count, 1);
    run(&mut e, Command::Undo);
    assert_eq!(texts(&e), with_break);

    use bridge::SectionBreakKind as K;
    for kind in [K::NextPage, K::Continuous, K::EvenPage, K::OddPage] {
        let mut e = painted(engine(&["eins", "zwei"]));
        show(&mut e, true);
        let at = Some(bpos_top(0, 4));
        run(&mut e, Command::InsertSectionBreak { at, kind });
        let sections = |e: &Engine| e.undo.current().effective_sections().len();
        assert_eq!(sections(&e), 2);
        let held = texts(&e);
        click_behind(&mut e, 0, 0);
        assert_eq!(caret(&e), bpos_top(0, 4), "{kind:?}");
        let evt = delete(&mut e);
        assert!(!matches!(evt, Event::Error { .. }), "{kind:?}: {evt:?}");
        assert_eq!(sections(&e), 1, "{kind:?}");
        run(&mut e, Command::Undo);
        assert_eq!((sections(&e), texts(&e)), (2, held), "{kind:?}: one step");
    }
}

/// With review mode on the break is marked deleted: rejecting brings back the
/// file as it was, accepting takes the break.
#[test]
fn a_break_deleted_in_review_mode_can_come_back() {
    let around = |br: &str| format!("<w:p><w:r><w:t>eins</w:t>{br}<w:t>zwei</w:t></w:r></w:p>");
    let section = "<w:p><w:pPr><w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:pPr>\
        <w:r><w:t>eins</w:t></w:r></w:p><w:p><w:r><w:t>zwei</w:t></w:r></w:p>";
    for (br, body, paragraphs) in [
        ("page", around("<w:br w:type=\"page\"/>"), 1),
        ("column", around("<w:br w:type=\"column\"/>"), 1),
        ("line", around("<w:br/>"), 1),
        ("section", section.to_string(), 2),
    ] {
        let deleted = || {
            let mut e = painted(opened(&body, 2));
            show(&mut e, true);
            run(&mut e, Command::ToggleTrackChanges { enabled: true });
            click_behind(&mut e, 0, 0);
            let evt = delete(&mut e);
            assert!(!matches!(evt, Event::Error { .. }), "{br}: {evt:?}");
            e
        };
        let original = saved(&mut painted(opened(&body, 2)));
        let mut e = deleted();
        assert_eq!(texts(&e).len(), paragraphs, "{br}");
        assert_ne!(saved(&mut e), original, "{br}: it is recorded");
        run(&mut e, Command::RejectAllRevisions);
        run(&mut e, Command::ToggleTrackChanges { enabled: false });
        let document = |bytes: &[u8]| {
            use std::io::Read;
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).expect("zip");
            let mut xml = String::new();
            let mut part = zip.by_name("word/document.xml").expect("document");
            part.read_to_string(&mut xml).expect("utf-8");
            xml
        };
        assert_eq!(document(&saved(&mut e)), document(&original), "{br}");
        let mut e = deleted();
        run(&mut e, Command::AcceptAllRevisions);
        assert_eq!(texts(&e), ["einszwei"], "{br}");
        assert_eq!(e.undo.current().effective_sections().len(), 1, "{br}");
    }
}

/// A protected document shows its marks and keeps its breaks.
#[test]
fn a_protected_document_shows_its_marks() {
    let doc = format_docx::read_docx(&protected_text_docx("readOnly")).expect("read");
    let mut e = painted(tests::test_engine_with_doc(doc.document));
    let plain = pictures(&e);
    show(&mut e, true);
    assert!(!added(&plain[0].1, &pictures(&e)[0].1).is_empty());
    let before = texts(&e);
    click_behind(&mut e, 0, 0);
    let evt = delete(&mut e);
    let Event::Error { kind, .. } = &evt else {
        panic!("{evt:?}");
    };
    assert_eq!(*kind, Some(bridge::ErrorKind::Protected));
    assert_eq!(texts(&e), before);
}

/// End stands in front of the break its line ends with, as it does in front of
/// a line break; Shift+End takes it in; behind it End stays. So do the steps
/// from line to line.
#[test]
fn the_keys_stop_in_front_of_a_page_break() {
    let page = "<w:p><w:r><w:t>eins</w:t><w:br w:type=\"page\"/><w:t>zwei</w:t></w:r></w:p>";
    let end = |e: &mut Engine, extend: bool| {
        let direction = MoveDirection::LineEnd;
        run(e, Command::MoveCaret { direction, extend });
        caret(e).offset
    };
    let mut e = painted(opened(page, 1));
    caret_to(&mut e, 0, 1);
    assert_eq!(end(&mut e, false), 4);
    assert_eq!(end(&mut e, false), 4);
    assert_eq!(end(&mut e, true), 5);
    let mut e = painted(engine(&[PAGE, "next"]));
    caret_to(&mut e, 0, 1);
    assert_eq!(end(&mut e, false), 1, "behind it already");

    let mut e = painted(engine(&["a long line of words", PAGE, "next"]));
    caret_to(&mut e, 0, 20);
    let down = |e: &mut Engine| {
        let (direction, extend) = (MoveDirection::Down, false);
        run(e, Command::MoveCaret { direction, extend });
        caret(e)
    };
    assert_eq!(down(&mut e), bpos_top(1, 0));
    assert_eq!(down(&mut e), bpos_top(2, 4));
}

/// The last paragraph of a cell ends the cell, in the table around it and in
/// the one inside; a drop cap has no mark of its own.
#[test]
fn a_cell_ends_with_its_last_paragraph() {
    let cell = |inner: &str| {
        format!(
            "<w:tbl><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc>{inner}\
             <w:p><w:r><w:t>last</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"
        )
    };
    let first = "<w:p><w:r><w:t>first</w:t></w:r></w:p>";
    let body = format!("{first}{}<w:p/>", cell(&format!("{first}{}", cell(first))));
    let e = painted(opened(&body, 1));
    fn walk(blocks: &[LayoutBlock], out: &mut Vec<bool>) {
        for block in blocks {
            match block {
                LayoutBlock::Paragraph(p) => out.push(p.flow.ends_cell),
                LayoutBlock::Table(t) => {
                    for cell in t.rows.iter().flat_map(|r| r.cells.iter()) {
                        walk(&cell.content, out);
                    }
                }
            }
        }
    }
    let mut ends = Vec::new();
    let snap = e.layout_snapshot.borrow();
    walk(&snap.as_ref().expect("a layout").pages[0].blocks, &mut ends);
    assert_eq!(ends, [false, false, false, true, true, false]);
}
