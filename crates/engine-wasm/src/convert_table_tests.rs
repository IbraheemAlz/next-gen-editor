//! Issue #920 — text made a table and a table made text through
//! `Engine::apply`: in the body, in a cell and in a header, one undo step
//! each, what is selected afterwards, and what is refused.

use super::review_record_tests::{A4, assert_same_package, open, p, parts, save, track};
use super::table_delete_command_tests::{at, grid, select};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{ErrorKind, TextSeparator};
use format_docx::test_fixtures as fixtures;

const TAB: TextSeparator = TextSeparator::Tab;

fn docx(body: &str) -> Vec<u8> {
    fixtures::settings_docx(body, A4, "", "")
}

/// A paragraph of fields with tabs between them, as Word writes one.
fn line(fields: &[&str]) -> String {
    let fields: Vec<String> = fields.iter().map(|f| format!("<w:t>{f}</w:t>")).collect();
    format!("<w:p><w:r>{}</w:r></w:p>", fields.join("<w:tab/>"))
}

fn pos(block: u32, offset: u32) -> BridgeLogicalPos {
    bpos_top(block, offset)
}

/// The blocks the selection addresses, a table as its rows in brackets.
fn shown(e: &Engine) -> Vec<String> {
    fn cell(c: &engine::TableCell) -> String {
        c.blocks.iter().map(block).collect::<Vec<_>>().join(";")
    }
    fn block(b: &engine::Block) -> String {
        match b {
            engine::Block::Paragraph(p) => p.text.clone(),
            engine::Block::Table(t) => {
                let row = |r: &engine::TableRow| {
                    let cells: Vec<String> = r.cells.iter().map(cell).collect();
                    cells.join("|")
                };
                let rows: Vec<String> = t.rows.iter().map(row).collect();
                format!("[{}]", rows.join(" / "))
            }
        }
    }
    e.with_selection_doc(|d| d.blocks.iter().map(block).collect())
}

fn to_table(e: &mut Engine, separator: TextSeparator, columns: u32) -> Event {
    apply(e, Command::ConvertTextToTable { separator, columns })
}

fn to_text(e: &mut Engine, separator: TextSeparator) -> Event {
    apply(e, Command::ConvertTableToText { separator })
}

#[track_caller]
fn refused(evt: Event) -> (ErrorKind, String) {
    let Event::Error { kind, message, .. } = evt else {
        panic!("not refused: {evt:?}");
    };
    (kind.expect("a typed refusal"), message)
}

fn enter_header(e: &mut Engine) {
    let area = bridge::HeaderFooterArea::Header;
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    let evt = apply(e, enter);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

#[test]
fn the_selected_lines_become_a_table_in_one_step_and_it_is_selected() {
    let source = docx(&format!(
        "{}{}{}{}",
        p("before"),
        line(&["a", "b", "c"]),
        line(&["d"]),
        p("after")
    ));
    let mut e = open(&source);
    let (before, depth) = (save(&mut e), e.undo.depth());
    /* Backwards, from the start of the line behind them. */
    select(&mut e, pos(3, 0), pos(1, 2));
    let evt = to_table(&mut e, TAB, 3);
    let Event::SelectionChanged {
        selection_kind,
        can_undo: true,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    assert_eq!(shown(&e), ["before", "[a|b|c / d||]", "after"]);
    assert_eq!(e.undo.depth(), depth + 1);
    let whole = SelectionKind::TableCells {
        table_path: BridgeBlockPath {
            steps: vec![BridgePathStep::Block { idx: 1 }],
        },
        from_row: 0,
        from_col: 0,
        to_row: 1,
        to_col: 2,
    };
    assert_eq!(selection_kind, whole);

    let saved = save(&mut e);
    let reopened = open(&saved);
    assert_eq!(shown(&reopened), shown(&e));
    assert_same_package(&parts(&saved), &parts(&save(&mut open(&saved))), "saved");

    /* The table tools have it at once: text again, and one step each. */
    to_text(&mut e, TAB);
    assert_eq!(shown(&e), ["before", "a\tb\tc", "d\t\t", "after"]);
    let now = e.selection.as_ref().expect("a selection");
    assert_eq!((&now.anchor, &now.caret), (&pos(1, 0), &pos(2, 3)));
    assert_eq!(now.kind, SelectionKind::Linear);
    assert_eq!(e.undo.depth(), depth + 2);
    apply(&mut e, Command::Undo);
    assert_eq!(shown(&e), shown(&reopened));
    apply(&mut e, Command::Undo);
    assert_same_package(&parts(&before), &parts(&save(&mut e)), "after Undo");
}

#[test]
fn the_selected_rows_become_text_and_with_a_caret_all_of_them() {
    let source = docx(&format!("{}{}{}", p("x"), grid(4, 2), p("y")));
    let mut e = open(&source);
    /* A rectangle over two rows stands for the rows, whole. */
    select(&mut e, at(1, 1, 0), at(2, 1, 4));
    to_text(&mut e, TextSeparator::Other { character: ';' });
    let rows = [
        "x",
        "[r0c0|r0c1]",
        "r1c0;r1c1",
        "r2c0;r2c1",
        "[r3c0|r3c1]",
        "y",
    ];
    assert_eq!(shown(&e), rows);
    let saved = save(&mut e);
    assert_eq!(shown(&open(&saved)), rows);
    apply(&mut e, Command::Undo);

    for (start, end) in [(at(1, 1, 2), at(1, 1, 2)), (at(1, 1, 0), at(1, 1, 4))] {
        select(&mut e, start, end);
        to_text(&mut e, TextSeparator::Paragraph);
        assert_eq!(shown(&e).len(), 10);
        assert_eq!(shown(&e)[1..3], ["r0c0", "r0c1"]);
        apply(&mut e, Command::Undo);
    }
}

#[test]
fn text_in_a_cell_and_in_a_header_is_converted_where_it_is() {
    let cell = grid(1, 2).replacen(&p("r0c1"), &line(&["a", "b"]), 1);
    let mut e = open(&docx(&format!("{}{cell}{}", p("before"), p("after"))));
    select(&mut e, at(0, 1, 0), at(0, 1, 3));
    to_table(&mut e, TAB, 2);
    assert_eq!(shown(&e), ["before", "[r0c0|[a|b];]", "after"]);
    let saved = save(&mut e);
    assert_eq!(shown(&open(&saved)), shown(&e));
    /* The caret is in the inner one, and only that goes. */
    to_text(&mut e, TextSeparator::Comma);
    assert_eq!(shown(&e), ["before", "[r0c0|a,b;]", "after"]);

    let mut e = open(&fixtures::page_margins_docx(1440, 1440, 2, 0));
    let body = shown(&e);
    enter_header(&mut e);
    apply(&mut e, Command::SelectAll);
    let text = "a,b\nc,d".to_owned();
    apply(&mut e, Command::PastePlain { text });
    apply(&mut e, Command::SelectAll);
    let depth = e.undo.depth();
    to_table(&mut e, TextSeparator::Comma, 2);
    assert!(e.story_active());
    assert_eq!(shown(&e), ["[a|b / c|d]", ""]);
    assert_eq!(e.undo.depth(), depth + 1);
    let saved = parts(&save(&mut e));
    assert!(saved["word/styles.xml"].contains("w:styleId=\"TableGrid\""));
    to_text(&mut e, TAB);
    assert_eq!(shown(&e), ["a\tb", "c\td", ""]);
    apply(&mut e, Command::ExitHeaderFooter);
    assert_eq!(shown(&e), body);
}

/// Right-to-left text makes a table that begins on the right.
#[test]
fn a_right_to_left_line_makes_a_right_to_left_table() {
    let rtl = line(&["ا", "ب"]).replacen("<w:p>", "<w:p><w:pPr><w:bidi/></w:pPr>", 1);
    let mut e = open(&docx(&format!("{rtl}{}", p("y"))));
    select(&mut e, pos(0, 0), pos(0, 5));
    to_table(&mut e, TAB, 2);
    let bidi = e.with_selection_doc(|d| {
        let t = d.blocks[0].as_table().expect("a table");
        t.props.bidi_visual
    });
    assert!(bidi);
    let xml = parts(&save(&mut e))["word/document.xml"].clone();
    assert!(xml.contains("<w:bidiVisual/>"), "{xml}");
}

#[test]
fn what_cannot_be_converted_is_refused_in_words_and_stays_as_it_is() {
    let body = format!("{}{}{}", line(&["b", "c"]), grid(2, 2), p("a"));
    let mut e = open(&docx(&body));
    let (before, depth) = (shown(&e), e.undo.depth());
    select(&mut e, pos(0, 0), pos(2, 1));
    let (kind, words) = refused(to_table(&mut e, TAB, 2));
    assert_eq!(kind, ErrorKind::UnsupportedHere);
    assert!(words.contains("with a table in it"), "{words}");
    select(&mut e, pos(0, 0), pos(0, 3));
    for columns in [0, 64, u32::MAX] {
        let (kind, _) = refused(to_table(&mut e, TAB, columns));
        assert_eq!(kind, ErrorKind::OutOfRange, "{columns}");
    }
    let line_break = TextSeparator::Other { character: '\n' };
    let (kind, _) = refused(to_table(&mut e, line_break, 2));
    assert_eq!(kind, ErrorKind::InvalidArgument);
    let (kind, _) = refused(to_text(&mut e, TAB));
    assert_eq!(kind, ErrorKind::NoSuchTarget);

    /* In review mode nothing could record it. */
    track(&mut e, true);
    let (kind, _) = refused(to_table(&mut e, TAB, 2));
    assert_eq!(kind, ErrorKind::CannotTrackChange);
    select(&mut e, at(0, 0, 0), at(0, 0, 0));
    let (kind, _) = refused(to_text(&mut e, TAB));
    assert_eq!(kind, ErrorKind::CannotTrackChange);
    track(&mut e, false);
    assert_eq!((shown(&e), e.undo.depth()), (before, depth));

    /* Rows that are tracked changes themselves. */
    track(&mut e, true);
    let axis = bridge::TableAxis::Rows;
    apply(&mut e, Command::DeleteTableSelection { axis });
    track(&mut e, false);
    select(&mut e, at(0, 0, 0), at(1, 1, 0));
    let (kind, words) = refused(to_text(&mut e, TAB));
    assert_eq!(kind, ErrorKind::UnsupportedHere);
    assert!(words.contains("accept or reject"), "{words}");
    select(&mut e, at(1, 0, 0), at(1, 1, 0));
    to_text(&mut e, TAB);
    assert_eq!(shown(&e)[2], "r1c0\tr1c1");
}

#[test]
fn a_table_is_never_nested_deeper_than_it_is_laid_out() {
    let mut e = open(&docx(&format!("{}{}", line(&["a", "b"]), p("y"))));
    let mut here = pos(0, 0);
    for level in 1..=MAX_TABLE_LAYOUT_DEPTH + 1 {
        let mut end = here.clone();
        end.offset = 1;
        select(&mut e, here.clone(), end);
        let depth = e.undo.depth();
        let evt = to_table(&mut e, TAB, 1);
        if level > MAX_TABLE_LAYOUT_DEPTH {
            assert_eq!(refused(evt).0, ErrorKind::OutOfRange);
            assert_eq!(e.undo.depth(), depth);
        } else {
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
            let first = BridgePathStep::Cell { row: 0, col: 0 };
            here.path.steps.push(first);
            here.path.steps.push(BridgePathStep::Block { idx: 0 });
        }
    }
}

#[test]
fn a_locked_control_refuses_and_one_around_the_text_holds_the_table() {
    let sdt = |lock: &str, inside: &str| {
        format!(
            "<w:sdt><w:sdtPr>{lock}<w:alias w:val=\"box\"/></w:sdtPr><w:sdtContent>{inside}\
             </w:sdtContent></w:sdt>"
        )
    };
    let two = format!("{}{}", line(&["a", "b"]), line(&["c", "d"]));
    let locked = sdt("<w:lock w:val=\"sdtContentLocked\"/>", &two);
    let mut e = open(&docx(&format!("{locked}{}", p("y"))));
    let depth = e.undo.depth();
    select(&mut e, pos(0, 0), pos(1, 3));
    let (kind, _) = refused(to_table(&mut e, TAB, 2));
    assert_eq!(kind, ErrorKind::ControlContentLocked);
    assert_eq!(e.undo.depth(), depth);

    let mut e = open(&docx(&format!(
        "{}{}{}",
        line(&["x", "x"]),
        sdt("", &two),
        p("y")
    )));
    select(&mut e, pos(0, 0), pos(1, 3));
    let (kind, words) = refused(to_table(&mut e, TAB, 2));
    assert_eq!(kind, ErrorKind::UnsupportedHere);
    assert!(words.contains("content control"), "{words}");
    select(&mut e, pos(1, 0), pos(2, 3));
    to_table(&mut e, TAB, 2);
    let xml = parts(&save(&mut e))["word/document.xml"].clone();
    let (_, inside) = xml.split_once("<w:sdtContent>").expect("the control");
    let (inside, _) = inside.split_once("</w:sdtContent>").unwrap();
    assert!(inside.starts_with("<w:tbl>"), "{inside}");
    assert!(inside.ends_with("</w:tbl>"), "{inside}");
    assert_eq!(shown(&open(&save(&mut e))), ["x\tx", "[a|b / c|d]", "y"]);
}

/// Behind a crash the commands are done again before there is a page: the new
/// table is selected there too, and what was typed over it goes where it went.
#[test]
fn what_is_typed_behind_a_conversion_is_the_same_behind_a_crash() {
    let source = docx(&[p("before"), line(&["a", "b"]), line(&["c", "d"])].concat());
    let mut e = open(&source);
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    select(&mut e, pos(1, 0), pos(2, 1));
    let mut log_tail = vec![Command::SetSelection {
        range: BridgeLogicalRange {
            start: pos(1, 0),
            end: pos(2, 1),
        },
        caret: pos(2, 1),
    }];
    let convert = Command::ConvertTextToTable {
        separator: TAB,
        columns: 2,
    };
    let text = "x".to_string();
    for command in [convert, Command::InsertText { at: None, text }] {
        let evt = apply(&mut e, command.clone());
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        log_tail.push(e.journal_entry_for(&command, true));
    }
    let mut back = assemble_engine(None, None);
    let recover = Command::Recover {
        snapshot,
        log_tail,
        renderer_downgrade: None,
        package: None,
    };
    let evt = apply(&mut back, recover);
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    assert_eq!(shown(&back), shown(&e));
    assert_eq!(back.selection, e.selection);
}
