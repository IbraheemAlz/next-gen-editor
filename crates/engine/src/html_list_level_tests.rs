//! Issue #1063 — a pasted list shows in front of its items what its source
//! shows: `a)`, `(4)`, `1.2`, a tick.

use super::*;
use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{Block, DocumentTree, ListItem, Paragraph};

/// `html` pasted into `target` in the place of its text.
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

fn empty() -> DocumentTree {
    DocumentTree::from_blocks(Vec::new())
}

fn items(doc: &DocumentTree) -> Vec<&Paragraph> {
    let items = doc.blocks.iter().filter_map(Block::as_paragraph);
    items.filter(|p| p.list_item.is_some()).collect()
}

/// What stands in front of the items.
fn shown(doc: &DocumentTree) -> Vec<String> {
    let marker = |p: &&Paragraph| p.resolved_marker.clone().unwrap_or_default();
    let items = items(doc);
    items
        .iter()
        .map(|p| marker(p).trim_end().to_string())
        .collect()
}

fn level(doc: &DocumentTree, nth: usize) -> LvlDef {
    let item = items(doc)[nth].list_item.expect("an item");
    let level = doc.numbering.level_for(item.num_id, item.ilvl);
    level.expect("its level").clone()
}

/// A copy from Word: the rules of list `l0`, and one item per level named.
fn word(rules: &str, levels: &[u8]) -> String {
    let item = |level: &u8| {
        format!(
            "<p class=MsoListParagraph style='mso-list:l0 level{level} lfo1'>\
             <![if !supportLists]><span style='mso-list:Ignore'>?</span><![endif]>x</p>"
        )
    };
    let items: String = levels.iter().map(item).collect();
    format!(
        "<html><head><style>\n<!--\n /* The document's list definitions */\n\
         @list l0\n\t{{mso-list-id:1203052880;}}\n{rules}\n-->\n</style></head>\
         <body><!--StartFragment-->{items}<!--EndFragment--></body></html>"
    )
}

#[test]
fn a_list_from_word_keeps_its_text_its_start_and_its_format() {
    let rules = "@list l0:level1\n\t{mso-level-start-at:4; mso-level-number-format:alpha-lower;\n\
                 \tmso-level-text:\"%1\\)\"; mso-level-tab-stop:none; text-indent:-.25in;}\n\
                 @list l0:level2\n\t{mso-level-number-format:roman-upper; mso-level-text:\"\\(%2\\)\";}\n\
                 @list l0:level3\n\t{mso-level-text:\"%1\\.%2\\.%3\";}\n\
                 @list l0:level4\n\t{mso-level-text:\"Article \\201C%4\\201D\";}\n";
    let doc = pasted(&word(rules, &[1, 1, 2, 2, 3, 4, 1]), &empty());
    let want = [
        "d)",
        "e)",
        "(I)",
        "(II)",
        "e.II.1",
        "Article \u{201C}1\u{201D}",
        "f)",
    ];
    assert_eq!(shown(&doc), want);
    /* A level no rule is for is numbered as in a new list. */
    let doc = pasted(&word("", &[1, 1]), &empty());
    assert_eq!(shown(&doc), ["1.", "2."]);
}

/// `1.1` quotes the number of a level that has no item in the copy.
#[test]
fn a_level_without_an_item_counts_too() {
    let rules = "@list l0:level1 {mso-level-start-at:3; mso-level-text:\"%1\";}\n\
                 @list l0:level2 {mso-level-start-at:7; mso-level-text:\"%1\\.%2\";}";
    let doc = pasted(&word(rules, &[2, 2]), &empty());
    assert_eq!(shown(&doc), ["3.7", "3.8"]);
}

#[test]
fn a_list_from_word_keeps_its_bullets() {
    let rules = "@list l0:level1 {mso-level-number-format:bullet; mso-level-text:\\F0FC;\n\
                 \tfont-family:Wingdings;}\n\
                 @list l0:level2 {mso-level-number-format:bullet; mso-level-text:o;\n\
                 \tfont-family:\"Courier New\",serif;}\n\
                 @list l0:level3 {mso-level-number-format:bullet; mso-level-text:\\2013;\n\
                 \tfont-family:\"Calibri\",sans-serif;}\n\
                 @list l0:level4 {mso-level-text:\"%4\\)\";}";
    let doc = pasted(&word(rules, &[1, 2, 3, 4]), &empty());
    assert_eq!(shown(&doc), ["\u{2714}", "o", "\u{2013}", "1)"]);
    let nums: Vec<u32> = items(&doc)
        .iter()
        .filter_map(|p| p.list_item)
        .map(|item| item.num_id)
        .collect();
    assert_eq!(nums, [nums[0]; 4], "one list, whatever its levels are");
    assert_eq!(level(&doc, 0).marker_font.as_deref(), Some("Wingdings"));
    assert_eq!(level(&doc, 0).marker_style, None, "a symbol font is a code");
    let face = level(&doc, 1).marker_style.and_then(|s| s.font_family);
    assert_eq!(face.expect("a face").display_name(), "Courier New");
}

/// The bullets every new list has are shared; one with others gets its own.
#[test]
fn other_bullets_leave_the_lists_of_the_document_alone() {
    let mut target = empty();
    let own = target
        .numbering_mut()
        .start_new_list(ListSynthesisKind::Bullet);
    let before = target.numbering.level_for(own, 0).cloned();
    let stock = "@list l0:level1 {mso-level-number-format:bullet; mso-level-text:\\F0B7;\n\
                 \tfont-family:Symbol;}";
    let doc = pasted(&word(stock, &[1]), &target);
    assert_eq!(shown(&doc), ["\u{2022}"]);
    let ticks = |level| {
        format!(
            "@list l0:level{level} {{mso-level-number-format:bullet; mso-level-text:\\F0FC;\n\
             \tfont-family:Wingdings;}}\n"
        )
    };
    for html in [
        word(&(1..=9).map(ticks).collect::<String>(), &[1, 1]),
        web("ul", "\u{F0FC}", "Wingdings", "")
            + &web("ul", "\u{F0FC}", "Wingdings", "")
                .replace("data-listid=\"3\"", "data-listid=\"4\""),
    ] {
        let doc = pasted(&html, &target);
        assert_eq!(shown(&doc), ["\u{2714}", "\u{2714}"]);
        assert_eq!(doc.numbering.level_for(own, 0).cloned(), before);
        /* Pasted again, they are the bullets of the first time. */
        let again = pasted(&html, &doc);
        assert_eq!(
            again.numbering.abstract_nums.len(),
            doc.numbering.abstract_nums.len()
        );
    }
}

/// An item as Word for the web copies it.
fn web(tag: &str, text: &str, font: &str, more: &str) -> String {
    format!(
        "<div class=\"ListContainerWrapper\"><{tag} {more} role=\"list\">\
         <li data-leveltext=\"{text}\" data-font=\"{font}\" data-listid=\"3\" \
         data-aria-posinset=\"1\" data-aria-level=\"1\" role=\"listitem\"><p>x</p></li>\
         </{tag}></div>"
    )
}

#[test]
fn a_list_from_word_for_the_web_keeps_them_too() {
    let one = |tag: &str, text: &str, font: &str, more: &str| {
        shown(&pasted(&web(tag, text, font, more), &empty())).concat()
    };
    assert_eq!(one("ol", "%1)", "Aptos", "type=\"a\" start=\"4\""), "d)");
    assert_eq!(one("ol", "(%1)", "Aptos", ""), "(1)");
    assert_eq!(one("ol", "%1.", "Aptos", "type=\"I\""), "I.");
    assert_eq!(one("ul", "\u{F0B7}", "Symbol", ""), "\u{2022}");
    assert_eq!(one("ul", "\u{F0D8}", "Wingdings", ""), "\u{27A2}");
    assert_eq!(one("ul", "o", "Courier New", ""), "o");
    /* Deeper down, with its own number and without it. */
    let deep = |text: &str| {
        let html = web("ol", text, "Aptos", "type=\"a\"");
        let html = html.replace("data-aria-level=\"1\"", "data-aria-level=\"2\"");
        shown(&pasted(&html, &empty())).concat()
    };
    assert_eq!(deep("%2)"), "a)");
    assert_eq!(deep("%1.%2"), "1.a");
    assert_eq!(deep("%1)"), "a.");
}

/// Our own copy says what HTML has no words for.
#[test]
fn a_list_of_ours_keeps_its_look_in_another_document() {
    let mut source = empty();
    let mut marked = |level: LvlDef| {
        let mut levels: Vec<LvlDef> = (0..9)
            .map(|i| stock_level(ListSynthesisKind::Number, i))
            .collect();
        let ilvl = level.ilvl;
        levels[usize::from(ilvl)] = level;
        let num_id = source.numbering_mut().start_list_of(levels);
        let mut p = Paragraph::typed("x");
        p.list_item = Some(ListItem { num_id, ilvl });
        Block::Paragraph(p)
    };
    let number = |text: &str, num_fmt| LvlDef {
        lvl_text: text.into(),
        num_fmt,
        ..stock_level(ListSynthesisKind::Number, 0)
    };
    let blocks = vec![
        marked(number("%1)", NumFmt::LowerLetter)),
        marked(number("\u{00AB}%1\u{00BB}", NumFmt::Decimal)),
        marked(LvlDef {
            marker_font: Some("Wingdings".into()),
            ..number("\u{F0FC}", NumFmt::Bullet)
        }),
        marked(number("%1.", NumFmt::Decimal)),
        marked(number("\u{2022}", NumFmt::Bullet)),
    ];
    source.blocks = blocks.iter().cloned().collect();
    let source = source.with_list_markers_refreshed();
    let want = ["a)", "\u{00AB}1\u{00BB}", "\u{2714}", "1.", "\u{2022}"];
    assert_eq!(shown(&source), want);
    let blocks: Vec<Block> = source.blocks.iter().cloned().collect();
    let html = to_clipboard_html(&blocks, &source).html;
    assert_eq!(html.matches("data-leveltext").count(), 3, "{html}");
    assert_eq!(shown(&pasted(&html, &empty())), want);
}

/// It is somebody else's text.
#[test]
fn a_text_no_level_can_have_is_left_out() {
    let one = |declared: &str| {
        let rules = format!("@list l0:level1 {{{declared}}}");
        shown(&pasted(&word(&rules, &[1]), &empty())).concat()
    };
    let nine = "%1".repeat(9);
    assert_eq!(one(&format!("mso-level-text:\"{nine}\"")), "1".repeat(9));
    assert_eq!(one(&format!("mso-level-text:\"{nine}%1\"")), "1.");
    assert_eq!(one("mso-level-text:\"%1.%2\""), "1.", "a deeper level");
    assert_eq!(
        one(&format!("mso-level-text:\"{}\"", "x".repeat(64))),
        "x".repeat(64)
    );
    assert_eq!(one(&format!("mso-level-text:\"{}\"", "x".repeat(65))), "1.");
    assert_eq!(
        one("mso-level-text:\"%1\\1 \\0 \\7F-\""),
        "1\u{7F}-",
        "no control character"
    );
    assert_eq!(
        one("mso-level-text:\"%1\\FFFF\""),
        "1.",
        "no character at all"
    );
    assert_eq!(one("mso-level-text:\"\\110000 %1\\D800\""), "1");
    /* A `}` or a quote in the text is no end of the rule. */
    assert_eq!(one("mso-level-text:\"%1}\"; mso-level-start-at:3"), "3}");
    assert_eq!(one("mso-level-text:\"\\\"%1\\\"\""), "\"1\"");
    for (said, start) in [("-5", 0), ("99999", 32_767), ("99999999999", 1), ("x", 1)] {
        let declared = format!("mso-level-start-at:{said}; mso-level-text:\"%1\"");
        assert_eq!(one(&declared), start.to_string(), "{said}");
    }
    /* A bullet nobody can draw, and none at all. */
    let bullet = |more: &str| one(&format!("mso-level-number-format:bullet; {more}"));
    for more in [
        "mso-level-text:\\F0B7; font-family:Webdings",
        "mso-level-text:\\F0B7",
        "mso-level-text:\" \"",
        "mso-level-text:\"\"",
        "",
    ] {
        assert_eq!(bullet(more), "\u{2022}", "{more}");
    }
    /* A sheet that ends in the middle. */
    for cut in [
        "@list",
        "@list l0:level1",
        "@list l0:level1 {mso-level-text:\"",
        "@list l0:level1 {mso",
    ] {
        let _ = sheet_levels(&[cut]);
    }
}
