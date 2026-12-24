//! Issue #279 — the headers and footers of every section of an exported file.

use crate::{to_html, to_html_fragment};
use engine::{Block, DocumentTree, HeaderFooterRefs, Paragraph, SectionProps};
use std::collections::HashMap;

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Paragraph::default()
    })
}

/// A paragraph that ends its section.
fn last(text: &str, section: SectionProps) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        section_end: Some(Box::new(section)),
        ..Paragraph::default()
    })
}

fn refs(default: Option<&str>, first: Option<&str>, even: Option<&str>) -> HeaderFooterRefs {
    HeaderFooterRefs {
        default: default.map(Into::into),
        first: first.map(Into::into),
        even: even.map(Into::into),
    }
}

fn section(header: Option<&str>, footer: Option<&str>) -> SectionProps {
    SectionProps {
        header_refs: refs(header, None, None),
        footer_refs: refs(footer, None, None),
        ..SectionProps::default()
    }
}

/// `blocks` with a part for each of `headers` and `footers`: its id and its
/// text.
fn doc(blocks: Vec<Block>, headers: &[(&str, &str)], footers: &[(&str, &str)]) -> DocumentTree {
    let parts = |of: &[(&str, &str)]| -> HashMap<String, Vec<Block>> {
        let part = |(id, text): &(&str, &str)| ((*id).into(), vec![para(text)]);
        of.iter().map(part).collect()
    };
    let mut doc = DocumentTree::from_blocks(blocks);
    *doc.headers = parts(headers);
    *doc.footers = parts(footers);
    doc
}

/// The file without its attributes: elements and text in order.
fn outline(doc: &DocumentTree) -> String {
    let mut out = String::new();
    let html = to_html_fragment(doc);
    let mut rest = html.as_str();
    while let Some((text, tag)) = rest.split_once('<') {
        out.push_str(text);
        let (tag, behind) = tag.split_once('>').expect("its end");
        let name = tag.split(' ').next().unwrap_or_default();
        if !matches!(name.trim_start_matches('/'), "p" | "br") {
            out.push_str(&format!("<{name}>"));
        } else if name == "p" {
            out.push(' ');
        }
        rest = behind;
    }
    out
}

#[test]
fn each_section_has_its_own_around_it() {
    let mut d = doc(
        vec![
            para("one"),
            last("one ends", section(Some("h1"), Some("f1"))),
            last("two", section(Some("h2"), None)),
            para("three"),
        ],
        &[("h1", "Head 1"), ("h2", "Head 2"), ("h3", "Head 3")],
        &[("f1", "Foot 1"), ("f3", "Foot 3")],
    );
    d.body_section = section(Some("h3"), Some("f3"));
    /* Section 2 goes on with the footer of section 1: it stands behind both. */
    assert_eq!(
        outline(&d),
        "<header> Head 1</header> one one ends<header> Head 2</header> two<footer> Foot 1</footer>\
         <header> Head 3</header> three<footer> Foot 3</footer>"
    );
    let html = to_html(&d);
    assert!(html.contains("<header aria-label=\"Section 2, header\">"));
    assert!(html.contains("<footer aria-label=\"Section 2, footer\">"));
}

#[test]
fn what_stays_the_same_is_written_once() {
    let mut d = doc(
        vec![
            last("one", section(Some("h1"), Some("f1"))),
            last("two", section(Some("copy"), Some("empty"))),
            para("three"),
        ],
        &[("h1", "Head"), ("copy", "Head")],
        &[("f1", "Foot"), ("empty", " ")],
    );
    /* Linked to the one in front, and one with nothing in it. */
    d.body_section = section(None, None);
    assert_eq!(
        outline(&d),
        "<header> Head</header> one<footer> Foot</footer> two three"
    );
}

#[test]
fn first_and_even_pages_have_theirs_when_a_page_shows_them() {
    let mut d = doc(
        vec![para("text")],
        &[("h1", "Head"), ("first", "Title"), ("even", "Even")],
        &[("f1", "Foot"), ("last", "First foot")],
    );
    d.body_section = SectionProps {
        header_refs: refs(Some("h1"), Some("first"), Some("even")),
        footer_refs: refs(Some("f1"), Some("last"), None),
        title_pg: true,
        ..SectionProps::default()
    };
    let html = to_html_fragment(&d);
    assert!(
        html.starts_with(
            "<header aria-label=\"First page header\"><p>Title</p></header>\
             <header data-header-even-rid=\"even\"><p>Head</p></header><p>text</p>\
             <footer aria-label=\"First page footer\"><p>First foot</p></footer>\
             <footer><p>Foot</p></footer>"
        ),
        "{html}"
    );
    d.settings.even_and_odd_headers = true;
    let html = to_html_fragment(&d);
    assert!(
        html.contains(
            "<header><p>Head</p></header>\
             <header aria-label=\"Even page header\"><p>Even</p></header><p>text</p>"
        ),
        "{html}"
    );
}

#[test]
fn a_list_goes_on_over_a_section_without_a_band() {
    let at = |i: u32| engine::LogicalPos::new(engine::BlockPath::top(i), 0);
    let kind = engine::numbering::ListSynthesisKind::Number;
    let blocks = ["one", "two"].map(para);
    let mut d = DocumentTree::from_blocks(blocks).toggle_list_on_range(at(0), at(1), kind);
    if let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) {
        p.section_end = Some(Box::default());
    }
    let html = to_html_fragment(&d);
    assert_eq!(html.matches("<ol").count(), 1, "{html}");
}

#[test]
fn a_note_of_a_later_header_is_led_to() {
    let mut d = doc(
        vec![last("one", section(None, None)), para("two")],
        &[("h2", "\u{fffc}")],
        &[],
    );
    d.body_section = section(Some("h2"), None);
    let mark = engine::InlineObject {
        at: 0,
        kind: engine::InlineKind::FootnoteRef {
            id: 1,
            custom_mark_follows: false,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    if let Some(Block::Paragraph(p)) = d.headers.get_mut("h2").and_then(|part| part.first_mut()) {
        p.inline_objects = vec![mark];
    }
    let note = engine::NoteStory {
        body: vec![para("Note")],
        ..engine::NoteStory::default()
    };
    d.footnote_stories.insert(1, note);
    let html = to_html_fragment(&d);
    assert!(html.contains("href=\"#footnote-1\""), "{html}");
    assert!(html.contains("id=\"footnote-1\""), "{html}");
}
