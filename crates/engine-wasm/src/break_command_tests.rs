//! Issues #871 / #1041 — page and column breaks as the user makes them
//! (`Command::InsertPageBreak`, `Command::InsertColumnBreak`), and what
//! editing around a break character leaves of it. The layout behind a break
//! is `word_layout_tests` / `column_breaks`.

use super::*;
use format_docx::test_fixtures::settings_docx;

const PAGE: &str = "\u{c}";
const COLUMN: &str = "\u{e}";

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

fn run(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn engine(texts: &[&str]) -> Engine {
    let doc = DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()));
    let mut e = tests::test_engine_with_doc(doc);
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.scale = 1.0;
        cfg.base_scale = 1.0;
    }
    e
}

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let (start, end) = (bpos_top(from.0, from.1), bpos_top(to.0, to.1));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    run(e, Command::SetSelection { range, caret });
}

fn caret_to(e: &mut Engine, block: u32, offset: u32) {
    select(e, (block, offset), (block, offset));
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

fn page_break(e: &mut Engine) {
    run(e, Command::InsertPageBreak { at: None });
}

fn column_break(e: &mut Engine) {
    run(e, Command::InsertColumnBreak);
}

fn type_text(e: &mut Engine, text: &str) {
    let text = text.to_string();
    run(e, Command::InsertText { at: None, text });
}

fn delete(e: &mut Engine, forward: bool) {
    run(
        e,
        Command::DeleteAtCaret {
            forward,
            by_word: false,
        },
    );
}

fn paragraphs(e: &Engine) -> Vec<engine::Paragraph> {
    let blocks = &e.undo.current().blocks;
    blocks
        .iter()
        .filter_map(|b| b.as_paragraph().cloned())
        .collect()
}

fn texts(e: &Engine) -> Vec<String> {
    paragraphs(e).into_iter().map(|p| p.text).collect()
}

/// Every block of the layout as (page, x, y, source paragraph).
fn blocks(e: &Engine) -> Vec<(usize, f32, f32, u32)> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let mut out = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        for block in &page.blocks {
            let id = block.as_paragraph().expect("text").source_paragraph_id;
            out.push((i, block.origin().x, block.origin().y, id));
        }
    }
    out
}

/// The `.docx` whose body is `body`, on a page with two columns.
fn opened(body: &str) -> Engine {
    let sect = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" \
        w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" \
        w:gutter=\"0\"/><w:cols w:num=\"2\" w:space=\"720\"/></w:sectPr>";
    let bytes = settings_docx(body, sect, "", "");
    tests::test_engine_with_doc(format_docx::read_docx(&bytes).expect("read").document)
}

/// The paragraphs `from..=to`: into the last one, a range that only ends at its
/// start does not hold it (issue #901).
fn whole(from: u32, to: u32) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(from, 0),
        end: bpos_top(to, u32::from(from != to)),
    }
}

fn saved_xml(e: &mut Engine) -> String {
    use std::io::Read;
    let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
        panic!("saved");
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut part = zip.by_name("word/document.xml").expect("document");
    let mut xml = String::new();
    part.read_to_string(&mut xml).expect("utf-8");
    xml
}

/// Issue #1041 — Word's rule: the paragraph is split at the caret and a
/// paragraph with nothing but the break goes between the halves, also when one
/// of them is empty. The second half opens the next page, the caret at its
/// start. One undo step takes it back.
#[test]
fn a_page_break_is_a_paragraph_between_the_halves() {
    for (offset, head, tail) in [(0, "", "abcd"), (2, "ab", "cd"), (4, "abcd", "")] {
        let mut e = engine(&["abcd", "next"]);
        caret_to(&mut e, 0, offset);
        page_break(&mut e);
        let want = [head, PAGE, tail, "next"];
        assert_eq!(texts(&e), want, "at {offset}");
        assert_eq!(caret(&e), bpos_top(2, 0), "at {offset}");
        assert!(
            paragraphs(&e)
                .iter()
                .all(|p| !p.props.page_break_before_on())
        );
        let got = blocks(&e);
        let places: Vec<_> = got.iter().map(|b| (b.0, b.3)).collect();
        assert_eq!(places, [(0, 0), (0, 1), (1, 2), (1, 3)], "at {offset}");
        assert_eq!(got[2].2, 0.0, "nothing above the new page's text");

        run(&mut e, Command::Undo);
        assert_eq!(texts(&e), ["abcd", "next"]);
        assert_eq!(caret(&e), bpos_top(0, offset));
        assert!(!e.undo.can_undo());
        run(&mut e, Command::Redo);
        assert_eq!(texts(&e), want);
        assert_eq!(caret(&e), bpos_top(2, 0));
    }
    let mut e = engine(&[""]);
    page_break(&mut e);
    assert_eq!(texts(&e), ["", PAGE, ""]);
}

/// What is formatted on the new page leaves the old one alone, and the file
/// has the break where Word puts it.
#[test]
fn the_new_pages_paragraph_is_formatted_alone() {
    let mut e = engine(&["abcd"]);
    caret_to(&mut e, 0, 2);
    page_break(&mut e);
    let range = whole(2, 2);
    let align = BridgeAlignment::Center;
    run(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(range),
            align,
        },
    );
    let xml = saved_xml(&mut e);
    let paragraphs: Vec<_> = xml.split("</w:p>").collect();
    assert_eq!(paragraphs.len(), 4, "{xml}");
    assert!(paragraphs[0].contains(">ab<"), "{xml}");
    assert!(
        paragraphs[1].ends_with("<w:p><w:r><w:br w:type=\"page\"/></w:r>"),
        "{xml}"
    );
    assert!(paragraphs[2].contains("<w:jc w:val=\"center\"/>"), "{xml}");
    assert_eq!(xml.matches("<w:jc").count(), 1, "{xml}");
}

/// The halves are the ones Enter makes: a list goes on with the next number, a
/// heading's text stays a heading. The break's own paragraph has the spacing
/// of the text around it and nothing else: no style, no list, no alignment, no
/// indent, no character formatting.
#[test]
fn the_breaks_paragraph_has_the_spacing_only() {
    let spec = "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/>\
        <w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>\
        <w:spacing w:before=\"200\" w:after=\"400\"/><w:ind w:left=\"720\"/>\
        <w:jc w:val=\"center\"/><w:rPr><w:b/></w:rPr></w:pPr>\
        <w:r><w:rPr><w:b/><w:color w:val=\"C00000\"/></w:rPr><w:t>abcd</w:t></w:r></w:p>";
    let mut e = opened(spec);
    caret_to(&mut e, 0, 2);
    page_break(&mut e);
    let got = paragraphs(&e);
    assert_eq!(texts(&e), ["ab", PAGE, "cd"]);
    for half in [&got[0], &got[2]] {
        assert_eq!(half.style_id.as_deref(), Some("Heading1"));
        assert_eq!(half.props.alignment, Some(EngineAlignment::Center));
        assert!(half.list_item.is_some());
        assert_eq!(half.typing_style_at(1).bold, Some(true));
    }
    let line = &got[1];
    assert!(line.style_id.is_none() && line.list_item.is_none());
    let plain = engine::ParaProperties {
        spacing: got[0].direct_overrides.spacing,
        ..Default::default()
    };
    assert_eq!(line.direct_overrides, plain);
    assert_eq!(line.props.spacing.before_twips, 200);
    assert_eq!(line.props.spacing.after_twips, 400);
    assert_eq!(line.props.alignment, None);
    assert!(line.spans.iter().all(|r| r.style == SpanStyle::default()));
    assert_eq!(line.mark_style, None);

    let mut e = engine(&["abcd", "e"]);
    let range = whole(0, 1);
    let kind = bridge::ListKind::Number;
    run(
        &mut e,
        Command::ToggleList {
            range: Some(range),
            kind,
        },
    );
    caret_to(&mut e, 0, 2);
    page_break(&mut e);
    let got = paragraphs(&e);
    let marker = |i: usize| got[i].resolved_marker.clone();
    assert_eq!(
        [marker(0), marker(1), marker(2), marker(3)],
        [Some("1."), None, Some("2."), Some("3.")].map(|m: Option<&str>| m.map(str::to_owned)),
    );
}

/// A selection is replaced, also over several paragraphs; an explicit
/// position counts when nothing is selected.
#[test]
fn a_break_replaces_what_is_selected() {
    let mut e = engine(&["abcd", "efgh"]);
    select(&mut e, (0, 1), (1, 3));
    page_break(&mut e);
    assert_eq!(texts(&e), ["a", PAGE, "h"]);
    run(&mut e, Command::Undo);
    assert_eq!(texts(&e), ["abcd", "efgh"]);
    column_break(&mut e);
    assert_eq!(texts(&e), ["a\u{e}h"]);
    assert_eq!(caret(&e), bpos_top(0, 2));

    let mut e = engine(&["abcd", "efgh"]);
    caret_to(&mut e, 1, 0);
    let at = Some(bpos_top(0, 1));
    run(&mut e, Command::InsertPageBreak { at });
    assert_eq!(texts(&e), ["a", PAGE, "bcd", "efgh"]);
}

/// Issue #871 — a column break stays in its paragraph: the text behind it goes
/// on in the next column. Saved as the break it is, one undo step.
#[test]
fn a_column_break_goes_on_in_the_next_column() {
    let mut e = engine(&["abcd"]);
    run(
        &mut e,
        Command::SetColumns {
            at: None,
            count: 2,
            gutter_pt: 36.0,
            cols: Vec::new(),
            separator: None,
        },
    );
    caret_to(&mut e, 0, 2);
    column_break(&mut e);
    assert_eq!(texts(&e), ["ab\u{e}cd"]);
    assert_eq!(caret(&e), bpos_top(0, 3));
    let got = blocks(&e);
    assert_eq!(got.len(), 2);
    assert_eq!((got[0].0, got[1].0), (0, 0), "one page");
    assert!(got[1].1 > 200.0 && got[1].2 == 0.0, "{got:?}");
    assert!(
        e.pending_announcements
            .iter()
            .any(|(_, m)| m == "Column break inserted")
    );
    let xml = saved_xml(&mut e);
    assert_eq!(xml.matches("<w:br w:type=\"column\"/>").count(), 1, "{xml}");
    run(&mut e, Command::Undo);
    assert_eq!(texts(&e), ["abcd"]);
    assert_eq!(caret(&e), bpos_top(0, 2));
}

/// With review mode on a break is an insertion like typed text: accepting
/// keeps it, rejecting gives the paragraph back as it was.
#[test]
fn a_break_is_recorded_in_review_mode() {
    let broken = |cmd: Command| {
        let mut e = engine(&["abcd", "next"]);
        run(&mut e, Command::ToggleTrackChanges { enabled: true });
        caret_to(&mut e, 0, 2);
        run(&mut e, cmd);
        e
    };
    let original = saved_xml(&mut engine(&["abcd", "next"]));
    let page = || broken(Command::InsertPageBreak { at: None });
    let xml = saved_xml(&mut page());
    let line = xml.split("</w:p>").nth(1).expect("the break's paragraph");
    assert!(line.contains("<w:rPr><w:ins "), "its mark: {line}");
    let run_ins = line.rfind("<w:ins ").expect("an insertion");
    assert!(run_ins < line.find("<w:br w:type=\"page\"/>").expect("the break"));
    let mut e = page();
    run(&mut e, Command::AcceptAllRevisions);
    assert_eq!(texts(&e), ["ab", PAGE, "cd", "next"]);
    assert!(!saved_xml(&mut e).contains("<w:ins "));
    let mut e = page();
    run(&mut e, Command::RejectAllRevisions);
    assert_eq!(texts(&e), ["abcd", "next"]);
    assert_eq!(saved_xml(&mut e), original);

    let mut e = broken(Command::InsertColumnBreak);
    run(&mut e, Command::RejectAllRevisions);
    assert_eq!(saved_xml(&mut e), original);
}

/// A break in a table cell does nothing on Word's page (issue #256): none is
/// put there, and nothing else happens. Without a caret there is no place.
#[test]
fn a_cell_and_a_missing_caret_refuse_a_break() {
    let mut e = engine(&["intro"]);
    run(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
    let before = saved_xml(&mut e);
    let depth = e.undo.depth();
    assert_eq!(caret(&e).path.steps.len(), 3, "the caret is in the cell");
    for cmd in [
        Command::InsertPageBreak { at: None },
        Command::InsertColumnBreak,
    ] {
        let evt = apply(&mut e, cmd);
        let Event::Error { kind, .. } = &evt else {
            panic!("{evt:?}");
        };
        assert_eq!(*kind, Some(bridge::ErrorKind::InTableCell));
    }
    assert_eq!(e.undo.depth(), depth);
    assert_eq!(saved_xml(&mut e), before);

    e.selection = None;
    for cmd in [
        Command::InsertPageBreak { at: None },
        Command::InsertColumnBreak,
        Command::InsertSectionBreak {
            at: None,
            kind: bridge::SectionBreakKind::NextPage,
        },
    ] {
        let evt = apply(&mut e, cmd);
        let Event::Error { kind, .. } = &evt else {
            panic!("{evt:?}");
        };
        assert_eq!(*kind, Some(bridge::ErrorKind::NoSelection));
    }
}

/// A section break goes in front of what is selected and replaces nothing.
#[test]
fn a_section_break_goes_in_front_of_the_selection() {
    let mut e = engine(&["abcd", "efgh"]);
    select(&mut e, (1, 3), (0, 1));
    let kind = bridge::SectionBreakKind::NextPage;
    run(&mut e, Command::InsertSectionBreak { at: None, kind });
    assert_eq!(texts(&e), ["a", "bcd", "efgh"]);
    assert_eq!(caret(&e), bpos_top(1, 0));
}

/// Typing, Enter, Backspace and Delete beside a break leave it what it is;
/// Backspace and Delete take it as one character.
#[test]
fn editing_beside_a_break_keeps_it() {
    for br in [PAGE, COLUMN] {
        let text = format!("ab{br}cd");
        let typed = |offset: u32| {
            let mut e = engine(&[&text]);
            caret_to(&mut e, 0, offset);
            type_text(&mut e, "x");
            texts(&e).concat()
        };
        assert_eq!(typed(2), format!("abx{br}cd"));
        assert_eq!(typed(3), format!("ab{br}xcd"));
        let split = |offset: u32| {
            let mut e = engine(&[&text]);
            caret_to(&mut e, 0, offset);
            run(&mut e, Command::SplitParagraph { at: None });
            texts(&e)
        };
        assert_eq!(split(2), ["ab".to_string(), format!("{br}cd")]);
        assert_eq!(split(3), [format!("ab{br}"), "cd".to_string()]);
        /* Backspace at the start of the text behind the break joins the two
        paragraphs again and keeps it; the next one takes the break. */
        let mut e = engine(&[&format!("ab{br}"), "cd"]);
        caret_to(&mut e, 1, 0);
        delete(&mut e, false);
        assert_eq!(texts(&e), std::slice::from_ref(&text));
        assert_eq!(caret(&e), bpos_top(0, 3));
        delete(&mut e, false);
        assert_eq!(texts(&e), ["abcd"]);
        let mut e = engine(&[&text]);
        caret_to(&mut e, 0, 2);
        delete(&mut e, true);
        assert_eq!(texts(&e), ["abcd"]);
    }
}

/// A break is no letter: the words beside it are two, a drop cap does not take
/// it, a click behind the end of its line means the word in front of it.
#[test]
fn a_break_is_no_letter() {
    for br in [PAGE, COLUMN] {
        let text = format!("one{br}two");
        let e = engine(&[&text]);
        assert_eq!(e.undo.current().text_counts().words, 2, "{text:?}");
        let line = WordTarget::LineEnd { start: 0, end: 4 };
        assert_eq!(word_probe_offset(&text, line), 2);
        let e = engine(&[&format!("{br}one")]);
        let site = e.undo.current().drop_cap_site(&engine::BlockPath::top(0));
        assert!(site.is_none(), "{br:?}");
    }
}

/// Both breaks through the file and back.
#[test]
fn both_breaks_survive_the_file() {
    let mut e = opened("<w:p><w:r><w:t>abcdef</w:t></w:r></w:p>");
    caret_to(&mut e, 0, 2);
    column_break(&mut e);
    caret_to(&mut e, 0, 5);
    page_break(&mut e);
    let want = ["ab\u{e}cd", PAGE, "ef"];
    assert_eq!(texts(&e), want);
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("saved");
    };
    let back = format_docx::read_docx(&bytes).expect("read").document;
    assert_eq!(texts(&tests::test_engine_with_doc(back)), want);
}
