//! Issue #660 — how a table, a row and a cell were set before a tracked
//! change (`<w:tblPrChange>`, `<w:tblGridChange>`, `<w:trPrChange>`,
//! `<w:tcPrChange>`): read into the model, written back byte for byte,
//! accepted (the record goes, nothing else) and rejected (the recorded
//! element takes the place of the live one).

use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::docx_with_body;
use engine::{BlockPath, CellWidth, DocumentTree, RevisionPick, RevisionSlot, RowHeight};

const ANN: &str = "w:author=\"Ann\" w:date=\"2026-03-01T00:00:00Z\"";
const LOOK: &str = "<w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" \
                    w:firstColumn=\"1\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/>";
/// What the reader does not model goes with its element.
const FILL: &str = "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFF2CC\" \
                    w:themeFill=\"accent4\" w:themeFillTint=\"33\"/>";

/// Each element: as it is now, and as it was.
fn halves() -> [(String, String); 4] {
    let style = "<w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/>";
    [
        (
            format!("{style}<w:jc w:val=\"center\"/>{LOOK}"),
            format!("<w:tblPr>{style}<w:tblInd w:w=\"113\" w:type=\"dxa\"/>{LOOK}</w:tblPr>"),
        ),
        (
            "<w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"4000\"/>".to_owned(),
            "<w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>".to_owned(),
        ),
        (
            "<w:cantSplit/><w:trHeight w:val=\"600\"/>".to_owned(),
            "<w:trPr><w:trHeight w:hRule=\"exact\" w:val=\"400\"/></w:trPr>".to_owned(),
        ),
        (
            "<w:tcW w:w=\"2000\" w:type=\"dxa\"/><w:noWrap/>".to_owned(),
            format!("<w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/>{FILL}</w:tcPr>"),
        ),
    ]
}

/// The table under review; `ins`: the first row was put in, too.
fn table(ins: &str) -> String {
    let [tbl, grid, tr, tc] = halves();
    format!(
        "<w:tbl><w:tblPr>{}<w:tblPrChange w:id=\"11\" {ANN}>{}</w:tblPrChange></w:tblPr>\
         <w:tblGrid>{}<w:tblGridChange w:id=\"12\">{}</w:tblGridChange></w:tblGrid>\
         <w:tr w:rsidR=\"00A1\"><w:trPr>{}{ins}<w:trPrChange w:id=\"13\" {ANN}>{}</w:trPrChange>\
         </w:trPr><w:tc><w:tcPr>{}<w:tcPrChange w:id=\"14\" {ANN}>{}</w:tcPrChange></w:tcPr>\
         <w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w=\"4000\" \
         w:type=\"dxa\"/></w:tcPr><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
         <w:p><w:r><w:t>after</w:t></w:r></w:p>",
        tbl.0, tbl.1, grid.0, grid.1, tr.0, tr.1, tc.0, tc.1
    )
}

fn open(body: &str) -> (String, DocxArchive) {
    let bytes = docx_with_body(body);
    let archive = read_docx(&bytes).expect("read fixture");
    (document_xml_of(&bytes), archive)
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> String {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    document_xml_of(&bytes)
}

fn slots(doc: &DocumentTree) -> Vec<RevisionSlot> {
    doc.revision_entries().iter().map(|e| e.at.slot).collect()
}

/// `xml` with every record gone: accepted.
fn accepted(xml: &str) -> String {
    let mut out = xml.to_owned();
    for name in ["tblPrChange", "tblGridChange", "trPrChange", "tcPrChange"] {
        while let Some(at) = out.find(&format!("<w:{name} ")) {
            let end = format!("</w:{name}>");
            let to = at + out[at..].find(&end).expect("closed") + end.len();
            out.replace_range(at..to, "");
        }
    }
    out
}

/// `xml` with every element as its record says it was: rejected.
fn rejected(xml: &str) -> String {
    let mut out = accepted(xml);
    let names = ["w:tblPr", "w:tblGrid", "w:trPr", "w:tcPr"];
    for (name, (now, was)) in names.iter().zip(halves()) {
        let now = format!("<{name}>{now}</{name}>");
        assert_eq!(out.matches(&now).count(), 1, "{now}");
        out = out.replace(&now, &was);
    }
    out
}

#[test]
fn the_records_read_into_the_model_and_an_untouched_save_is_identical() {
    let (xml, archive) = open(&table(""));
    let doc = &archive.document;
    let t = doc.table_at_path(&BlockPath::top(0)).unwrap();
    let change = t.props.change.as_deref().expect("tblPrChange");
    let stamp = &change.revision;
    assert_eq!((stamp.author.as_str(), stamp.id), ("Ann", Some(11)));
    assert_eq!(stamp.date, "2026-03-01T00:00:00Z");
    assert_eq!(
        (change.before.indent_twips, change.before.alignment),
        (113, None)
    );
    assert_eq!(
        (&t.grid[..], &change.grid[..]),
        (&[2000, 4000][..], &[3000, 3000][..])
    );
    let row = t.rows[0].props.change.as_deref().expect("trPrChange");
    assert_eq!(row.before.height, Some(RowHeight::Exact { twips: 400 }));
    assert!(t.rows[0].props.cant_split && !row.before.cant_split);
    let cell = t.rows[0].cells[0]
        .props
        .change
        .as_deref()
        .expect("tcPrChange");
    assert_eq!(cell.before.width, Some(CellWidth::Dxa(3000)));
    assert_eq!(cell.before.shading, Some([0xFF, 0xF2, 0xCC, 0xFF]));
    assert!(t.rows[0].cells[1].props.change.is_none());
    let want = [
        RevisionSlot::Table,
        RevisionSlot::RowProps { row: 0 },
        RevisionSlot::CellProps { row: 0, col: 0 },
    ];
    assert_eq!(slots(doc), want);
    assert_eq!(save(&archive, doc), xml);
    /* Typing in the table writes it anew: a pure insertion. */
    let cell = BlockPath {
        steps: vec![
            engine::PathStep::Block(0),
            engine::PathStep::Cell { row: 0, col: 0 },
            engine::PathStep::Block(0),
        ],
    };
    let typed = doc.insert_text(engine::LogicalPos::new(cell, 1), "!");
    assert_eq!(save(&archive, &typed), xml.replace(">a<", ">a!<"));
}

#[test]
fn accepted_the_records_go_and_rejected_the_recorded_elements_come_back() {
    for (what, ins) in [
        ("plain", ""),
        ("inserted", "<w:ins w:id=\"9\" w:author=\"Bob\"/>"),
    ] {
        let (xml, archive) = open(&table(ins));
        let formatted = archive.document.revision_entries().into_iter();
        let formatted = formatted.filter(|e| !matches!(e.at.slot, RevisionSlot::Row { .. }));
        let pick = RevisionPick::Only(formatted.map(|e| e.at.clone()).collect());
        let kept = archive.document.resolve_revisions(true, &pick);
        assert_eq!(save(&archive, &kept), accepted(&xml), "{what}, accepted");
        let back = archive.document.resolve_revisions(false, &pick);
        let got = save(&archive, &back);
        if ins.is_empty() {
            assert_eq!(got, rejected(&xml), "rejected");
            assert!(!back.has_revisions());
        } else {
            /* The row's insertion is a change of its own. */
            let row = "<w:trPr><w:trHeight w:hRule=\"exact\" w:val=\"400\"/><w:ins ";
            assert!(got.contains(row), "{got}");
            assert_eq!(slots(&back), [RevisionSlot::Row { row: 0, index: 0 }]);
        }
    }
}

/// One decision takes its own record; what the others wrote stays as it is.
#[test]
fn one_record_is_decided_alone() {
    let (xml, archive) = open(&table(""));
    let entries = archive.document.revision_entries();
    let cell = entries.last().unwrap().at.clone();
    let one = RevisionPick::Only([cell].into_iter().collect());
    let back = archive.document.resolve_revisions(false, &one);
    let [.., (now, was)] = halves();
    let record =
        format!("<w:tcPr>{now}<w:tcPrChange w:id=\"14\" {ANN}>{was}</w:tcPrChange></w:tcPr>");
    assert_eq!(save(&archive, &back), xml.replace(&record, &was));
    assert_eq!(slots(&back).len(), 2);
}

/// `<w:tcPrChange/>` and `<w:trPrChange><w:trPr/></w:trPrChange>`: the element
/// said nothing, so it goes; a table's stays, empty (`CT_Tbl` asks for it). One
/// inside another is no record.
#[test]
fn an_empty_record_and_one_in_a_record() {
    let cell = |props: &str| format!("<w:tc>{props}<w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc>");
    let nested = format!(
        "<w:tcPr><w:noWrap/><w:tcPrChange w:id=\"3\" {ANN}><w:tcPr><w:hideMark/>\
         <w:tcPrChange w:id=\"4\" {ANN}><w:tcPr/></w:tcPrChange></w:tcPr></w:tcPrChange></w:tcPr>"
    );
    let body = format!(
        "<w:tbl><w:tblPr><w:jc w:val=\"center\"/><w:tblPrChange w:id=\"5\" {ANN}><w:tblPr/>\
         </w:tblPrChange></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"900\"/><w:gridCol w:w=\"900\"/></w:tblGrid>\
         <w:tr><w:trPr><w:tblHeader/><w:trPrChange w:id=\"1\" {ANN}><w:trPr/></w:trPrChange></w:trPr>\
         {}{}</w:tr></w:tbl><w:p/>",
        cell(&format!(
            "<w:tcPr><w:noWrap/><w:tcPrChange w:id=\"2\" {ANN}/></w:tcPr>"
        )),
        cell(&nested),
    );
    let (xml, archive) = open(&body);
    let doc = &archive.document;
    assert_eq!(slots(doc).len(), 4);
    assert_eq!(save(&archive, doc), xml);
    let back = doc.resolve_all_revisions(false);
    let got = save(&archive, &back);
    assert!(got.contains("<w:tbl><w:tblPr/><w:tblGrid>"), "{got}");
    assert!(
        !got.contains("Change") && !got.contains("<w:noWrap/>"),
        "{got}"
    );
    assert!(
        !got.contains("<w:trPr>") && got.contains("<w:hideMark/>"),
        "{got}"
    );
    assert!(!back.has_revisions());
}
