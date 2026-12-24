//! Issue #913 — bold, italic, strike and capitals set in several styles at
//! once (ECMA-376 §17.7.3), on the page and in the toolbar. The rows are the
//! ones measured in Word for the web, 2026-12-24.

use super::*;

const STYLES: &str = r#"<w:style w:type="paragraph" w:styleId="PBI"><w:name w:val="PBI"/><w:rPr><w:b/><w:i/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="PBI2"><w:name w:val="PBI2"/><w:basedOn w:val="PBI"/><w:rPr><w:b/><w:i/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="PNO"><w:name w:val="PNO"/><w:rPr><w:b w:val="0"/><w:i w:val="0"/></w:rPr></w:style><w:style w:type="character" w:styleId="CBI"><w:name w:val="CBI"/><w:rPr><w:b/><w:i/></w:rPr></w:style><w:style w:type="table" w:styleId="TBI"><w:name w:val="TBI"/><w:rPr><w:b/><w:i/></w:rPr></w:style>"#;

/// `(paragraph style, the run's <w:rPr>, bold and italic in the body, the same
/// in a cell of the table style)`.
const ROWS: [(&str, &str, bool, bool); 7] = [
    ("", "", false, true),
    ("PBI", "", true, false),
    ("PBI", r#"<w:rStyle w:val="CBI"/>"#, false, true),
    ("PBI", r#"<w:rStyle w:val="CBI"/><w:b/><w:i/>"#, true, true),
    ("PBI2", "", true, false),
    ("", r#"<w:rStyle w:val="CBI"/>"#, true, false),
    ("PNO", "", false, true),
];

fn paragraph((style, rpr, ..): (&str, &str, bool, bool)) -> String {
    let ppr = match style {
        "" => String::new(),
        id => format!(r#"<w:pPr><w:pStyle w:val="{id}"/></w:pPr>"#),
    };
    format!("<w:p>{ppr}<w:r><w:rPr>{rpr}</w:rPr><w:t>sample</w:t></w:r></w:p>")
}

fn engine() -> Engine {
    let rows = ROWS.map(paragraph).concat();
    let body = format!(
        r#"{rows}<w:tbl><w:tblPr><w:tblStyle w:val="TBI"/></w:tblPr><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{rows}</w:tc></w:tr></w:tbl><w:p/>"#
    );
    let docx = format_docx::test_fixtures::package_with_styles(&body, "", STYLES);
    crate::tests::test_engine_with_doc(format_docx::read_docx(&docx).expect("read").document)
}

fn weights(blocks: &[LayoutBlock], out: &mut Vec<(bool, bool)>) {
    for block in blocks {
        match block {
            LayoutBlock::Paragraph(p) => {
                let runs = p.lines.iter().flat_map(|l| &l.runs);
                out.extend(runs.map(|r| (r.attrs.faux_bold, r.attrs.faux_italic)));
            }
            LayoutBlock::Table(t) => {
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    weights(&c.content, out);
                }
            }
        }
    }
}

#[test]
fn styles_toggle_each_other_on_the_page_and_in_the_toolbar() {
    let e = engine();
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let mut painted = Vec::new();
    pages.iter().for_each(|p| weights(&p.blocks, &mut painted));
    let both = |on: bool| (on, on);
    let expected: Vec<(bool, bool)> = (ROWS.iter().map(|r| both(r.2)))
        .chain(ROWS.iter().map(|r| both(r.3)))
        .collect();
    assert_eq!(painted, expected);

    let in_body = |row: u32| vec![EnginePathStep::Block(row)];
    let in_cell = |row: u32| {
        vec![
            EnginePathStep::Block(ROWS.len() as u32),
            EnginePathStep::Cell { row: 0, col: 0 },
            EnginePathStep::Block(row),
        ]
    };
    for (row, (.., body, cell)) in ROWS.into_iter().enumerate() {
        for (steps, on) in [(in_body(row as u32), body), (in_cell(row as u32), cell)] {
            let at = BridgeLogicalPos {
                path: engine_to_bridge_path(EngineBlockPath { steps }),
                offset: 3,
            };
            let attrs = e.text_attrs_of(&e.caret_style(&at, true));
            assert_eq!((attrs.bold, attrs.italic), both(on), "row {row}, {at:?}");
        }
    }
}
