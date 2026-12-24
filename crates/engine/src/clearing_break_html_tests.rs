//! Issue #1352 — a "Text Wrapping" break that is copied is one where it is
//! pasted, in the same document and in another one; what says nothing of the
//! kind is the line break it was.

use super::BreakClear::{self, All, Leading, Trailing};
use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{Block, BlockPath, DocumentTree, LogicalPos, Paragraph, TextDirection};

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

/// A paragraph of `text` whose line breaks at the bytes of `clears` clear that.
fn paragraph(text: &str, clears: &[(u32, BreakClear)], rtl: bool) -> Paragraph {
    let mut p = Paragraph {
        text: text.into(),
        ..Paragraph::default()
    };
    if rtl {
        p.props.direction = Some(TextDirection::Rtl);
    }
    for (at, clear) in clears {
        p.add_marker(clear.marker(*at));
    }
    p
}

fn read(html: &str) -> Vec<Block> {
    let other = DocumentTree::from_text("");
    from_html_blocks_into(html, &mut HtmlTarget::new(&other))
}

fn copied(tree: &DocumentTree, from: u32, to: u32) -> String {
    let blocks = tree.slice_blocks(at(from), at(to));
    to_clipboard_html(&blocks, tree).html
}

#[test]
fn a_break_that_clears_is_one_again_where_it_is_pasted() {
    let text = "a\u{2028}b\u{2028}c\u{2028}\u{2028}d";
    let clears = [(1, All), (9, Leading), (12, Trailing)];
    for rtl in [false, true] {
        let tree = DocumentTree::from_blocks([Block::Paragraph(paragraph(text, &clears, rtl))]);
        let html = copied(&tree, 0, 16);
        let p = read(&html)[0].as_paragraph().expect("text").clone();
        assert_eq!(p.text, text, "{html}");
        assert_eq!(p.clearing_breaks(), clears, "{html}");
        /* The sides of the page, for a browser. */
        let sides = if rtl {
            ["right", "left"]
        } else {
            ["left", "right"]
        };
        let places = sides.map(|side| html.find(&format!("<br clear=\"{side}\"")));
        assert!(places[0].is_some() && places[0] < places[1], "{html}");
        /* Put into the middle of other text. */
        let target = DocumentTree::from_text("onetwo");
        let (after, caret) = target.insert_rich_blocks(at(3), &read(&html));
        let p = after.paragraph_at_path(&BlockPath::top(0)).expect("text");
        assert_eq!(p.text, format!("one{text}two"));
        assert_eq!(p.clearing_breaks(), clears.map(|(at, c)| (at + 3, c)));
        assert_eq!(caret, at(19));
    }
}

/// Selected in part, copied out of its text and at the end of a paragraph.
#[test]
fn it_goes_along_when_it_is_selected_and_only_then() {
    let tree = DocumentTree::from_blocks([Block::Paragraph(paragraph(
        "one\u{2028}two",
        &[(3, All)],
        false,
    ))]);
    let clears = |from, to| {
        let html = copied(&tree, from, to);
        let p = read(&html)[0].as_paragraph().expect("text").clone();
        (p.text.clone(), p.clearing_breaks())
    };
    assert_eq!(clears(2, 7), ("e\u{2028}t".into(), vec![(1, All)]));
    assert_eq!(clears(1, 6), ("ne\u{2028}".into(), vec![(2, All)]));
    assert_eq!(clears(0, 3), ("one".into(), vec![]));
    assert_eq!(clears(6, 9), ("two".into(), vec![]));
}

/// Markup of other programs: a page break clears nothing, a word nobody knows
/// is none, and an ordinary line break stays one.
#[test]
fn only_a_line_break_that_says_so_clears() {
    let said = |br: &str| {
        let blocks = read(&format!("<p>a{br}b</p>"));
        let p = blocks[0].as_paragraph().expect("text");
        (p.text.clone(), p.clearing_breaks())
    };
    let line = || "a\u{2028}b".to_string();
    for all in [
        "<br clear=all>",
        "<BR CLEAR='ALL'>",
        "<br clear=\" all \"/>",
    ] {
        assert_eq!(said(all), (line(), vec![(1, All)]), "{all}");
    }
    for none in [
        "<br>",
        "<br clear>",
        "<br clear=none>",
        "<br clear=\"x&quot;\">",
    ] {
        assert_eq!(said(none), (line(), vec![]), "{none}");
        let html = to_clipboard_html(
            &read(&format!("<p>a{none}b</p>")),
            &DocumentTree::from_text(""),
        );
        assert!(html.html.contains("a<br>b"), "{}", html.html);
    }
    let page = "<br clear=all style='mso-special-character:line-break;page-break-before:always'>";
    assert_eq!(said(page), ("a\u{c}b".into(), vec![]));
    /* The end of the last line is no break, whatever it clears. */
    let blocks = read("<p>a<br clear=all></p><p>b<br clear=all><br></p>");
    let ps = blocks.iter().filter_map(Block::as_paragraph);
    let ps: Vec<_> = ps.map(|p| (p.text.as_str(), p.clearing_breaks())).collect();
    assert_eq!(ps, [("a", vec![]), ("b\u{2028}", vec![(1, All)])]);
}
