//! Issue #1190 — which place a binding names, and whether an edit reached a
//! bound control. The rest is tested on whole files (engine-wasm
//! `bound_data_tests`).

use super::*;
use crate::{LogicalPos, MarkerRole, SourceMarker, SourceMarkup};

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
