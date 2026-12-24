//! Issue #888 — a list of a web page has the numbers the page shows.

use super::MAX_LISTS;
use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::numbering::{ListSynthesisKind, NumFmt};
use crate::{Block, BlockPath, DocumentTree, LogicalPos, Paragraph};

/// `html` as the content of an empty document.
fn opened(html: &str) -> DocumentTree {
    pasted(html, &DocumentTree::from_blocks(Vec::new()))
}

/// `html` as the whole content of a document that has the lists of `target`.
fn pasted(html: &str, target: &DocumentTree) -> DocumentTree {
    let mut adopt = HtmlTarget::new(target);
    let blocks = from_html_blocks_into(html, &mut adopt);
    let mut doc = target.clone();
    doc.blocks = blocks.into_iter().collect();
    if let Some(numbering) = adopt.finish().numbering {
        doc.numbering = numbering;
    }
    doc.with_list_markers_refreshed()
}

fn paras(doc: &DocumentTree) -> Vec<&Paragraph> {
    let mut out = Vec::new();
    crate::visit_rendered_paragraphs(doc.blocks.iter(), &mut Vec::new(), 0, &mut |_, p| {
        out.push(p);
    });
    out
}

/// `level: marker text`, one line per paragraph; the text alone for one in no
/// list.
fn shown(doc: &DocumentTree) -> Vec<String> {
    paras(doc)
        .iter()
        .map(|p| match (p.list_item, &p.resolved_marker) {
            (Some(item), Some(marker)) => {
                format!("{}: {} {}", item.ilvl, marker.trim_end(), p.text.trim())
            }
            _ => p.text.trim().to_string(),
        })
        .collect()
}

fn nums(doc: &DocumentTree) -> Vec<Option<u32>> {
    paras(doc)
        .iter()
        .map(|p| p.list_item.map(|item| item.num_id))
        .collect()
}

#[test]
fn every_list_of_a_page_starts_anew() {
    let doc = opened(
        "<ol><li>one</li><li>two</li></ol><p>plain</p><ol><li>three</li><li>four</li></ol>\
         <ol start=\"7\" type=\"a\"><li>five</li><li>six</li></ol>",
    );
    assert_eq!(
        shown(&doc),
        [
            "0: 1. one",
            "0: 2. two",
            "plain",
            "0: 1. three",
            "0: 2. four",
            "0: g. five",
            "0: h. six"
        ]
    );
    let nums = nums(&doc);
    assert_eq!(nums[0], nums[1]);
    assert_ne!(nums[1], nums[3]);
    assert_ne!(nums[4], nums[5]);
    assert_eq!(doc.numbering.num_instances.len(), 3, "one num each");
}

#[test]
fn a_nested_list_is_a_level_of_the_one_around_it() {
    let doc = opened(
        "<ol><li>a<ol type=i><li>x<li>y</ol><li>b<ol type=i><li>z</ol></li>\
         <ul><li>u</ul></li><li>c</ol>",
    );
    assert_eq!(
        shown(&doc),
        [
            "0: 1. a", "1: i. x", "1: ii. y", "0: 2. b", "1: i. z", "1: ◦ u", "0: 3. c"
        ]
    );
    let nums = nums(&doc);
    assert!(
        [1, 2, 3, 4, 6].iter().all(|&i| nums[i] == nums[0]),
        "{nums:?}"
    );
    assert_ne!(nums[5], nums[0], "the bullets");

    /* Numbers inside bullets, and two lists in one item: every element
    starts anew. */
    let doc = opened(
        "<ul><li>a<ol><li>x<li>y</ol><li>b<ol><li>z</ol><p>then</p><ol><li>w</ol></ul>\
         <ol><li>1<ol type=a><li>p</ol><ol type=A><li>q</ol><li>2</ol>",
    );
    assert_eq!(
        shown(&doc),
        [
            "0: • a", "1: 1. x", "1: 2. y", "0: • b", "1: 1. z", "then", "1: 1. w", "0: 1. 1",
            "1: a. p", "1: A. q", "0: 2. 2"
        ]
    );
}

#[test]
fn an_item_can_say_its_number() {
    let doc = opened(
        "<ol><li>a<li value=5>b<li>c</ol>\
         <ol><li value=1>every<li value=2>one<li value=3>says it</ol>",
    );
    assert_eq!(
        shown(&doc),
        [
            "0: 1. a",
            "0: 5. b",
            "0: 6. c",
            "0: 1. every",
            "0: 2. one",
            "0: 3. says it"
        ]
    );
    assert_eq!(
        doc.numbering.num_instances.len(),
        3,
        "a restart only where the count breaks"
    );
    /* An item with nothing of its own is counted like the others. */
    let doc = opened("<ol><li><ol><li>x</ol><li>y<li></li><li>z</ol>");
    assert_eq!(shown(&doc), ["1: 1. x", "0: 2. y", "0: 4. z"]);
    /* Numbers a list of Word cannot start at. */
    let doc =
        opened("<ol start=-3><li>a</ol><ol start=99999999999><li>b</ol><ol start=x><li>c</ol>");
    assert_eq!(shown(&doc), ["0: 0. a", "0: 32767. b", "0: 1. c"]);
}

#[test]
fn the_style_of_the_page_says_the_format() {
    let doc = opened(
        "<ol style=\"margin:0; list-style-type: upper-roman\"><li>a</ol>\
         <ol style=\"list-style: lower-alpha inside\"><li>b</ol>\
         <ol type=1 style=\"list-style-type:decimal-leading-zero !important\"><li>c</ol>\
         <ol style=\"list-style-type:lower-greek\"><li>d</ol>\
         <ul style=\"list-style-type:decimal\"><li>e</ul>\
         <ol style=\"list-style-type:square\"><li>f</ol>\
         <ol style=\"list-style-type:thai\"><li>g</ol>",
    );
    assert_eq!(
        shown(&doc),
        [
            "0: I. a",
            "0: a. b",
            "0: 01. c",
            "0: 1. d",
            "0: 1. e",
            "0: • f",
            "0: ๑. g"
        ]
    );
    /* Google Docs says it on the item, and nests a list in a list. */
    let doc = opened(
        "<ol><li dir=ltr style=\"list-style-type:decimal;font-size:11pt\" aria-level=1><p>a</p></li>\
         <ol><li style=\"list-style-type:lower-alpha\" aria-level=2><p>b</p></li></ol>\
         <li style=\"list-style-type:decimal\" aria-level=1><p>c</p></li></ol>",
    );
    assert_eq!(shown(&doc), ["0: 1. a", "1: a. b", "0: 2. c"]);
    /* A menu: a list without markers is text. */
    let doc = opened("<ul style=\"list-style:none\"><li>Home</li><li>News<ul><li>x</ul></ul>");
    assert_eq!(shown(&doc), ["Home", "News", "1: ◦ x"]);
}

/// A page whose style sheet says what its lists look like, also when it
/// draws the markers itself (a document exported by Google Docs does).
#[test]
fn the_style_sheet_of_the_page_says_the_format() {
    let doc = opened(
        "<style>ol.r{list-style-type:upper-roman} ul.menu{list-style:none}\n\
         ol.lst-kix_a-0{list-style-type:none}\
         .lst-kix_a-0>li:before{content:\"\" counter(lst-ctn-kix_a-0,decimal) \". \"}\
         ol.lst-kix_a-1{list-style-type:none}\
         .lst-kix_a-1 > li:before{content:\"(\" counter(lst-ctn-kix_a-1,lower-latin) \") \"}\
         ul.lst-kix_b-0{list-style-type:none}.lst-kix_b-0>li:before{content:\"\\0025cf  \"}\
         ul.icons{list-style:none} ul.icons li::before{content:\"\"}\
         ol.own{list-style:none} ol.own li::before{content:counter(n) \".\"}\
         .dash > li:before{content:\"- \"}</style>\
         <ol class=r><li>a</ol><ul class=menu><li>Home</ul>\
         <ol class=\"c1 lst-kix_a-0 start\" start=1><li class=c0><span>b</span></li></ol>\
         <ol class=\"c1 lst-kix_a-1 start\" start=1><li>c</li><li>d</li></ol>\
         <ol class=\"c1 lst-kix_a-0\" start=2><li>e</li></ol>\
         <ul class=\"c1 lst-kix_b-0 start\"><li>f</li></ul>\
         <ul class=icons><li>g</ul><ol class=own><li>h</ol><ol class=dash><li>i</ol>",
    );
    assert_eq!(
        shown(&doc),
        [
            "0: I. a", "Home", "0: 1. b", "0: a. c", "0: b. d", "0: 2. e", "0: • f", "g",
            "0: 1. h", "0: 1. i",
        ]
    );
}

/// The second paragraph of an item has no number, and stands under the text
/// of the first.
#[test]
fn an_item_of_several_paragraphs_has_one_number() {
    let doc = opened(
        "<ol>\n<li>\n<p>one</p>\n<p>more</p>\n<pre>code</pre>\n</li>\n<li><p>two</p></li></ol>\
         <p>after</p>",
    );
    assert_eq!(
        shown(&doc),
        ["0: 1. one", "more", "code", "0: 2. two", "after"]
    );
    let p = paras(&doc);
    let text = p[0].shown_indent().start_twips;
    assert!(text > 0);
    for i in [1, 2] {
        let indent = p[i].shown_indent();
        assert_eq!((indent.start_twips, indent.hanging_twips), (text, 0), "{i}");
        assert_eq!(indent.first_line_twips, 0, "{i}");
    }
    assert_eq!(p[4].shown_indent().start_twips, 0);
}

/// Word for the web copies each item in an `<ol>` of its own and names the
/// list on the item.
#[test]
fn a_list_copied_from_word_for_the_web_is_one_list() {
    let item = |start: u32, id: u32, level: u32, text: &str| {
        format!(
            "<div class=\"ListContainerWrapper\"><ol role=\"list\" start=\"{start}\">\
             <li data-leveltext=\"%1.\" data-listid=\"{id}\" data-aria-posinset=\"{start}\" \
             data-aria-level=\"{level}\" role=\"listitem\"><p>{text}</p></li></ol></div>"
        )
    };
    let doc = opened(&format!(
        "{}{}{}<p>text</p>{}{}",
        item(1, 4, 1, "a"),
        item(1, 4, 2, "x"),
        item(2, 4, 1, "b"),
        item(3, 4, 1, "c"),
        item(5, 6, 1, "other"),
    ));
    assert_eq!(
        shown(&doc),
        [
            "0: 1. a",
            "1: a. x",
            "0: 2. b",
            "text",
            "0: 3. c",
            "0: 5. other"
        ]
    );
    let nums = nums(&doc);
    assert!([1, 2, 4].iter().all(|&i| nums[i] == nums[0]), "{nums:?}");
    assert_ne!(nums[5], nums[0]);
}

/// A lettered list of another document stays lettered; its items count from
/// one, as Word's do.
#[test]
fn a_list_of_another_document_keeps_its_format() {
    let at = |i| LogicalPos::new(BlockPath::top(i), 0);
    let mut source = DocumentTree::from_paragraphs(["a", "b", "c"].map(String::from))
        .toggle_list_on_range(at(0), at(2), ListSynthesisKind::Number);
    let num = nums(&source)[0].expect("a list");
    let mut level = source.numbering.level_for(num, 0).expect("a level").clone();
    level.num_fmt = NumFmt::UpperLetter;
    source.numbering_mut().set_level(num, level);
    let source = source.with_list_markers_refreshed();
    let copied: Vec<Block> = source.blocks.iter().skip(1).cloned().collect();
    let html = to_clipboard_html(&copied, &source).html;
    assert!(html.contains(" start=\"2\" type=\"A\""), "{html}");

    let other = opened("<p>text</p>");
    assert_eq!(shown(&pasted(&html, &other)), ["0: A. b", "0: B. c"]);
    let back = pasted(&html, &source);
    assert_eq!(nums(&back), [Some(num); 2], "home: the list it was in");
}

/// A page of nothing but lists: what is added stays bounded, the text stays.
#[test]
fn the_lists_of_one_page_are_bounded() {
    let n = MAX_LISTS + 500;
    let doc = opened(&"<ol start=3><li>a</ol><ul><li>b</ul>".repeat(n));
    assert_eq!(paras(&doc).len(), 2 * n);
    assert!(paras(&doc).iter().all(|p| p.list_item.is_some()));
    assert!(doc.numbering.num_instances.len() <= MAX_LISTS + 1);

    let doc = opened(&format!("<ol>{}</ol>", "<li value=9>a".repeat(n)));
    assert_eq!(paras(&doc).len(), n);
    assert!(doc.numbering.num_instances.len() <= MAX_LISTS + 1);

    /* An element deeper than any page is belongs to its parent. */
    let deep = shown(&opened(&format!("{}x", "<ol><li>".repeat(5_000))));
    assert!(deep.len() == 1 && deep[0].starts_with("8: "), "{deep:?}");
}
