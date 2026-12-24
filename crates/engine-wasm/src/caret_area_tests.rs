//! Issue #1142 — the text area the caret stands in, which the ruler is over.

use super::*;
use crate::review_record_tests::{A4, caret, open, p};
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::settings_docx;

/// Left edge and width, in points.
#[track_caller]
fn area(e: &mut Engine) -> (f32, f32) {
    let evt = e.selection_changed();
    let Event::SelectionChanged {
        section_geometry: Some(section),
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    let area = section.caret_area.expect("an area");
    (area.left_pt, area.width_pt)
}

#[track_caller]
fn about((left, width): (f32, f32), want: (f32, f32)) {
    let near = (left - want.0).abs() < 0.6 && (width - want.1).abs() < 0.6;
    assert!(near, "{left} {width}, not {want:?}");
}

fn cell(e: &mut Engine, col: u32) {
    let steps = vec![
        BridgePathStep::Block { idx: 1 },
        BridgePathStep::Cell { row: 0, col },
        BridgePathStep::Block { idx: 0 },
    ];
    let at = BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset: 1,
    };
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(e, Command::SetSelection { range, caret: at });
}

#[test]
fn a_cell_has_its_own_and_the_text_beside_the_table_the_page() {
    let tc = |text: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/><w:tcMar>\
             <w:left w:w=\"200\" w:type=\"dxa\"/><w:right w:w=\"100\" w:type=\"dxa\"/>\
             </w:tcMar></w:tcPr>{}</w:tc>",
            p(text)
        )
    };
    let body = format!(
        "{}<w:tbl><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>\
         </w:tblPr><w:tblGrid><w:gridCol w:w=\"4000\"/><w:gridCol w:w=\"4000\"/></w:tblGrid>\
         <w:tr>{}{}</w:tr></w:tbl>{}",
        p("above"),
        tc("one"),
        tc("two"),
        p("below")
    );
    let mut e = open(&settings_docx(&body, A4, "", ""));
    let page = (72.0, 451.3);
    caret(&mut e, 0, 1);
    about(area(&mut e), page);
    cell(&mut e, 0);
    let (first, width) = area(&mut e);
    about((first, width), (first, 185.0));
    cell(&mut e, 1);
    about(area(&mut e), (first + 200.0, 185.0));
    caret(&mut e, 2, 0);
    about(area(&mut e), page);
}

#[test]
fn a_column_and_a_header() {
    let columns = A4.replace(
        "</w:sectPr>",
        "<w:cols w:num=\"2\" w:space=\"720\"/></w:sectPr>",
    );
    let next = "<w:p><w:r><w:br w:type=\"column\"/></w:r><w:r><w:t>two</w:t></w:r></w:p>";
    let mut e = open(&settings_docx(
        &format!("{}{next}", p("one")),
        &columns,
        "",
        "",
    ));
    let width = (451.3 - 36.0) / 2.0;
    caret(&mut e, 0, 1);
    about(area(&mut e), (72.0, width));
    let end = e.undo.stored().nth_paragraph(1).expect("it").text.len() as u32;
    caret(&mut e, 1, end);
    about(area(&mut e), (72.0 + width + 36.0, width));
    let header = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    apply(&mut e, header);
    about(area(&mut e), (72.0, 451.3));
}
