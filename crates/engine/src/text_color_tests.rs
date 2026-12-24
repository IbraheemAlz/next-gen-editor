//! Issue #1070 — "Automatic" is a text colour like any other: it covers what a
//! style gives, travels through the Format Painter and the clipboard, and names
//! no colour itself.

use super::*;
use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{Block, LogicalPos, ParagraphStyle, RangeTarget};

const BLUE: [u8; 4] = [0, 0, 255, 255];

fn colored(color: [u8; 4]) -> SpanStyle {
    SpanStyle {
        color: Some(color),
        ..Default::default()
    }
}

/// `texts`, with a default style that says nothing and "Heading1" in blue.
fn doc(texts: &[&str]) -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()));
    let style = |id: &str, run| ParagraphStyle {
        id: id.into(),
        name: id.into(),
        is_default: id == "Normal",
        run,
        ..Default::default()
    };
    d.styles
        .insert("Normal".into(), style("Normal", SpanStyle::default()));
    d.styles
        .insert("Heading1".into(), style("Heading1", colored(BLUE)));
    d
}

fn heading(d: &DocumentTree, block: u32) -> DocumentTree {
    let at = LogicalPos::new(BlockPath::top(block), 0);
    d.set_paragraph_style(at.clone(), at, Some("Heading1".into()))
}

fn own(d: &DocumentTree, block: u32) -> SpanStyle {
    d.nth_paragraph(block).expect("p").style_at(0)
}

/// What a level says about the colour, folded over a style's.
fn painted_in(d: &DocumentTree, block: u32) -> Option<[u8; 4]> {
    let p = d.nth_paragraph(block).expect("p");
    d.resolve_text_style(p.style_id.as_deref(), Some(&p.style_at(0)))
        .resolve_color(None)
}

#[test]
fn automatic_covers_the_levels_below_and_names_nothing() {
    let theme = SpanStyle {
        color_theme: Some(Box::new(crate::theme::ThemeColorRef {
            color: "accent1".into(),
            ..Default::default()
        })),
        ..colored(BLUE)
    };
    for below in [colored(BLUE), theme.clone()] {
        let out = below.merged_with(colored(AUTOMATIC));
        assert_eq!(
            (out.color, out.color_theme.clone()),
            (Some(AUTOMATIC), None)
        );
        assert_eq!((out.named_color(), out.resolve_color(None)), (None, None));
        assert!(out.says_color());
        /* And is covered itself. */
        assert_eq!(
            out.merged_with(colored(BLUE)).resolve_color(None),
            Some(BLUE)
        );
    }
    let untouched = theme.clone().merged_with(SpanStyle::default());
    assert_eq!(untouched, theme);
    assert_eq!(text_color([9, 9, 9, 0]), AUTOMATIC);
    assert_eq!(text_color(BLUE), BLUE);
}

/// The painter hands on "no colour of its own", not the black it had there.
#[test]
fn the_painter_takes_automatic_along() {
    let d = heading(&doc(&["plain", "title", "plain"]), 1);
    /* Part of a paragraph: its style stays. */
    let part = |block| RangeTarget {
        path: BlockPath::top(block),
        lo: 0,
        hi: 3,
        mark: false,
    };
    let defaults = SpanStyle::default();
    let copied = d
        .copy_formatting(&[part(0)], &defaults)
        .expect("something to copy");
    let paint = |block| d.try_paste_formatting(&[part(block)], &copied, &defaults, None);
    let title = paint(1).expect("painted");
    assert_eq!(own(&title, 1).color, Some(AUTOMATIC));
    assert_eq!(painted_in(&title, 1), None);
    /* Plain text already looks like it. */
    assert!(paint(2).is_none());
}

/// Word for the web writes `color: windowtext` on every run: it says something
/// only where a style of the paragraph gives a colour.
#[test]
fn html_says_windowtext_for_automatic() {
    let d = doc(&["title"]);
    let paste = |html: &str| {
        let mut target = HtmlTarget::new(&d);
        let blocks = from_html_blocks_into(html, &mut target);
        blocks[0].as_paragraph().expect("p").clone()
    };
    let run = "<span style=\"color:windowtext\">x</span>";
    let plain = paste(&format!("<p>{run}</p>"));
    assert_eq!((plain.style_at(0).color, plain.spans.len()), (None, 0));
    let title = paste(&format!("<h1>{run}</h1>"));
    assert_eq!(title.style_id.as_deref(), Some("Heading1"));
    assert_eq!(title.style_at(0).color, Some(AUTOMATIC));
    /* Red around it is not what the run has. */
    let nested = paste(&format!("<p><span style=\"color:red\">{run}</span></p>"));
    assert_eq!(nested.style_at(0).color, None);

    /* And back: what is copied out of a blue heading. */
    let at = |o| LogicalPos::new(BlockPath::top(0), o);
    let d = heading(&d, 0).apply_style(at(0), at(5), colored(AUTOMATIC));
    let html = to_clipboard_html(&[d.blocks[0].clone()], &d).html;
    assert!(html.contains("color:windowtext"), "{html}");
    let mut target = HtmlTarget::new(&d);
    let back = from_html_blocks_into(&html, &mut target);
    let Block::Paragraph(back) = &back[0] else {
        panic!("a paragraph");
    };
    assert_eq!(back.style_at(0).color, Some(AUTOMATIC));
}

/// "Automatic" on a text that names no colour is no change to review.
#[test]
fn automatic_over_nothing_is_the_same_look() {
    let d = heading(&doc(&["title", "plain"]), 0);
    let changed = |block: u32, color| {
        let target = RangeTarget {
            path: BlockPath::top(block),
            lo: 0,
            hi: 5,
            mark: false,
        };
        let out = d.tracked_apply_style_targets(&[target], colored(color), "A", "2026-12-24");
        out.revision_entries().len()
    };
    assert_eq!(changed(0, AUTOMATIC), 1, "the heading loses its blue");
    assert_eq!(changed(1, AUTOMATIC), 0, "nothing to see");
    assert_eq!(changed(1, BLUE), 1);
}
