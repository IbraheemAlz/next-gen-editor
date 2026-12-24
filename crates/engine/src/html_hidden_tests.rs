//! Issue #981 — what the source of a paste or of a `.html` file hides. Each
//! input is markup as the named application writes it, built here.

use super::{Hiding, hides};
use crate::html::{from_html, from_html_blocks, from_html_document};
use crate::html_css::Sheet;
use crate::{Block, Paragraph, SpanStyle};

fn displayed(html: &str) -> String {
    super::displayed(html, &Sheet::default()).into_owned()
}

/// What an element with the tag `body` does, without a style sheet.
fn tag_hides(body: &str) -> Hiding {
    let css = Sheet::default().declared("p", body).into_owned();
    hides(body, &css)
}

fn texts(html: &str) -> Vec<String> {
    from_html(html).into_iter().map(|p| p.text).collect()
}

fn hidden_part(p: &Paragraph) -> Vec<&str> {
    let gone = |s: &SpanStyle| s.vanish == Some(true);
    let spans = p.spans.iter().filter(|s| gone(&s.style));
    spans
        .map(|s| &p.text[s.start as usize..s.end as usize])
        .collect()
}

#[test]
fn what_is_not_displayed_stays_out() {
    for (html, want) in [
        // A mail's preheader, a closed menu.
        (
            r#"<div style="display:none;max-height:0">preheader</div><p>Hello</p>"#,
            vec!["Hello"],
        ),
        (
            r#"<nav hidden><a href="/a">Menu</a></nav><p>Text</p>"#,
            vec!["Text"],
        ),
        (
            r#"<p>a<span style="DISPLAY : None !important">x<b>y</b></span>b</p>"#,
            vec!["ab"],
        ),
        // The same element inside it, and markup that only looks like its end.
        (
            r#"<div hidden>1<div>2</div>3<!-- </div> --><style>a:after{content:"</div>"}</style>4</div><p>5</p>"#,
            vec!["5"],
        ),
        // Elements HTML lets go unclosed.
        ("<p hidden>x<b>y</b><br>z<p>shown", vec!["shown"]),
        (
            "<ul><li hidden>x<ul><li>y</ul><li>shown</ul><p>z",
            vec!["shown", "z"],
        ),
        ("<p>shown<p hidden>x", vec!["shown"]),
        // Not hidden: another attribute, another value, a word in a value.
        (
            r#"<p aria-hidden="true" title="a hidden b">1</p>"#,
            vec!["1"],
        ),
        (r#"<p style="display:block">1</p>"#, vec!["1"]),
        // Nothing closes it: broken markup does not cost the text behind it.
        ("<div hidden>1<p>2</p>", vec!["1", "2"]),
        // A page that shows itself only once its scripts ran.
        (
            r#"<body style="display:none"><p>page</p></body>"#,
            vec!["page"],
        ),
    ] {
        assert_eq!(texts(html), want, "{html}");
    }
    // A `<` in the text is no tag.
    let bare = "1 < b <span hidden>x</span>2 <b>3</b>";
    assert_eq!(displayed(bare), "1 < b 2 <b>3</b>");
    let file = r#"<html><head><title>t</title></head><body style="display:none"><p hidden>x</p><p>y</p></body></html>"#;
    let doc = from_html_document(file);
    assert_eq!(doc.blocks.len(), 1);
}

/// The row a spreadsheet writes to size its columns, a hidden column, a
/// hidden picture: none leaves a row, a cell or a line behind.
#[test]
fn a_hidden_row_cell_or_picture_goes_as_a_whole() {
    let html = r#"<table><tr><td>a</td><td hidden>b<td>c</td></tr><tr height=0 style='display:none'><td width=64></td><td></td><td></td></tr></table><p>x<img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" style="display:none"></p>"#;
    let blocks = from_html_blocks(html);
    let [Block::Table(t), Block::Paragraph(p)] = blocks.as_slice() else {
        panic!("{blocks:?}");
    };
    assert_eq!(t.rows.len(), 1);
    assert_eq!(t.rows[0].cells.len(), 2);
    assert_eq!((p.text.as_str(), p.inline_objects.len()), ("x", 0));
}

/// Word's own hidden text comes in as hidden text: the words, a picture
/// among them, and the mark when the source hides it too.
#[test]
fn text_word_hides_comes_in_hidden() {
    let html = "<p class=MsoNormal>Price <span style='display:none;mso-hide:all'>our cost is <b>40</b> </span>is 100<o:p></o:p></p>\
                <p class=MsoNormal><span style='mso-hide:all;display:none'>all of it<o:p></o:p></span></p>\
                <div style='display:none;mso-hide:all'><p>in a hidden box</p></div><p>end</p>";
    let paras = from_html(html);
    let [price, all, boxed, end] = paras.as_slice() else {
        panic!("{paras:?}");
    };
    assert_eq!(price.text, "Price our cost is 40 is 100");
    assert_eq!(hidden_part(price).concat(), "our cost is 40 ");
    assert_eq!(price.mark_style, None);
    for (p, text) in [(all, "all of it"), (boxed, "in a hidden box")] {
        assert_eq!(hidden_part(p), [text]);
        let mark = p.mark_style.as_deref().expect("a hidden mark");
        assert_eq!(mark.vanish, Some(true));
    }
    assert_eq!((hidden_part(end), &end.mark_style), (vec![], &None));
    let link = "<p>a<a href='https://a.b' style='display:none;mso-hide:all'>b</a>c</p>";
    assert_eq!(hidden_part(&from_html(link)[0]), ["b"]);

    let picture = "<p>a<span style='display:none;mso-hide:all'><hr data-nge-line='1'>b</span></p>";
    let joined: String = from_html(picture).iter().flat_map(hidden_part).collect();
    assert_eq!(joined, "\u{FFFC}b");
}

/// `mso-hide:all` alone hides from Word what every browser shows: the button
/// of a mail, which Word gets in another form.
#[test]
fn what_only_word_is_told_to_hide_shows() {
    let p = &from_html(r#"<p><a href="https://a.b" style="mso-hide:all">Buy</a></p>"#)[0];
    assert_eq!((p.text.as_str(), hidden_part(p).len()), ("Buy", 0));
}

/// The scan costs one look at the markup, whatever it nests or leaves open.
#[test]
fn hostile_markup_is_read_once() {
    let many = |s: &str| s.repeat(60_000);
    for html in [
        many("<div hidden>"),
        many("<p hidden>x"),
        many("<x hidden></x>"),
        many("<a hidden='"),
        many("<!-- hidden"),
        many("<style hidden>"),
        format!("<div hidden>{}", many("<div>")),
        format!("<li hidden>{}", many("</b>")),
    ] {
        let _ = displayed(&html);
    }
    // Attributes that end nowhere, or in the middle of a character.
    for body in [
        "p =",
        "p ='",
        "p hidden",
        "p é=é hidden=",
        "p style=display:none",
        "p /",
    ] {
        let _ = tag_hides(body);
    }
    assert_eq!(tag_hides("p é=é hidden="), Hiding::Gone);
    assert_eq!(tag_hides("p style=display:none"), Hiding::Gone);
}
