//! Issue #1076 — Page Setup for "This point forward" and "Selected text", from
//! the command to the page and the file: the breaks and the pages in one undo
//! step, the selection on the same text, what is refused, and what review mode
//! records.

use crate::review_record_tests::{check, done, open, p, parts, save};
use crate::story_tab_tests::apply;
use crate::*;
use bridge::PageSetupScope::{SelectedText, ThisPointForward};
use bridge::{ErrorKind, HeaderFooterArea, PageSetupScope, PathStep, SelectionKind};
use format_docx::test_fixtures as fixtures;

const PAGE: &str = "<w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" \
                    w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" \
                    w:footer=\"720\" w:gutter=\"0\"/>";

fn sect_pr(kind: &str) -> String {
    format!("<w:sectPr w:rsidR=\"00C3\">{kind}{PAGE}<w:cols w:space=\"708\"/></w:sectPr>")
}

fn table() -> String {
    let cell = |text: &str| {
        let width = "<w:tcPr><w:tcW w:w=\"4500\" w:type=\"dxa\"/></w:tcPr>";
        format!("<w:tc>{width}{}</w:tc>", p(text))
    };
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"9000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"4500\"/><w:gridCol w:w=\"4500\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>",
        cell("left"),
        cell("right")
    )
}

/// Blocks 0-5: a paragraph, a list item, a table, "Behind it.", the end of the
/// first section, the second one.
fn source() -> Vec<u8> {
    let item =
        "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>Second line</w:t></w:r></w:p>";
    let ends = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>It ends here.</w:t></w:r></w:p>",
        sect_pr("")
    );
    let body = [
        p("First line"),
        item.into(),
        table(),
        p("Behind it."),
        ends,
        p("Another section."),
    ];
    let last = sect_pr("<w:type w:val=\"nextPage\"/>");
    fixtures::settings_docx(&body.concat(), &last, "", "")
}

fn turn(apply_to: PageSetupScope) -> Command {
    Command::SetPageSetup {
        at: None,
        apply_to,
        paper: None,
        orientation: Some(BridgePageOrientation::Landscape),
        direction: None,
        margins: None,
        mirror_margins: None,
        vertical_alignment: None,
    }
}

fn in_cell(col: u32, offset: u32) -> BridgeLogicalPos {
    let steps = vec![
        PathStep::Block { idx: 2 },
        PathStep::Cell { row: 0, col },
        PathStep::Block { idx: 0 },
    ];
    BridgeLogicalPos {
        path: bridge::BlockPath { steps },
        offset,
    }
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    let (start, end) = ordered(anchor.clone(), caret.clone());
    let range = BridgeLogicalRange { start, end };
    done(apply(e, Command::SetSelection { range, caret }));
}

/// Which pages lie on their long side.
fn pages(e: &Engine) -> Vec<bool> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages.iter().map(|p| p.size.width > p.size.height).collect()
}

fn selected(e: &Engine) -> (BridgeLogicalPos, BridgeLogicalPos) {
    let s = e.selection.as_ref().expect("a selection");
    (s.anchor.clone(), s.caret.clone())
}

fn xml(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

#[test]
fn the_pages_from_the_caret_on_are_turned_in_one_step() {
    let source = source();
    let mut e = open(&source);
    assert_eq!(pages(&e), [false, false]);
    let before = xml(&mut e);
    let depth = e.undo.depth();
    select(&mut e, bpos_top(1, 7), bpos_top(1, 7));
    done(apply(&mut e, turn(ThisPointForward)));
    assert_eq!(e.undo.depth(), depth + 1);
    /* "Second " | "line", the table and what follows | the second section. */
    assert_eq!(pages(&e), [false, true, true]);
    assert_eq!(selected(&e), (bpos_top(2, 0), bpos_top(2, 0)));
    let after = xml(&mut e);
    assert_eq!(after.matches("<w:sectPr").count(), 3);
    assert_eq!(after.matches("w:orient=\"landscape\"").count(), 2);
    /* Again: they lie that way, no break and no step. */
    done(apply(&mut e, turn(ThisPointForward)));
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(xml(&mut e), after);
    done(apply(&mut e, Command::Undo));
    assert_eq!(xml(&mut e), before);
    assert!(!e.undo.can_undo());
    done(apply(&mut e, Command::Redo));
    assert_eq!(xml(&mut e), after);
    /* A place of its own instead of the caret's; at a section's start there is
    nothing to put in. */
    let mut e = open(&source);
    let Command::SetPageSetup { orientation, .. } = turn(ThisPointForward) else {
        unreachable!()
    };
    let cmd = |at| Command::SetPageSetup {
        at: Some(at),
        apply_to: ThisPointForward,
        paper: None,
        orientation,
        direction: None,
        margins: None,
        mirror_margins: None,
        vertical_alignment: None,
    };
    done(apply(&mut e, cmd(bpos_top(5, 0))));
    assert_eq!(pages(&e), [false, true]);
    let evt = apply(&mut e, cmd(bpos_top(77, 0)));
    let missing = Some(ErrorKind::NotInParagraph);
    assert!(matches!(evt, Event::Error { kind, .. } if kind == missing));
}

#[test]
fn the_selected_text_is_turned_and_stays_selected() {
    let mut e = open(&source());
    let depth = e.undo.depth();
    /* Backwards, over the table. */
    select(&mut e, bpos_top(3, 6), bpos_top(1, 0));
    done(apply(&mut e, turn(SelectedText)));
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(pages(&e), [false, true, false, false]);
    /* Block 1 is the first break now. */
    assert_eq!(selected(&e), (bpos_top(4, 6), bpos_top(2, 0)));
    done(apply(&mut e, Command::Undo));
    assert_eq!(pages(&e), [false, false]);

    /* A cell of the table: the table, and the cell stays selected. */
    select(&mut e, in_cell(0, 0), in_cell(0, 0));
    let evt = apply(&mut e, turn(SelectedText));
    let none = Some(ErrorKind::NoSelection);
    assert!(matches!(evt, Event::Error { kind, .. } if kind == none));
    e.selection = Some(SelectionState {
        anchor: in_cell(1, 0),
        caret: in_cell(1, 5),
        ideal_x: None,
        kind: SelectionKind::TableCells {
            table_path: bridge::BlockPath::top(2),
            from_row: 0,
            from_col: 1,
            to_row: 0,
            to_col: 1,
        },
    });
    e.note_selection_includes_its_mark();
    done(apply(&mut e, turn(SelectedText)));
    assert_eq!(pages(&e), [false, true, false, false]);
    let kind = e.selection.as_ref().map(|s| s.kind.clone());
    let Some(SelectionKind::TableCells {
        table_path,
        from_col,
        ..
    }) = kind
    else {
        panic!("{kind:?}")
    };
    assert_eq!((table_path, from_col), (bridge::BlockPath::top(3), 1));
    /* All of the document: no break is needed. */
    let mut e = open(&source());
    done(apply(&mut e, Command::SelectAll));
    let sections = xml(&mut e).matches("<w:sectPr").count();
    done(apply(&mut e, turn(SelectedText)));
    assert_eq!(pages(&e), [true, true]);
    assert_eq!(xml(&mut e).matches("<w:sectPr").count(), sections);
}

#[test]
fn what_cannot_be_is_refused_and_changes_nothing() {
    let mut e = open(&source());
    let (before, depth) = (xml(&mut e), e.undo.depth());
    let mut refused = |at: BridgeLogicalPos, cmd: Command, why: ErrorKind| {
        select(&mut e, at.clone(), at);
        let evt = apply(&mut e, cmd);
        assert!(
            matches!(&evt, Event::Error { kind: Some(kind), message, .. }
                if *kind == why && message.starts_with("SetPageSetup: ")),
            "{evt:?}"
        );
        assert_eq!((xml(&mut e), e.undo.depth()), (before.clone(), depth));
    };
    refused(
        in_cell(1, 2),
        turn(ThisPointForward),
        ErrorKind::InTableCell,
    );
    refused(bpos_top(1, 3), turn(SelectedText), ErrorKind::NoSelection);
    let wide = Command::SetPageSetup {
        at: None,
        apply_to: ThisPointForward,
        paper: None,
        orientation: None,
        direction: None,
        margins: Some(bridge::BridgePageMargins {
            left_pt: Some(400.0),
            right_pt: Some(400.0),
            ..Default::default()
        }),
        mirror_margins: None,
        vertical_alignment: None,
    };
    refused(bpos_top(1, 3), wide, ErrorKind::OutOfRange);
}

/// The new section shows the header of the one it was cut out of.
#[test]
fn a_header_goes_on_over_the_new_pages() {
    let mut e = open(&source());
    done(apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    ));
    let text = "On every page".to_string();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    done(apply(&mut e, Command::ExitHeaderFooter));
    select(&mut e, bpos_top(1, 0), bpos_top(1, 11));
    done(apply(&mut e, turn(SelectedText)));
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    assert_eq!(pages.len(), 4);
    assert!(pages.iter().all(|p| p.header.is_some()));
}

/// Recorded and accepted it is the untracked change, rejected the file that
/// was opened: inside a paragraph, between two, beside a table, at the end of
/// a section and in the last one.
#[test]
fn the_breaks_and_the_pages_are_recorded() {
    let source = source();
    let at = [
        bpos_top(0, 4),
        bpos_top(1, 0),
        bpos_top(1, 11),
        bpos_top(3, 0),
        bpos_top(4, 5),
        bpos_top(5, 7),
    ];
    for (i, from) in at.iter().enumerate() {
        check(&source, &|e| {
            select(e, from.clone(), from.clone());
            done(apply(e, turn(ThisPointForward)));
        });
        for to in &at[i + 1..] {
            check(&source, &|e| {
                select(e, from.clone(), to.clone());
                done(apply(e, turn(SelectedText)));
            });
        }
    }
    check(&source, &|e| {
        select(e, in_cell(0, 0), in_cell(1, 3));
        done(apply(e, turn(SelectedText)));
    });
}
