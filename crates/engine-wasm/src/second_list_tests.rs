//! Issues #1171 / #1218 — a second generated list in a document: one that
//! begins where the first ends, and one that is inserted below it.

use super::review_record_tests::{caret, open, parts, save, track};
use super::shared_page_tests::apply;
use super::*;
use format_docx::test_fixtures::settings_docx;

fn mark(kind: &str) -> String {
    format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>")
}

fn begin(code: &str) -> String {
    let code = format!("<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>");
    [&mark("begin"), &code, &mark("separate")]
        .map(String::as_str)
        .concat()
}

fn paragraph(style: &str, runs: &str) -> String {
    let style = match style {
        "" => String::new(),
        id => format!("<w:pPr><w:pStyle w:val=\"{id}\"/></w:pPr>"),
    };
    format!("<w:p>{style}{runs}</w:p>")
}

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn caption(text: &str) -> String {
    let number = [begin("SEQ Figure \\* ARABIC"), run("1"), mark("end")].concat();
    paragraph("Caption", &[run("Figure "), number, run(text)].concat())
}

/// The figures begin in the paragraph the contents end in.
fn meeting() -> Engine {
    let contents = begin("TOC \\o &quot;1-3&quot; \\h \\z \\u");
    let figures = begin("TOC \\h \\z \\c &quot;Figure&quot;");
    let body = [
        paragraph("", &[contents, run("Old")].concat()),
        paragraph("", &[mark("end"), figures, run("Figure 9: A")].concat()),
        paragraph("", &mark("end")),
        paragraph("Heading1", &run("First")),
        paragraph("Heading1", &run("Second")),
        caption(": Boats"),
    ];
    open(&settings_docx(&body.concat(), "", "", ""))
}

fn texts(e: &Engine) -> Vec<String> {
    let blocks = e.undo.current().blocks.iter();
    let blocks = blocks.filter_map(|b| b.as_paragraph());
    blocks.map(|p| p.text.clone()).collect()
}

/// The field characters of the saved lists, in order.
fn marks(e: &mut Engine) -> Vec<String> {
    let xml = &parts(&save(e))["word/document.xml"];
    let lists = xml.split(">First<").next().unwrap_or_default();
    let kinds = lists.split("w:fldCharType=\"").skip(1);
    kinds
        .filter_map(|s| Some(s.split_once('"')?.0.to_owned()))
        .collect()
}

fn selected(e: &Engine) -> (u32, u32) {
    let caret = &e.selection.as_ref().expect("a caret").caret;
    let bridge::PathStep::Block { idx } = caret.path.steps[0] else {
        panic!("{caret:?}")
    };
    (idx, caret.offset)
}

const PAIRS: [&str; 6] = ["begin", "separate", "end", "begin", "separate", "end"];

/// Typing there, F9 and a new list: each used to put one list into the other,
/// or end the engine.
#[test]
fn a_list_may_begin_where_another_one_ends() {
    let mut e = meeting();
    caret(&mut e, 1, 3);
    let text = "x".into();
    apply(&mut e, Command::InsertText { at: None, text });
    assert_eq!(texts(&e)[1], "Figxure 9: A");
    assert_eq!(marks(&mut e), PAIRS);

    apply(&mut e, Command::UpdateFields);
    let lines = ["First\t1", "Second\t1", "Figure 1: Boats\t1", ""];
    assert_eq!(texts(&e)[..4], lines);
    assert_eq!(selected(&e), (2, 0), "at the start of the list it was in");
    let doc = e.undo.current();
    let regions: Vec<_> = doc
        .toc_regions()
        .iter()
        .map(|r| (r.first, r.last))
        .collect();
    assert_eq!(regions, [(0, 2), (2, 3)]);
    let steps = e.undo.depth();
    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), steps, "up to date");
    apply(&mut e, Command::Undo);
    assert_eq!(texts(&e)[..2], ["Old", "Figxure 9: A"]);

    /* A third one right behind them. */
    let mut e = meeting();
    let at = Some(caret(&mut e, 2, 0));
    let switches = bridge::TocSwitches::default();
    apply(&mut e, Command::InsertToc { at, switches });
    let doc = e.undo.current();
    let regions: Vec<_> = doc
        .toc_regions()
        .iter()
        .map(|r| (r.first, r.last))
        .collect();
    assert_eq!(regions, [(0, 1), (1, 2), (3, 4)]);
    let lines = ["Old", "Figure 9: A", "", "First\t1", "Second\t1", "First"];
    assert_eq!(texts(&e)[..6], lines);
}

/// Contents of two headings, five more headings since, a caption at the end.
fn outgrown() -> Engine {
    let heading = |text: &str| paragraph("Heading1", &run(text));
    let mut body = vec![heading("One"), heading("Two"), run_in("Text")];
    body.push(caption(": Boats"));
    let mut e = open(&settings_docx(&body.concat(), "", "", ""));
    let at = Some(caret(&mut e, 0, 0));
    let switches = bridge::TocSwitches::default();
    apply(&mut e, Command::InsertToc { at, switches });
    assert_eq!(texts(&e)[..2], ["One\t1", "Two\t1"]);
    caret(&mut e, 4, 4);
    for n in 3..8 {
        apply(&mut e, Command::SplitParagraph { at: None });
        let text = format!("H{n}");
        apply(&mut e, Command::InsertText { at: None, text });
        let style_id = Some("Heading1".to_owned());
        let range = None;
        apply(&mut e, Command::ApplyStyle { range, style_id });
    }
    e
}

fn run_in(text: &str) -> String {
    paragraph("", &run(text))
}

#[test]
fn a_new_list_leaves_the_one_above_and_is_recorded_as_a_whole() {
    let list = Command::InsertTableOfFigures {
        label: "Figure".into(),
        with_number: true,
    };
    let switches = bridge::TocSwitches::default();
    let contents = Command::InsertToc { at: None, switches };
    let headings = 7;
    for (command, lines) in [(list, 1), (contents, headings)] {
        for review in [false, true] {
            let mut e = outgrown();
            let before = texts(&e);
            let steps = e.undo.depth();
            track(&mut e, review);
            /* In front of "Text": the new list stands above it. */
            caret(&mut e, 4, 0);
            apply(&mut e, command.clone());
            let now = texts(&e);
            assert_eq!(now[..4], before[..4], "the contents as they were");
            assert_eq!(now.len(), before.len() + lines);
            assert_eq!(selected(&e), (4 + lines as u32, 0), "{now:?}");
            assert_eq!(now[4 + lines], "Text");
            assert_eq!(e.undo.depth(), steps + 1);
            if review {
                let back = e.undo.current().resolve_all_revisions(false);
                let blocks = back.blocks.iter().filter_map(|b| b.as_paragraph());
                let back: Vec<_> = blocks.map(|p| p.text.clone()).collect();
                assert_eq!(back, before, "rejected");
            }
        }
    }
}

/// Right behind the closing mark of the contents, in front of the heading that
/// stands in the same paragraph.
#[test]
fn a_list_between_the_contents_and_a_heading_goes_with_a_rejection() {
    let contents = begin("TOC \\o &quot;1-3&quot; \\h \\z \\u");
    let body = [
        paragraph("", &[contents, run("Old")].concat()),
        paragraph("Heading1", &[mark("end"), run("First")].concat()),
        caption(": Boats"),
    ];
    let mut e = open(&settings_docx(&body.concat(), "", "", ""));
    /* The bookmark the list puts on the caption stays, as every one does that
    a list put on what it lists. */
    let above = |e: &mut Engine| {
        let xml = parts(&save(e))["word/document.xml"].clone();
        let (above, _) = xml.split_once("\"Caption\"").expect("the caption");
        above.to_owned()
    };
    let source = above(&mut e);
    let before = (texts(&e), e.undo.current().toc_regions());
    track(&mut e, true);
    caret(&mut e, 1, 0);
    let list = Command::InsertTableOfFigures {
        label: "Figure".into(),
        with_number: true,
    };
    apply(&mut e, list);
    let lines = ["Old", "", "Figure 1: Boats\t1", "First", "Figure 1: Boats"];
    assert_eq!(texts(&e), lines);
    let looks = |doc: &DocumentTree, b: u32| doc.nth_paragraph(b).and_then(|p| p.style_id.clone());
    let doc = e.undo.current();
    assert_eq!(
        (looks(doc, 1), looks(doc, 3)),
        (None, Some("Heading1".into()))
    );

    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!((texts(&e), e.undo.current().toc_regions()), before);
    assert_eq!(above(&mut e), source);
}
