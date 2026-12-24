//! Issues #871 / #1041 — the manual page break and the column break outside
//! the editor's own model: HTML.

use crate::html::{from_html_blocks, to_clipboard_html};
use crate::{Block, DocumentTree, Paragraph, SpanStyle};

fn pasted(html: &str) -> Vec<Paragraph> {
    from_html_blocks(html)
        .into_iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p),
            Block::Table(_) => None,
        })
        .collect()
}

fn texts(html: &str) -> Vec<String> {
    pasted(html).into_iter().map(|p| p.text).collect()
}

/// Both breaks leave as Word's markup and come back as the breaks, also the
/// paragraph that holds nothing else.
#[test]
fn a_copied_break_is_pasted_back() {
    let doc = DocumentTree::from_paragraphs(["ab", "\u{c}", "cd\u{e}ef"].map(str::to_owned));
    let blocks: Vec<Block> = doc.blocks.iter().cloned().collect();
    let html = to_clipboard_html(&blocks, &doc).html;
    assert!(!html.contains(['\u{c}', '\u{e}']), "{html:?}");
    assert!(html.contains("page-break-before:always"), "{html}");
    assert!(html.contains("mso-column-break-before:always"), "{html}");
    assert_eq!(texts(&html), ["ab", "\u{c}", "cd\u{e}ef"]);
}

/// As Word writes them, as a browser rewrites them, and in what formats the
/// text around them.
#[test]
fn a_break_is_read_as_others_write_it() {
    let word = "<p class=MsoNormal>Alpha</p>\r\n<span style='font-size:11.0pt'><br clear=all \
                style='mso-special-character:line-break;page-break-before:always'>\r\n</span>\r\n\
                <p class=MsoNormal>two</p>";
    assert_eq!(texts(word), ["Alpha", "\u{c}", "two"]);
    let column = "<p>a<br clear=all style='mso-column-break-before:always'>b</p>";
    assert_eq!(texts(column), ["a\u{e}b"]);
    assert_eq!(
        texts("<p>a<br style=\"break-before: column;\">b</p>"),
        ["a\u{e}b"]
    );
    assert_eq!(
        texts("<p>a<br clear=\"all\" style=\"break-before: page;\">b</p>"),
        ["a\u{c}b"]
    );

    let p = pasted("<p><b>a<br style='page-break-before:always'>b</b></p>").remove(0);
    let bold = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    assert_eq!(p.style_at(1), bold.with_cs_twins());
    assert_eq!(p.spans.len(), 1);
    let p = pasted("<p><a href='https://a.example/'>a<br style='page-break-before:always'>b</a>");
    assert_eq!(p[0].hyperlinks.len(), 1, "one link");
}

/// Every other `<br>` is what it was; white space is no break.
#[test]
fn a_line_break_is_no_page_break() {
    let auto = "<p>a<br style='page-break-before:auto'>b</p>";
    assert_eq!(texts(auto), texts("<p>a<br>b</p>"));
    assert_eq!(texts("<p>a\u{c}b</p>"), ["a b"]);
    assert!(texts("<p>\u{c}</p>").is_empty());
}
