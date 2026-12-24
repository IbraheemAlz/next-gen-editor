//! Issue #1090 — a link of an exported HTML file to a place in the document
//! has its place, once, wherever the bookmark opens.

use super::pdf_link_tests::PLACES;
use super::*;
use format_docx::test_fixtures as fx;

fn read(body: &str) -> DocumentTree {
    let bytes = fx::docx_with_body(body);
    format_docx::read_docx(&bytes).expect("reads").document
}

/// What `html` has behind each `name="`.
fn values<'h>(html: &'h str, name: &str) -> Vec<&'h str> {
    let start = format!(" {name}=\"");
    let behind = html.split(&start).skip(1);
    behind.filter_map(|v| v.split('"').next()).collect()
}

fn every_link_has_one_place(html: &str) {
    let ids = values(html, "id");
    let links = values(html, "href");
    let links: Vec<_> = links.iter().filter_map(|l| l.strip_prefix('#')).collect();
    assert!(!links.is_empty(), "{html}");
    for link in links {
        let places = ids.iter().filter(|id| **id == link).count();
        assert_eq!(places, 1, "{link}: {html}");
    }
}

#[test]
fn a_link_to_a_table_a_row_or_a_cell_has_its_place() {
    let html = format_html::to_html(&read(PLACES));
    every_link_has_one_place(&html);
    for (name, text) in [("T1", "one"), ("R2", "three"), ("C2", "four")] {
        assert!(
            html.contains(&format!("<span id=\"{name}\"></span>{text}")),
            "{name}: {html}"
        );
    }
}

/// Also in a table of a cell, in a header, in a text box; of two bookmarks of
/// one name the file has one.
#[test]
fn every_story_of_the_file_has_its_places() {
    let nested = PLACES.replace(
        "<w:t>four</w:t></w:r></w:p>",
        concat!(
            r#"<w:t>four</w:t></w:r></w:p><w:bookmarkStart w:id="9" w:name="In"/><w:tbl>"#,
            r#"<w:tblPr/><w:tblGrid><w:gridCol w:w="900"/></w:tblGrid><w:tr><w:tc><w:p><w:r>"#,
            r#"<w:t>inner</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:bookmarkEnd w:id="9"/><w:p/>"#,
        ),
    );
    let mut doc = read(&nested);
    let header: Vec<_> = read(&nested.replace(r#"w:name="In""#, r#"w:name="Head""#))
        .blocks
        .iter()
        .cloned()
        .collect();
    doc.headers.insert("rIdH".into(), header);
    doc.body_section.header_refs.default = Some("rIdH".into());
    let (mut doc, _, at) = doc.insert_text_box_at(
        engine::LogicalPos::new(engine::BlockPath::top(0), 0),
        2_743_200,
        914_400,
    );
    let box_text = read(
        &PLACES
            .replace("T1", "B1")
            .replace("R2", "B2")
            .replace("C2", "B3"),
    );
    let first = doc.blocks[0].as_paragraph_mut().expect("a paragraph");
    let object = first.inline_objects.iter_mut().find(|o| o.at == at);
    for story in object.expect("the text box").stories_mut() {
        story.body = box_text.blocks.iter().cloned().collect();
    }
    let html = format_html::to_html(&doc);
    every_link_has_one_place(&html);
    for (name, text) in [
        ("In", "inner"),
        ("Head", "inner"),
        ("B1", "one"),
        ("B3", "four"),
    ] {
        assert!(
            html.contains(&format!("<span id=\"{name}\"></span>{text}")),
            "{name}: {html}"
        );
    }
}
