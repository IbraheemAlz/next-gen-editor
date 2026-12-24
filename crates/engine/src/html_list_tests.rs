//! Issues #970 / #993 — a list copied from one document into another.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::numbering::{ListSynthesisKind, NumFmt};
use crate::{
    Block, BlockPath, DocumentTree, ListItem, LogicalPos, NumPr, ParaProperties, Paragraph,
    ParagraphStyle,
};

fn at(i: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(i), 0)
}

fn doc(lines: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(lines.iter().map(|l| l.to_string()))
}

fn numbered(lines: &[&str]) -> DocumentTree {
    let last = lines.len() as u32 - 1;
    doc(lines).toggle_list_on_range(at(0), at(last), ListSynthesisKind::Number)
}

fn paras(blocks: &[Block]) -> Vec<&Paragraph> {
    blocks.iter().filter_map(Block::as_paragraph).collect()
}

fn blocks(d: &DocumentTree, from: usize, to: usize) -> Vec<Block> {
    d.blocks
        .iter()
        .skip(from)
        .take(to - from)
        .cloned()
        .collect()
}

/// The numIds of the pasted paragraphs, and whether a list was added.
fn paste(html: &str, target: &DocumentTree) -> (Vec<Option<u32>>, bool) {
    let mut adopt = HtmlTarget::new(target);
    let parsed = from_html_blocks_into(html, &mut adopt);
    let added = adopt.finish().numbering.is_some();
    let nums = paras(&parsed)
        .iter()
        .map(|p| p.list_item.map(|li| li.num_id))
        .collect();
    (nums, added)
}

fn num(d: &DocumentTree, i: usize) -> u32 {
    d.blocks[i]
        .as_paragraph()
        .and_then(|p| p.list_item)
        .expect("a list item")
        .num_id
}

#[test]
fn a_list_of_another_document_is_a_new_list_here() {
    let (a, b) = (numbered(&["a", "b"]), numbered(&["x", "y", "z"]));
    assert_eq!(
        num(&a, 0),
        num(&b, 0),
        "setup: both documents count from one"
    );
    let html = to_clipboard_html(&blocks(&a, 0, 2), &a).html;
    let (nums, added) = paste(&html, &b);
    assert!(added, "a list of its own");
    assert_eq!(nums[0], nums[1], "one list");
    assert_ne!(nums[0], Some(num(&b, 0)), "not the list b already has");
}

#[test]
fn a_list_pasted_back_stays_its_list_after_a_copy_a_cut_and_an_edit() {
    let d = numbered(&["one", "two", "three", "four"]);
    let own = Some(num(&d, 0));
    let html = to_clipboard_html(&blocks(&d, 0, 2), &d).html;
    assert_eq!(paste(&html, &d), (vec![own, own], false), "copied");
    /* The first two cut, and one of the others changed since. */
    let mut cut = d.clone();
    cut.blocks = d.blocks.iter().skip(2).cloned().collect();
    let cut = cut.insert_text(at(0), "now ");
    assert_eq!(paste(&html, &cut), (vec![own, own], false), "cut");
    /* All of it cut: nothing left to compare but the definition. */
    let html = to_clipboard_html(&blocks(&d, 0, 4), &d).html;
    let mut empty = d.clone();
    empty.blocks = doc(&["rest"]).blocks;
    assert_eq!(paste(&html, &empty), (vec![own; 4], false), "all cut");
}

/// `Heading1` numbered through its style, `heads` under it, then `text`.
fn report(heads: &[&str], text: &str) -> DocumentTree {
    let lines: Vec<&str> = heads.iter().copied().chain([text]).collect();
    let mut d = doc(&lines);
    let num_id = d.numbering_mut().start_new_list(ListSynthesisKind::Number);
    d.styles.insert(
        "Heading1".into(),
        ParagraphStyle {
            id: "Heading1".into(),
            name: "heading 1".into(),
            para: ParaProperties {
                list_item: Some(NumPr {
                    num_id: Some(num_id),
                    ilvl: Some(0),
                }),
                ..ParaProperties::default()
            },
            ..ParagraphStyle::default()
        },
    );
    d.set_paragraph_style(at(0), at(heads.len() as u32 - 1), Some("Heading1".into()))
}

#[test]
fn a_numbered_heading_joins_the_headings_of_the_document_it_is_pasted_into() {
    let (a, b) = (report(&["Scope"], "a"), report(&["Aim", "Method"], "b"));
    let html = to_clipboard_html(&blocks(&a, 0, 1), &a).html;
    let mut adopt = HtmlTarget::new(&b);
    let parsed = from_html_blocks_into(&html, &mut adopt);
    assert!(adopt.finish().numbering.is_none(), "no list is added");
    let p = paras(&parsed)[0].clone();
    assert_eq!(
        p.list_item,
        Some(ListItem {
            num_id: num(&b, 0),
            ilvl: 0
        })
    );
    assert_eq!(p.direct_overrides.list_item, None, "through its style");
}

#[test]
fn other_applications_read_where_a_list_starts_and_its_format() {
    let mut d = numbered(&["a", "b", "c", "d"]);
    let html = |d: &DocumentTree, from, to| to_clipboard_html(&blocks(d, from, to), d).html;
    assert!(
        html(&d, 2, 4).contains(" start=\"3\">"),
        "{}",
        html(&d, 2, 4)
    );
    assert!(
        !html(&d, 0, 4).contains("start="),
        "one is what a browser starts at"
    );
    let num_id = num(&d, 0);
    let abs = d.numbering.num_instances[&num_id].abstract_num_id;
    for (fmt, text, kind, marker) in [
        (NumFmt::LowerLetter, "%1)", "a", "c)"),
        (NumFmt::UpperRoman, "Part %1", "I", "Part III"),
    ] {
        let level = &mut d
            .numbering_mut()
            .abstract_nums
            .get_mut(&abs)
            .expect("abstract")
            .levels[0];
        level.num_fmt = fmt;
        level.lvl_text = text.into();
        d = d.with_list_markers_refreshed();
        let shown = d.blocks[2]
            .as_paragraph()
            .and_then(|p| p.resolved_marker.clone());
        assert_eq!(shown.as_deref(), Some(marker));
        let written = html(&d, 2, 4);
        assert!(
            written.contains(&format!(
                " start=\"3\" type=\"{kind}\" data-leveltext=\"{text}\">"
            )),
            "{written}"
        );
    }
}

#[test]
fn a_nested_number_starts_at_its_own_level() {
    let mut d = numbered(&["a", "b", "c"]);
    let num_id = num(&d, 0);
    let abs = d.numbering.num_instances[&num_id].abstract_num_id;
    d.numbering_mut()
        .abstract_nums
        .get_mut(&abs)
        .expect("abstract")
        .levels[1]
        .lvl_text = "%1.%2".into();
    let d = d.change_list_level_on_range(at(1), at(2), 1);
    let shown = |i: usize| {
        d.blocks[i]
            .as_paragraph()
            .and_then(|p| p.resolved_marker.clone())
    };
    let marker = shown(2).expect("a marker");
    assert!(marker.starts_with("1."), "{marker}");
    let html = to_clipboard_html(&blocks(&d, 2, 3), &d).html;
    assert!(html.contains(" start=\"2\""), "{marker}: {html}");
}

/// Issue #977 — a text file shows the numbers the page shows.
#[test]
fn a_text_file_has_the_numbers_of_its_lists() {
    let d = numbered(&["a", "b", "text"]).clear_list_item_on_range(at(2), at(2));
    assert_eq!(d.to_plain_text_file(), "1.\ta\n2.\tb\ntext");
    assert_eq!(d.to_plain_text(), "a\nb\ntext", "the text itself has none");
}
