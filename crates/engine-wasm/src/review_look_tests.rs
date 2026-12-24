//! Issue #1110 — how a line looks that is typed, or parted, over struck text:
//! once every change is accepted, as the same keys leave it without review
//! mode; rejected, every line is set as it was.

use super::review_record_tests::{
    assert_reads_the_same, done, open, p, parts, save, track, without_unused_styles,
};
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::docx_with_styles;

const HEADING: &str = "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>\
                       <w:r><w:t xml:space=\"preserve\">Annual report</w:t></w:r></w:p>";
/* As Word writes it: the mark says the line's direction too. */
const ARABIC: &str = "<w:p><w:pPr><w:bidi/><w:rPr><w:rtl/></w:rPr></w:pPr><w:r><w:rPr><w:rtl/></w:rPr>\
                      <w:t xml:space=\"preserve\">\u{062A}\u{0642}\u{0631}\u{064A}\u{0631}</w:t></w:r></w:p>";
/* The heading's style says something of every kind the body's does not: none
of it may end up on a line itself. */
const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
                      <w:name w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"160\" \
                      w:line=\"278\" w:lineRule=\"auto\"/></w:pPr></w:style>\
                      <w:style w:type=\"paragraph\" w:styleId=\"Heading1\">\
                      <w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/>\
                      <w:next w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"360\" \
                      w:after=\"80\"/><w:ind w:left=\"240\"/></w:pPr>\
                      <w:rPr><w:b/><w:sz w:val=\"40\"/></w:rPr></w:style>";
const WORD: &str = "\u{0643}\u{0644}\u{0645}\u{0629} ";

/// The lines in the only cell of a table, a paragraph behind it.
pub(super) fn in_a_cell(lines: &[&str]) -> String {
    let table = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"9000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"9000\" \
         w:type=\"dxa\"/></w:tcPr>{}</w:tc></w:tr></w:tbl>",
        lines.concat()
    );
    table + &p("End")
}

type Place = (u32, u32);
type Keys<'a> = &'a dyn Fn(&mut Engine);

fn place(cell: bool, (block, offset): Place) -> BridgeLogicalPos {
    let mut at = bpos_top(if cell { 0 } else { block }, offset);
    if cell {
        at.path.steps.push(BridgePathStep::Cell { row: 0, col: 0 });
        at.path.steps.push(BridgePathStep::Block { idx: block });
    }
    at
}

pub(super) fn select(e: &mut Engine, cell: bool, from: Place, to: Place) {
    let (start, end) = (place(cell, from), place(cell, to));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    done(apply(e, Command::SetSelection { range, caret }));
}

fn typed(e: &mut Engine, text: &str) {
    let text = text.to_owned();
    done(apply(e, Command::InsertText { at: None, text }));
}

fn enter(e: &mut Engine) {
    done(apply(e, Command::SplitParagraph { at: None }));
}

fn delete(e: &mut Engine, forward: bool) {
    let by_word = false;
    done(apply(e, Command::DeleteAtCaret { forward, by_word }));
}

/// `keys` over the selection `from..to`, after `before` was made of the lines,
/// without and with review mode, in the body and in a cell.
#[track_caller]
fn check(lines: &[&str], before: Keys<'_>, places: (Place, Place), keys: Keys<'_>) {
    check_with(STYLES, lines, before, places, keys);
}

/// [`check`] of a document with the style definitions `styles`.
#[track_caller]
pub(super) fn check_with(
    styles: &str,
    lines: &[&str],
    before: Keys<'_>,
    (from, to): (Place, Place),
    keys: Keys<'_>,
) {
    for cell in [false, true] {
        let body = if cell {
            in_a_cell(lines)
        } else {
            lines.concat()
        };
        let mut e = open(&docx_with_styles(&body, styles));
        before(&mut e);
        let source = save(&mut e);
        let was = parts(&save(&mut open(&source)));

        let go = |e: &mut Engine| {
            select(e, cell, from, to);
            keys(e);
        };
        let mut plain = open(&source);
        go(&mut plain);
        let without = parts(&save(&mut plain));

        let mut e = open(&source);
        track(&mut e, true);
        go(&mut e);
        assert_eq!(e.undo.depth(), plain.undo.depth(), "as many steps");
        track(&mut e, false);
        let recorded = save(&mut e);
        for (mut e, how) in [(e, "as made"), (open(&recorded), "reopened")] {
            done(apply(&mut e, Command::RejectAllRevisions));
            let back = without_unused_styles(parts(&save(&mut e)), &was);
            assert_reads_the_same(&was, &back, &format!("rejected, {how}, cell: {cell}"));
            done(apply(&mut e, Command::Undo));
            done(apply(&mut e, Command::AcceptAllRevisions));
            let kept = parts(&save(&mut e));
            assert_reads_the_same(&without, &kept, &format!("accepted, {how}, cell: {cell}"));
        }
    }
}

pub(super) fn nothing(_: &mut Engine) {}

#[test]
fn text_over_whole_lines() {
    let lines = [HEADING, &p("some text"), &p("the end")];
    for to in [(1, 0), (1, 9), (2, 7)] {
        check(&lines, &nothing, ((0, 0), to), &|e| typed(e, "New"));
        check(&lines, &nothing, ((0, 0), to), &|e| {
            typed(e, "N");
            typed(e, "ew");
            enter(e);
            typed(e, "more");
        });
    }
    /* An English line over an Arabic one, and the other way round. */
    for (lines, to) in [
        ([&*p("an English line"), ARABIC, &*p("end")], (1, 0)),
        ([ARABIC, &*p("an English line"), &*p("end")], (1, 0)),
        ([&*p("an English line"), ARABIC, &*p("end")], (1, 10)),
    ] {
        check(&lines, &nothing, ((0, 0), to), &|e| typed(e, "alpha "));
        check(&lines, &nothing, ((0, 0), to), &|e| typed(e, WORD));
    }
    /* A heading and the start of the next line. */
    let lines = [HEADING, &p("some text")];
    check(&lines, &nothing, ((0, 0), (1, 5)), &|e| typed(e, WORD));
}

#[test]
fn a_list_item_over_its_line_end() {
    let lines = [&*p("plain"), &*p("one"), &*p("two"), &*p("plain")];
    let numbered = |cell: bool| {
        move |e: &mut Engine| {
            select(e, cell, (1, 0), (2, 3));
            let kind = bridge::ListKind::Number;
            done(apply(e, Command::ToggleList { range: None, kind }));
        }
    };
    /* `before` is made in the body only: in the cell nothing is a list. */
    let list = numbered(false);
    let before = |e: &mut Engine| {
        if e.undo.current().blocks[0].as_paragraph().is_some() {
            list(e);
        }
    };
    for (from, to) in [
        ((0, 0), (1, 0)),
        ((2, 0), (3, 0)),
        ((1, 0), (2, 0)),
        ((1, 0), (3, 2)),
    ] {
        check(&lines, &before, (from, to), &|e| typed(e, "x"));
        check(&lines, &before, (from, to), &enter);
    }
    /* The text of the plain line first, then a line break over its end. */
    check(&lines, &before, ((0, 0), (0, 5)), &|e| {
        delete(e, true);
        let caret = e.selection.clone().expect("a caret").caret;
        let mut next = caret.clone();
        let Some(BridgePathStep::Block { idx }) = next.path.steps.last_mut() else {
            panic!("a block");
        };
        (*idx, next.offset) = (*idx + 1, 0);
        let range = BridgeLogicalRange {
            start: caret,
            end: next.clone(),
        };
        done(apply(e, Command::SetSelection { range, caret: next }));
        typed(e, "\u{2028}");
    });
}

#[test]
fn enter_over_the_text_of_a_heading() {
    let lines = [&*p("Intro"), HEADING, &*p("text")];
    for (from, to) in [
        ((1, 0), (1, 13)),
        ((1, 0), (2, 0)),
        ((1, 0), (2, 4)),
        ((1, 6), (1, 13)),
        ((0, 2), (1, 13)),
        ((1, 6), (2, 1)),
        ((0, 2), (1, 6)),
    ] {
        check(&lines, &nothing, (from, to), &enter);
        check(&lines, &nothing, (from, to), &|e| {
            /* A cell takes no page break. */
            match e.undo.current().blocks[0].as_paragraph().is_some() {
                true => done(apply(e, Command::InsertPageBreak { at: None })),
                false => enter(e),
            }
        });
        check(&lines, &nothing, (from, to), &|e| {
            enter(e);
            typed(e, "x");
            enter(e);
        });
    }
    /* The words go one after the other, then Enter. */
    check(&lines, &nothing, ((1, 6), (1, 13)), &|e| {
        delete(e, false);
        enter(e);
        typed(e, WORD);
    });
}

#[test]
fn enter_from_one_line_into_the_next() {
    let ends = [
        [HEADING, &*p("Some text here")],
        [ARABIC, HEADING],
        [HEADING, ARABIC],
    ];
    for lines in &ends {
        for (from, to) in [((0, 6), (1, 4)), ((0, 6), (1, 10)), ((0, 0), (1, 4))] {
            check(lines, &nothing, (from, to), &enter);
            check(lines, &nothing, (from, to), &|e| typed(e, "x"));
        }
    }
}

/// Behind the end of a line that is struck stands the same paragraph.
#[test]
fn what_is_put_in_behind_a_struck_line_end() {
    let joined = |e: &mut Engine| {
        let caret = |e: &Engine| e.selection.clone().expect("a caret").caret;
        let second = caret(e);
        delete(e, false);
        let path = bridge_to_engine_path(second.path.clone());
        let parted = e.with_selection_doc(|d| {
            let line = d.paragraph_at_path(&path);
            line.is_some_and(|p| p.text.starts_with("some"))
        });
        let (at, offset) = if parted { (second, 5) } else { (caret(e), 18) };
        let at = BridgeLogicalPos { offset, ..at };
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        done(apply(e, Command::SetSelection { range, caret: at }));
    };
    let lines = [HEADING, &*p("some text"), &*p("the end")];
    let at = ((1, 0), (1, 0));
    let ways: [&dyn Fn(&mut Engine); 5] = [
        &enter,
        &|e| typed(e, "x"),
        &|e| pasted(e, "one\ntwo\nthree"),
        &|e| pasted_html(e, "<p>one</p><p>two</p>"),
        &|e| pasted_html(e, "<p style=\"text-align:center\">one</p>"),
    ];
    for way in ways {
        check(&lines, &nothing, at, &|e| {
            joined(e);
            way(e);
        });
    }
}

#[test]
fn a_line_joined_first_and_emptied_later() {
    let lines = [HEADING, &*p("text"), &*p("end")];
    check(&lines, &nothing, ((0, 13), (0, 13)), &|e| {
        delete(e, true);
        /* Behind the heading's words, on whichever side of its struck end. */
        let mut at = e.selection.clone().expect("a caret").caret;
        if let Some(BridgePathStep::Block { idx }) = at.path.steps.last_mut() {
            (*idx, at.offset) = (0, 13);
        }
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        done(apply(e, Command::SetSelection { range, caret: at }));
        for _ in 0..13 {
            delete(e, false);
        }
    });
    check(&lines, &nothing, ((0, 0), (0, 13)), &|e| {
        typed(e, "New");
        /* Delete goes over struck text letter by letter. */
        let struck = if e.tracking_changes { 13 } else { 0 };
        for _ in 0..=struck {
            delete(e, true);
        }
    });
}

fn pasted(e: &mut Engine, text: &str) {
    let text = text.to_owned();
    done(apply(e, Command::PastePlain { text }));
}

fn pasted_html(e: &mut Engine, html: &str) {
    let html = html.to_owned();
    done(apply(
        e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    ));
}

#[test]
fn a_paste_and_a_composition_go_the_same_way() {
    let lines = [HEADING, &*p("some text"), &*p("the end")];
    for to in [(0, 13), (1, 0), (1, 4)] {
        for from in [(0, 0), (0, 6)] {
            check(&lines, &nothing, (from, to), &|e| pasted(e, "one\ntwo"));
            for html in [
                "<p>new <b>words</b></p>",
                "<h1>new</h1><p style=\"text-align:center\">words</p>",
                "<p style=\"text-align:center\">a</p><p>b</p><h1>c</h1>",
            ] {
                check(&lines, &nothing, (from, to), &|e| pasted_html(e, html));
            }
        }
        check(&lines, &nothing, ((0, 0), to), &|e| {
            done(apply(e, Command::BeginComposition { at: None }));
            let text = "\u{0643}".to_owned();
            let target_range = None;
            done(apply(e, Command::UpdateComposition { text, target_range }));
            done(apply(e, Command::EndComposition { commit: true }));
        });
    }
}
