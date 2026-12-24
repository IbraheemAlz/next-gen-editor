//! Issue #921 — paragraphs sorted through `Engine::apply`: in the body, in a
//! cell and in a header, one undo step each, and what is refused.

use super::review_record_tests::{
    A4, assert_same_package, open, p, parts, save, struck_mark, track,
};
use super::table_delete_command_tests::{at, grid, select};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{
    ErrorKind, MarkupView, ParagraphSortKey, TableSortKind, TextFieldsReport, TextSeparator,
};
use format_docx::test_fixtures as fixtures;

const WHOLE: ParagraphSortKey = ParagraphSortKey {
    field: None,
    kind: TableSortKind::Text,
    descending: false,
};

fn docx(body: &str) -> Vec<u8> {
    fixtures::settings_docx(body, A4, "", "")
}

fn lines(texts: &[&str]) -> String {
    texts.iter().map(|t| p(t)).collect()
}

fn pos(block: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![BridgePathStep::Block { idx: block }],
        },
        offset,
    }
}

fn texts(e: &Engine) -> Vec<String> {
    e.with_selection_doc(|d| {
        let paragraphs = d.blocks.iter().filter_map(engine::Block::as_paragraph);
        paragraphs.map(|p| p.text.clone()).collect()
    })
}

fn sort(e: &mut Engine, keys: &[ParagraphSortKey], header: bool) -> Event {
    let command = Command::SortParagraphs {
        keys: keys.to_vec(),
        separator: TextSeparator::Tab,
        header,
    };
    apply(e, command)
}

fn refused(evt: Event) -> (ErrorKind, String) {
    let Event::Error { kind, message, .. } = evt else {
        panic!("not refused: {evt:?}");
    };
    (kind.expect("a typed refusal"), message)
}

#[test]
fn the_selected_paragraphs_are_sorted_in_one_step_and_stay_selected() {
    let source = docx(&lines(&["z", "cc", "a", "b", "y"]));
    let mut e = open(&source);
    let (before, depth) = (save(&mut e), e.undo.depth());
    /* Backwards, and into the middle of the last one. */
    select(&mut e, pos(3, 1), pos(1, 1));
    let evt = sort(&mut e, &[WHOLE], false);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(texts(&e), ["z", "a", "b", "cc", "y"]);
    assert_eq!(e.undo.depth(), depth + 1);
    let now = e.selection.as_ref().expect("a selection");
    assert_eq!((&now.anchor, &now.caret), (&pos(1, 0), &pos(3, 2)));

    /* In order already: no undo step. */
    sort(&mut e, &[WHOLE], false);
    assert_eq!(e.undo.depth(), depth + 1);

    let saved = save(&mut e);
    assert_eq!(texts(&open(&saved)), texts(&e));
    apply(&mut e, Command::Undo);
    assert_same_package(&parts(&before), &parts(&save(&mut e)), "after Undo");
}

#[test]
fn a_cell_and_a_header_are_sorted_by_themselves() {
    let cell = grid(2, 2).replacen(&p("r1c0"), &lines(&["c", "a", "b"]), 1);
    let mut e = open(&docx(&format!("{}{cell}{}", p("before"), p("after"))));
    let inside = |block: u32, offset: u32| {
        let mut here = at(1, 0, offset);
        here.path.steps[2] = BridgePathStep::Block { idx: block };
        here
    };
    select(&mut e, inside(0, 0), inside(2, 1));
    sort(&mut e, &[WHOLE], false);
    let text = e.undo.current().to_plain_text();
    assert!(text.contains("r0c0\tr0c1\na b c\tr1c1"), "{text}");

    let mut e = open(&fixtures::page_margins_docx(1440, 1440, 2, 0));
    let body = texts(&e);
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    apply(&mut e, Command::SelectAll);
    let text = "c\na\nb".to_owned();
    let evt = apply(&mut e, Command::PastePlain { text });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!(texts(&e), ["c", "a", "b"]);
    select(&mut e, pos(0, 0), pos(2, 1));
    let depth = e.undo.depth();
    sort(&mut e, &[WHOLE], false);
    assert!(e.story_active());
    assert_eq!(
        (texts(&e), e.undo.depth()),
        (vec!["a".into(), "b".into(), "c".into()], depth + 1)
    );
    apply(&mut e, Command::ExitHeaderFooter);
    assert_eq!(texts(&e), body);
}

#[test]
fn what_cannot_be_sorted_is_refused_in_words_and_stays_as_it_is() {
    let body = format!("{}{}{}", p("b"), grid(1, 1), p("a"));
    let mut e = open(&docx(&body));
    let depth = e.undo.depth();
    select(&mut e, pos(0, 0), pos(2, 1));
    let (kind, words) = refused(sort(&mut e, &[WHOLE], false));
    assert_eq!(kind, ErrorKind::UnsupportedHere);
    assert!(words.contains("with a table in it"), "{words}");
    let four = [WHOLE; 4];
    let (kind, _) = refused(sort(&mut e, &four, false));
    assert_eq!(kind, ErrorKind::InvalidArgument);
    assert_eq!(e.undo.depth(), depth);

    /* Paragraphs in another order: nobody could take it back. The rows of a
    table are recorded (`review_sort_tests`). */
    let mut e = open(&docx(&lines(&["b", "a"])));
    track(&mut e, true);
    let depth = e.undo.depth();
    select(&mut e, pos(0, 0), pos(1, 1));
    let (kind, _) = refused(sort(&mut e, &[WHOLE], false));
    assert_eq!(kind, ErrorKind::CannotTrackChange);
    assert_eq!(
        (texts(&e), e.undo.depth()),
        (vec!["b".into(), "a".into()], depth)
    );
}

#[test]
fn a_locked_control_refuses_and_one_around_several_stays_around_its_places() {
    let sdt = |lock: &str, inside: &str| {
        format!(
            "<w:sdt><w:sdtPr>{lock}<w:alias w:val=\"box\"/></w:sdtPr><w:sdtContent>{inside}\
             </w:sdtContent></w:sdt>"
        )
    };
    let locked = sdt("<w:lock w:val=\"sdtContentLocked\"/>", &p("a"));
    let mut e = open(&docx(&format!("{}{locked}{}", p("b"), p("c"))));
    let depth = e.undo.depth();
    select(&mut e, pos(0, 0), pos(1, 1));
    refused(sort(&mut e, &[WHOLE], false));
    assert_eq!(e.undo.depth(), depth);

    let around = sdt("", &lines(&["d", "a"]));
    let mut e = open(&docx(&format!("{}{around}{}", p("c"), p("b"))));
    select(&mut e, pos(0, 0), pos(3, 1));
    sort(&mut e, &[WHOLE], false);
    assert_eq!(texts(&e), ["a", "b", "c", "d"]);
    let xml = parts(&save(&mut e))["word/document.xml"].clone();
    let content = xml.split("<w:sdtContent>").nth(1).expect("the control");
    let content = content.split("</w:sdtContent>").next().unwrap();
    assert!(content.contains(">b<") && content.contains(">c<"), "{xml}");
    assert!(
        !content.contains(">a<") && !content.contains(">d<"),
        "{xml}"
    );
}

#[test]
fn the_fields_of_the_selected_paragraphs_are_counted() {
    let tab = "<w:p><w:r><w:t>x</w:t><w:tab/><w:t>1,2</w:t><w:tab/><w:t>z</w:t></w:r></w:p>";
    let mut e = open(&docx(&format!("{}{tab}{}", p("a;b;c;d"), p("last"))));
    let mut ask = |from, to, other| {
        select(&mut e, from, to);
        apply(&mut e, Command::GetTextFields { other })
    };
    let Event::TextFields { fields } = ask(pos(0, 0), pos(1, 2), Some(';')) else {
        panic!("no answer");
    };
    let expected = TextFieldsReport {
        paragraphs: 2,
        tabs: 3,
        commas: 2,
        other: Some(4),
    };
    assert_eq!(fields, Some(expected));
    let Event::TextFields { fields } = ask(pos(2, 1), pos(2, 1), None) else {
        panic!("no answer");
    };
    let one = TextFieldsReport {
        paragraphs: 1,
        tabs: 1,
        commas: 1,
        other: None,
    };
    assert_eq!(fields, Some(one));
}

/// Issue #1409 — a line of the page that is several paragraphs of the file,
/// whose marks are struck, is sorted as the one line it is.
#[test]
fn a_line_of_several_paragraphs_is_sorted_as_one() {
    let body = p("Title") + &struck_mark("Zebra ") + &p("apple") + &p("Mango");
    let sorted = |view, (from, to): (u32, u32), header| {
        let mut e = open(&docx(&body));
        let evt = apply(&mut e, Command::SetMarkupView { view });
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        select(&mut e, pos(from, 1), pos(to, 1));
        let evt = sort(&mut e, &[WHOLE], header);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        texts(&e)
    };
    let line = ["Title", "Mango", "Zebra ", "apple"];
    for view in [MarkupView::NoMarkup, MarkupView::SimpleMarkup] {
        assert_eq!(sorted(view, (1, 3), false), line, "{view:?}");
        /* From its second half on: the page has no such place to begin at. */
        assert_eq!(sorted(view, (2, 3), false), line, "{view:?}");
        assert_eq!(sorted(view, (0, 3), true), line, "{view:?}");
    }
    let all = ["Title", "apple", "Mango", "Zebra "];
    assert_eq!(sorted(MarkupView::AllMarkup, (1, 3), false), all);
}
