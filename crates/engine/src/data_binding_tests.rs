//! Issue #1190 — which place a binding names, and whether an edit reached a
//! bound control. The rest is tested on whole files (engine-wasm
//! `bound_data_tests`).

use super::*;
use crate::{
    LogicalPos, MarkerRole, RowSourceMarkup, SourceMarker, SourceMarkup, Table, TableCell,
};

const CORE: &str = "{6C3C8BC8-F283-45AE-878A-BAB7291924A1}";

fn opener(props: &str) -> Vec<u8> {
    format!("<w:sdt><w:sdtPr><w:id w:val=\"7\"/>{props}</w:sdtPr><w:sdtContent>").into_bytes()
}

fn title_binding() -> String {
    format!(
        "<w:dataBinding w:prefixMappings=\"xmlns:ns0='http://purl.org/dc/elements/1.1/' \
         xmlns:ns1='http://schemas.openxmlformats.org/package/2006/metadata/core-properties' \" \
         w:xpath=\"/ns1:coreProperties[1]/ns0:title[1]\" w:storeItemID=\"{}\"/>",
        CORE.to_lowercase()
    )
}

fn step(namespace: &str, name: &str, index: u32) -> BoundStep {
    BoundStep {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        index,
    }
}

#[test]
fn a_binding_names_the_part_and_the_element() {
    let text = ControlKind::PlainText { multi_line: false };
    let xml = opener(&(title_binding() + "<w:text/>"));
    let core = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
    let title = BoundPlace {
        store: CORE.to_owned(),
        steps: vec![
            step(core, "coreProperties", 1),
            step("http://purl.org/dc/elements/1.1/", "title", 1),
        ],
        attribute: None,
    };
    assert_eq!(binding_of(&xml, &text), Some(Binding::Place(title)));
}

#[test]
fn the_paths_word_writes_are_understood_and_no_others() {
    let map = "xmlns:a=\"urn:a\"";
    let way = |xpath: &str| place("{x}", map, xpath);
    let deep = way("/a:form[1]/a:row[3]/@code").expect("a way down");
    assert_eq!(
        deep.steps,
        [step("urn:a", "form", 1), step("urn:a", "row", 3)]
    );
    assert_eq!(deep.attribute, Some((String::new(), "code".to_owned())));
    assert_eq!(
        way("/form/name").expect("no namespace").steps[1],
        step("", "name", 1)
    );
    for odd in [
        "",
        "/",
        "a:form/a:row",
        "//a:row",
        "/a:form/*",
        "/a:form/a:row[@id='1']",
        "/a:form/a:row[last()]",
        "/a:form/a:row[0]",
        "/a:form/text()",
        "/b:form",
        "/a:form/@a:x/a:y",
        "/@x",
    ] {
        assert_eq!(way(odd), None, "{odd:?}");
    }
    assert_eq!(place(" ", map, "/a:form"), None, "no store named");
}

#[test]
fn a_control_without_binding_keeps_everything_else() {
    let rich = "<w15:dataBinding w:xpath=\"/x\" w:storeItemID=\"{1}\"/>";
    let props = title_binding() + "<w:showingPlcHdr/>" + rich + "<w:text/>";
    let freed = without_binding(&opener(&props)).expect("a control");
    assert_eq!(freed, opener("<w:showingPlcHdr/><w:text/>"));
    assert_eq!(without_binding(&freed), Some(freed.clone()));
    assert_eq!(
        without_binding(b"<w:smartTag w:element=\"dataBinding\">"),
        None
    );
}

#[test]
fn a_rich_text_control_has_only_the_newer_binding() {
    let old = opener(&title_binding());
    assert_eq!(binding_of(&old, &ControlKind::RichText), None);
    let new = opener(&title_binding().replace("<w:dataBinding", "<w15:dataBinding"));
    let of_rich = binding_of(&new, &ControlKind::RichText);
    assert!(matches!(of_rich, Some(Binding::Other(_))), "{of_rich:?}");
    assert_eq!(binding_of(&new, &ControlKind::RepeatingSection), None);
}

/// `texts`, the paragraph `bound` holding a control around bytes `2..`.
fn document(texts: &[&str], bound: usize) -> DocumentTree {
    let line = |text: &&str| DocumentTree::from_text(text).blocks[0].clone();
    let mut doc = DocumentTree::from_blocks(texts.iter().map(line));
    let mut block = doc.blocks[bound].clone();
    let Block::Paragraph(p) = &mut block else {
        panic!("a paragraph");
    };
    let len = p.text.len() as u32;
    let marker = |at, role, xml: Vec<u8>| SourceMarker {
        at,
        role,
        xml,
        ..SourceMarker::default()
    };
    let open = MarkerRole::Open {
        id: 1,
        close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
    };
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: len,
        markers: vec![
            marker(2, open, opener(&(title_binding() + "<w:text/>"))),
            marker(len, MarkerRole::Close { id: 1 }, Vec::new()),
        ],
        ..SourceMarkup::default()
    }));
    doc.blocks.set(bound, block);
    doc
}

#[test]
fn an_edit_reaches_a_bound_control_only_where_one_stands() {
    let doc = document(&["one", "T Annual report", "three"], 1);
    let found = doc.bound_controls();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].says.text, "Annual report");
    let typed = |block: usize, at: u32| {
        let pos = LogicalPos::new(crate::BlockPath::top(block as u32), at);
        doc.insert_text(pos, "x")
    };
    assert!(!doc.clone().reaches_bound_controls(&doc));
    assert!(!typed(0, 1).reaches_bound_controls(&doc));
    assert!(!typed(2, 1).reaches_bound_controls(&doc));
    assert!(typed(1, 5).reaches_bound_controls(&doc));
    let freed = doc.without_data_binding(&found[0]).expect("freed");
    assert!(freed.bound_controls().is_empty());
    assert_eq!(freed.content_controls().len(), 1, "the control stays");
}

/// Of a table the rows an edit changed are asked, not the others, and a control
/// may stand around several rows.
#[test]
fn an_edit_in_a_table_reaches_the_controls_of_its_row() {
    let lines = document(&["one", "T Annual report", "three", "four"], 1);
    let in_a_row = |block: &Block| TableRow {
        cells: vec![TableCell {
            blocks: vec![block.clone()],
            ..TableCell::default()
        }],
        ..TableRow::default()
    };
    let table = |around: &[Option<BodyPassthrough>]| {
        let mut rows: Vec<TableRow> = lines.blocks.iter().map(in_a_row).collect();
        for (row, around) in rows.iter_mut().zip(around) {
            row.source_markup = Some(Box::new(RowSourceMarkup {
                body_xml: around.clone().map(Box::new),
                ..RowSourceMarkup::default()
            }));
        }
        let table = Block::Table(Table {
            grid: vec![9000],
            rows: rows.into_iter().collect(),
            ..Table::default()
        });
        let mut doc = DocumentTree::from_blocks([lines.blocks[0].clone(), table]);
        doc.note_bound_controls();
        doc
    };
    let reached = |doc: &DocumentTree, row: u32| {
        let mut path = crate::BlockPath::top(1);
        path.steps.push(PathStep::Cell { row, col: 0 });
        path.steps.push(PathStep::Block(0));
        let typed = doc.insert_text(LogicalPos::new(path, 3), "x");
        assert!(!typed.blocks.ptr_eq(&doc.blocks), "row {row}");
        typed.reaches_bound_controls(doc)
    };
    let of_a_cell = table(&[]);
    assert_eq!(of_a_cell.bound_controls().len(), 1);
    assert_eq!(
        [0, 1, 2, 3].map(|row| reached(&of_a_cell, row)),
        [false, true, false, false]
    );
    /* Around the second row and the third. */
    let open = BodyFragment::Open {
        id: 7,
        open_xml: opener(&title_binding().replace("<w:dataBinding", "<w15:dataBinding")),
        close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
    };
    let around = |before, after| {
        Some(BodyPassthrough {
            before,
            after,
            ..BodyPassthrough::default()
        })
    };
    let of_rows = table(&[
        None,
        around(vec![open], Vec::new()),
        around(Vec::new(), vec![BodyFragment::Close { id: 7 }]),
    ]);
    assert_eq!(
        [0, 1, 2, 3].map(|row| reached(&of_rows, row)),
        [false, true, true, false]
    );
}

/// What a part stores for the words of a control is what the control shows for
/// that value again, in every kind that can be bound.
#[test]
fn a_value_is_stored_as_the_control_reads_it() {
    const ITEMS: &str = "<w:listItem w:displayText=\"North\" w:value=\"n\"/>\
                         <w:listItem w:displayText=\"South\" w:value=\"s\"/>";
    let list = |name: &str| format!("<w:{name}>{ITEMS}</w:{name}>");
    let date = |stored: &str| format!("<w:date><w:storeMappedDataAs w:val=\"{stored}\"/></w:date>");
    let one = document(&["a title"], 0).bound_controls().remove(0);
    let control = |props: &str, text: &str| {
        let parsed = ContentControl::parse(&opener(props)).expect("a control");
        BoundControl {
            control: PlacedControl {
                control: parsed,
                ..one.control.clone()
            },
            says: ControlSays {
                text: text.to_owned(),
                checked: props.contains("checked w14:val=\"1\""),
                date: (text == "24 December 2026").then_some((2026, 12, 24)),
            },
            ..one.clone()
        }
    };
    let (dropdown, combo) = (list("dropDownList"), list("comboBox"));
    for (props, text, value) in [
        ("<w:text/>", "a title", Some("a title")),
        ("<w:text/>", "", Some("")),
        ("<w:text w:multiLine=\"1\"/>", "a\u{2028}b", Some("a\nb")),
        (&dropdown, "South", Some("s")),
        (&dropdown, "West", None),
        (&combo, "North", Some("n")),
        (&combo, "West", Some("West")),
        ("<w:date/>", "24 December 2026", Some("24 December 2026")),
        (&date("date"), "24 December 2026", Some("2026-12-24")),
        (
            &date("dateTime"),
            "24 December 2026",
            Some("2026-12-24T00:00:00"),
        ),
        (&date("date"), "soon", None),
        (
            "<w14:checkbox><w14:checked w14:val=\"1\"/></w14:checkbox>",
            "\u{2612}",
            Some("true"),
        ),
        ("<w14:checkbox/>", "\u{2610}", Some("false")),
        ("<w:richText/>", "a title", None),
    ] {
        let c = control(props, text);
        assert_eq!(c.stored().as_deref(), value, "{props} {text}");
        if let Some(value) = value {
            let shown = Shown::of(&c.control.control, value).expect("shown");
            assert!(c.shows(&shown), "{props} {value}: {shown:?}");
        }
    }
    /* What the control cannot show leaves it as it is; the words of a line
    stay one line. */
    let of = |props: &str, value: &str| Shown::of(&control(props, "").control.control, value);
    assert_eq!(of(&dropdown, "w"), None);
    assert_eq!(of(&date("date"), "soon"), None);
    assert_eq!(of("<w:text/>", "a\nb"), Some(Shown::Text("a b".into())));
    assert_eq!(of("<w14:checkbox/>", " 1 "), Some(Shown::Check(true)));
}
