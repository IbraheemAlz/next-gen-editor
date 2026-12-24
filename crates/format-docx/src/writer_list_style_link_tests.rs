//! Issue #887 — a list made with a Word list style: read, edited, saved, and
//! brought back by a session of a build that did not know the links.

use super::tests::{at, markers, saved, toggled};
use super::*;
use crate::test_fixtures::{
    LIST_STYLE_LINK_ITEMS, LIST_STYLE_LINK_NUMBERING_XML, list_style_link_docx,
};
use crate::{complete_restored_settings, read_docx, save_docx, write_docx};
use engine::BlockPath;
use engine::numbering::ListSynthesisKind::Number;

fn shown() -> String {
    let items = LIST_STYLE_LINK_ITEMS.map(|(_, _, marker)| marker.unwrap_or("-"));
    items.join(" ")
}

/// The element of definition `id` / num `id` in `part`.
fn element<'a>(part: &'a str, tag: &str, id: u32) -> &'a str {
    let attr = if tag == "num" {
        "numId"
    } else {
        "abstractNumId"
    };
    let start = part
        .find(&format!("<w:{tag} w:{attr}=\"{id}\""))
        .expect("the element");
    let end = format!("</w:{tag}>");
    let len = part[start..].find(&end).expect("its end") + end.len();
    &part[start..start + len]
}

#[test]
fn a_list_in_a_list_style_shows_its_numbers() {
    let package = list_style_link_docx();
    let archive = read_docx(&package).expect("read");
    let doc = &archive.document;
    assert_eq!(markers(doc), shown());
    /* Its indent comes from the style's level too. */
    let indent = |i: usize| {
        doc.blocks[i]
            .as_paragraph()
            .and_then(|p| p.resolved_list_indent)
    };
    assert_eq!(indent(0), indent(4));
    assert!(indent(0).is_some() && indent(7).is_none());

    let untouched = write_docx(&archive, doc).expect("write");
    let again = read_docx(&untouched).expect("re-read");
    let parts = |a: &crate::DocxArchive| {
        let mut parts = a.other_entries.clone();
        parts.sort();
        parts
    };
    assert!(parts(&again) == parts(&archive), "every part as it was");

    /* An item more in front: the list goes on through the links. */
    let split = doc.split_paragraph(at(0)).with_list_markers_refreshed();
    let want = "Article I. Article II. Section 2.01 Section 2.02 Article III. Article I.";
    assert!(markers(&split).starts_with(want), "{}", markers(&split));
    assert_eq!(saved(&archive, &split), LIST_STYLE_LINK_NUMBERING_XML);
}

/// A list toggled beside it: both definitions of the style stay as they are.
#[test]
fn a_new_list_beside_it_changes_neither_definition() {
    let archive = read_docx(&list_style_link_docx()).expect("read");
    let doc = archive.document.clear_list_item_on_range(at(3), at(3));
    let part = saved(&archive, &toggled(&doc, 3, Number));
    for (tag, id) in [
        ("abstractNum", 0),
        ("abstractNum", 1),
        ("num", 1),
        ("num", 2),
    ] {
        assert_eq!(
            element(&part, tag, id),
            element(LIST_STYLE_LINK_NUMBERING_XML, tag, id)
        );
    }
}

/// A list of the style that moves takes the style's levels into its own num,
/// each as Word wrote it.
#[test]
fn a_moved_list_copies_the_styles_levels() {
    let archive = read_docx(&list_style_link_docx()).expect("read");
    let doc = archive
        .document
        .shift_list_indent_at(&BlockPath::top(0), 1)
        .expect("a list");
    assert_eq!(markers(&doc), shown());
    let part = saved(&archive, &doc);
    let style = element(LIST_STYLE_LINK_NUMBERING_XML, "abstractNum", 0);
    let levels: Vec<&str> = style.split_inclusive("</w:lvl>").collect();
    let level = |l: usize| {
        let level = levels[l];
        let level = &level[level.find("<w:lvl ").expect("a level")..];
        let moved = level.replace(
            "w:left=\"0\" w:firstLine=\"0\"",
            "w:left=\"360\" w:firstLine=\"0\"",
        );
        assert_ne!(moved, level);
        format!("<w:lvlOverride w:ilvl=\"{l}\">{moved}</w:lvlOverride>")
    };
    let num = "<w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num>";
    let own = num.replace("</w:num>", &format!("{}{}</w:num>", level(0), level(1)));
    assert_eq!(part, LIST_STYLE_LINK_NUMBERING_XML.replace(num, &own));
}

/// A recovery that lost the package has no list style to refer to: the
/// definitions hold the levels themselves.
#[test]
fn a_document_without_its_package_keeps_the_numbers() {
    let mut doc = read_docx(&list_style_link_docx()).expect("read").document;
    doc.source_package = None;
    let again = read_docx(&save_docx(&doc).expect("save")).expect("re-read");
    assert_eq!(markers(&again.document), shown());
    let links = |a: &AbstractNum| a.style_link.is_some() || a.num_style_link.is_some();
    assert!(!again.document.numbering.abstract_nums.values().any(links));
}

/// A session of a build that did not read the links shows the numbers once
/// it is recovered, in every story.
#[test]
fn an_older_session_gets_its_numbers() {
    let doc = read_docx(&list_style_link_docx()).expect("read").document;
    let mut old = doc.clone();
    let numbering = old.numbering_mut();
    numbering.style_nums.clear();
    for definition in numbering.abstract_nums.values_mut() {
        definition.style_link = None;
        definition.num_style_link = None;
    }
    let mut old = old.with_list_markers_refreshed();
    let body: Vec<_> = old.blocks.iter().cloned().collect();
    old.headers.insert("rId9".into(), body);
    assert_eq!(markers(&old), "- - - - Article I. - - - - 1.");
    let mut history = vec![old.clone(), old];
    complete_restored_settings(&mut history, 3);
    for d in &history {
        assert_eq!(d.numbering, doc.numbering);
        assert_eq!(markers(d), shown());
        let header = DocumentTree::from_blocks(d.headers["rId9"].iter().cloned());
        assert_eq!(markers(&header), shown(), "the header too");
    }
}
