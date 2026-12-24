//! Issues #1038 / #599 — the characters HTML loses, both ways, and the white
//! space of other programs' markup.

use super::{WhiteSpace, break_char, declared_tabs, declared_white_space, push_text};
use crate::html::from_html;

fn written(text: &str) -> String {
    let mut out = String::new();
    push_text(text, 0, text.len(), &mut out);
    out
}

fn read(html: &str) -> Vec<String> {
    from_html(html).into_iter().map(|p| p.text).collect()
}

/// Shift+Enter is a `<br>`, Word's breaks are Word's, and nothing of the
/// control characters is left in the markup.
#[test]
fn breaks_are_elements() {
    assert_eq!(written("a\u{2028}b"), "a<br>b");
    /* The break at the end needs one more: the last `<br>` of a block only
    ends its last line. */
    assert_eq!(written("a\u{2028}"), "a<br><br>");
    let page = written("a\u{c}b");
    assert!(page.contains("page-break-before:always"), "{page}");
    let column = written("a\u{e}b");
    assert!(
        column.contains("mso-column-break-before:always"),
        "{column}"
    );
    assert!(!(page + &column).contains(|c: char| c.is_control()));
}

/// Whatever the text is, a paragraph holding it reads back as it was.
#[test]
fn a_paragraph_comes_back_character_for_character() {
    for text in [
        "plain",
        "a\u{2028}b",
        "a\u{2028}",
        "\u{2028}a",
        "a\u{2028}\u{2028}\u{2028}b",
        "a\tb",
        "\t\ta",
        "a\t",
        "two  spaces",
        "three   spaces",
        " led",
        "ended ",
        "  ",
        " ",
        "a \u{2028} b",
        "a \t b",
        "a\u{a0}b",
        "a \u{a0} b",
        "\u{a0}",
        "a\u{c}b",
        "\u{c}",
        "a\u{e}b\u{e}",
        "1 < 2 && 3 > 2 &amp; &#65;",
        "\"quoted\" 'and' so",
        "\u{645}\u{631}\u{62d}\u{628}\u{627}  \u{628}\u{643}\u{2028}\u{633}\u{637}\u{631}",
        "\u{1f468}\u{200d}\u{1f469} \u{200f}x\u{200e}",
    ] {
        let html = format!("<p>{}</p>", written(text));
        assert_eq!(read(&html), [text], "{html}");
        /* The same between two others: nothing depends on being first. */
        let html = format!("<p>one</p><p>{}</p><p>two</p>", written(text));
        assert_eq!(read(&html), ["one", text, "two"], "{html}");
    }
}

/// CSS Text 3: a run of white space is one space, none at the edge of a line.
#[test]
fn white_space_collapses_as_a_browser_shows_it() {
    for (html, want) in [
        ("<p>a \n\t b</p>", "a b"),
        ("<p>a\u{a0}\u{a0}\u{a0}b</p>", "a\u{a0}\u{a0}\u{a0}b"),
        ("<p>a \u{a0} b</p>", "a \u{a0} b"),
        ("<p>a\u{2003}\u{2003}b</p>", "a\u{2003}\u{2003}b"),
        /* Over the edges of inline elements. */
        ("<p>a <b> b</b> <i> c</i></p>", "a b c"),
        ("<p>a<b> b</b></p>", "a b"),
        /* Around a line break. */
        ("<p>a <br> b</p>", "a\u{2028}b"),
        ("<p>a<br>\n  b</p>", "a\u{2028}b"),
        /* Kept where the page keeps it. */
        (
            "<p><span style=\"white-space:pre-wrap\">a   b</span>   c</p>",
            "a   b c",
        ),
        ("<p style='white-space:pre-line'>a  \n  b</p>", "a\u{2028}b"),
        (
            "<p><span style='mso-spacerun:yes'>\u{a0}\u{a0} </span>x</p>",
            "   x",
        ),
    ] {
        assert_eq!(read(html), [want], "{html}");
    }
}

/// A `<br>` between two pieces of text is a line break, the last one of a
/// block is none, and one that stands alone is an empty line.
#[test]
fn a_br_is_a_line_break_of_its_paragraph() {
    assert_eq!(read("<p>a<br>b</p>"), ["a\u{2028}b"]);
    assert_eq!(read("<p>a<br/></p>"), ["a"]);
    assert_eq!(read("<p>a<br></p><p>b</p>"), ["a", "b"]);
    assert_eq!(read("<p>a<br><br>b</p>"), ["a\u{2028}\u{2028}b"]);
    assert_eq!(read("<p>a</p><p><br></p><p>b</p>"), ["a", "", "b"]);
    assert_eq!(read("<b>a<br>b</b>"), ["a\u{2028}b"]);
}

#[test]
fn word_says_what_a_break_is() {
    for (css, want) in [
        ("", Some('\u{2028}')),
        ("page-break-before:auto", Some('\u{2028}')),
        ("page-break-before:always", Some('\u{c}')),
        ("break-before: page;", Some('\u{c}')),
        ("break-before: column;", Some('\u{e}')),
        ("mso-column-break-before:always", Some('\u{e}')),
        ("page-break-before:auto;mso-break-type:section-break", None),
        (
            "page-break-before:always;mso-break-type:section-break",
            Some('\u{c}'),
        ),
    ] {
        assert_eq!(break_char(css), want, "{css}");
    }
    assert_eq!(declared_tabs("mso-tab-count:2"), Some(2));
    assert_eq!(declared_tabs("mso-tab-count:1 dotted"), Some(1));
    assert_eq!(declared_tabs("mso-tab-count:9999999"), Some(64));
    assert_eq!(declared_tabs("mso-tab-count:x"), None);
    assert_eq!(
        declared_white_space("white-space:pre;white-space:pre-wrap"),
        Some(WhiteSpace::Keep)
    );
    assert_eq!(declared_white_space("white-space:inherit"), None);
}

/// A `<pre>` keeps its lines and its spaces; the newline behind its tag is
/// none of them.
#[test]
fn a_pre_keeps_its_lines() {
    assert_eq!(
        read("<pre>\nfn main() {\n    x();\n}\n</pre>"),
        ["fn main() {\u{2028}    x();\u{2028}}"]
    );
}

/// Word's tabs, whatever it wrote for the programs that do not know them.
#[test]
fn a_tab_count_is_that_many_tabs() {
    let tabs = "<p>a<span style='mso-tab-count:2'>\u{a0}\u{a0}\u{a0}\u{a0}\u{a0} </span>b</p>";
    assert_eq!(read(tabs), ["a\t\tb"]);
}
