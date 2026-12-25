//! Issue #1226 — a file with a checklist of Word for the web, ticked and not:
//! what the page, the mirror and an export make of it. What a tick is:
//! `engine::check_items`.

use super::*;
use crate::story_tab_tests::{apply, engine_with};

#[track_caller]
fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// The items of a checklist as Word writes them, `true` a ticked one.
fn file(items: &[(&str, bool)]) -> DocumentTree {
    const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let level = "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/>\
         <w:lvlText w:val=\"\u{F0A8}\"/><w:lvlJc w:val=\"left\"/>\
         <w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>\
         <w:rPr><w:rFonts w:ascii=\"Wingdings\" w:hAnsi=\"Wingdings\" w:hint=\"default\"/></w:rPr>\
         </w:lvl>";
    let numbering = format!(
        "<w:numbering {NS}><w:abstractNum w:abstractNumId=\"0\">{level}</w:abstractNum>\
         <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>"
    );
    let item = |(text, ticked): &(&str, bool)| {
        let look = match ticked {
            true => "<w:rPr><w:strike w:val=\"1\"/></w:rPr>",
            false => "",
        };
        format!(
            "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>{look}</w:pPr>\
             <w:r>{look}<w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let body: String = items.iter().map(item).collect();
    let bytes = format_docx::test_fixtures::list_document(&body, &numbering);
    format_docx::read_docx(&bytes).expect("a file").document
}

fn opened(items: &[(&str, bool)]) -> Engine {
    let mut e = engine_with(file(items));
    e.maybe_repaint_result().expect("a paint");
    e
}

/// The list items of the mirror: their sign, and what is said of the tick.
fn items(e: &Engine) -> Vec<(String, Option<bool>)> {
    let nodes = e.build_a11y_nodes();
    let of = |node: &bridge::A11yNode| match node {
        bridge::A11yNode::Paragraph(p) => p.list.as_ref().map(|l| (l.marker.clone(), l.checked)),
        _ => None,
    };
    nodes.iter().filter_map(of).collect()
}

/// What the page shows of the paragraphs: the sign, and whether they are paler.
fn shown(e: &Engine) -> Vec<(String, bool)> {
    let snap = e.layout_snapshot.borrow();
    let pages = &snap.as_ref().expect("a layout").pages;
    let blocks = pages.iter().flat_map(|p| p.blocks.iter());
    let sign = |p: &layout::ParagraphBox| p.marker.as_ref().map(|m| m.text.clone());
    blocks
        .filter_map(|b| b.as_paragraph())
        .map(|p| (sign(p).unwrap_or_default(), p.flow.ticked))
        .collect()
}

fn caret(e: &mut Engine, block: u32, offset: u32) {
    let at = bpos_top(block, offset);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    ok(e, Command::SetSelection { range, caret: at });
}

const TICKED: &str = "\u{2611}";
const EMPTY: &str = "\u{2610}";

#[test]
fn the_ticks_of_a_file_show_and_are_said() {
    let e = opened(&[("First", true), ("Second", false)]);
    let page = [(TICKED.to_string(), true), (EMPTY.to_string(), false)];
    assert_eq!(shown(&e), page);
    let said = [
        (TICKED.to_string(), Some(true)),
        (EMPTY.to_string(), Some(false)),
    ];
    assert_eq!(items(&e), said);
    let html = format_html::to_html(e.undo.current());
    for sign in [TICKED, EMPTY] {
        assert!(html.contains(&format!("&#39;{sign} &#39;")), "{html}");
    }
}

/// Enter behind a ticked item, and what is typed then, is as in Word: an empty
/// box and plain text.
#[test]
fn what_is_typed_behind_a_ticked_item_is_not_ticked() {
    let mut e = opened(&[("First", true)]);
    caret(&mut e, 0, 5);
    ok(&mut e, Command::SplitParagraph { at: None });
    let text = "new".to_string();
    ok(&mut e, Command::InsertText { at: None, text });
    let page = [(TICKED.to_string(), true), (EMPTY.to_string(), false)];
    assert_eq!(shown(&e), page);
    let doc = e.undo.current();
    let new = doc.blocks[1].as_paragraph().expect("the item");
    assert_eq!(new.text, "new");
    assert!(new.spans.iter().all(|run| run.style.strike != Some(true)));
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert_eq!(shown(&e), [(TICKED.to_string(), true)]);
}

/// The strike-through of a whole item is its tick: the page is the one laid out
/// in full, whatever was laid out before.
#[test]
fn no_old_picture_of_an_item_is_shown() {
    let mut e = opened(&[("same", true), ("same", false), ("last", false)]);
    for strike in [true, false, true] {
        ok(&mut e, Command::SelectAll);
        let attrs = TextAttrsPatch {
            strike: Some(strike),
            ..Default::default()
        };
        ok(&mut e, Command::ApplyFormatting { range: None, attrs });
        let mut full = engine_with(e.undo.current().clone());
        full.maybe_repaint_result().expect("a paint");
        assert_eq!(shown(&e), shown(&full), "strike: {strike}");
        let first = if strike { TICKED } else { EMPTY };
        assert_eq!(
            shown(&e)[..2],
            [(first.to_string(), strike), (first.to_string(), strike)]
        );
    }
}

/// A screen shows a ticked item paler, a PDF does not. Both have the box.
#[test]
fn only_the_screen_shows_it_paler() {
    let mut e = opened(&[("First", true), ("Second", false)]);
    let inks = {
        let snap = e.layout_snapshot.borrow();
        let page = &snap.as_ref().expect("a layout").pages[0];
        let scene = render::scene::build_single_page_scene(page);
        let ink = |cmd: &render::scene::DisplayCmd| match cmd {
            render::scene::DisplayCmd::DrawGlyphRun(run) => Some(format!("{:?}", run.paint)),
            _ => None,
        };
        let mut inks: Vec<String> = scene.cmds.iter().filter_map(ink).collect();
        inks.dedup();
        inks
    };
    assert_eq!(inks.len(), 2, "{inks:?}");
    let conformance = bridge::PdfConformance::Plain;
    let page_background = None;
    let evt = ok(
        &mut e,
        Command::ExportPdf {
            conformance,
            page_background,
        },
    );
    let Event::PdfExported { bytes, .. } = evt else {
        panic!("{evt:?}");
    };
    let streams = format_pdf::test_support::inflated_streams(&bytes);
    let page: String = streams
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .find(|s| s.contains(" Tf"))
        .expect("the page");
    let colours: std::collections::BTreeSet<&str> =
        page.lines().filter(|l| l.ends_with(" rg")).collect();
    assert!(colours.iter().all(|c| *c == "0 0 0 rg"), "{colours:?}");
}
