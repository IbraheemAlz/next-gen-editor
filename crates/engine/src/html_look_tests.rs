//! Issue #718 — each look text can have is there again after a copy and a
//! paste, in Latin and in Arabic text; and a line another program switches off
//! is none.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{
    Block, BorderStyle, DocumentTree, FontFamily, Paragraph, SpanStyle, StyleRun, UnderlineStyle,
    VertAlign,
};

fn pasted(html: &str) -> Vec<Block> {
    let doc = DocumentTree::from_text("");
    from_html_blocks_into(html, &mut HtmlTarget::new(&doc))
}

fn looks() -> Vec<SpanStyle> {
    let s = SpanStyle::default;
    let family = FontFamily::from_display_name;
    let mut out = vec![
        SpanStyle {
            caps: Some(true),
            ..s()
        },
        SpanStyle {
            small_caps: Some(true),
            ..s()
        },
        SpanStyle {
            strike: Some(true),
            color: Some([192, 0, 0, 255]),
            bg_color: Some([255, 255, 0, 255]),
            ..s()
        },
        /* The two halves of Word's font settings, alike and apart. */
        SpanStyle {
            bold: Some(true),
            bold_cs: Some(true),
            italic: Some(true),
            italic_cs: Some(true),
            ..s()
        },
        SpanStyle {
            bold: Some(true),
            bold_cs: Some(false),
            ..s()
        },
        SpanStyle {
            italic: Some(false),
            italic_cs: Some(true),
            ..s()
        },
        SpanStyle {
            font_size: Some(11.5),
            font_size_cs: Some(16.0),
            ..s()
        },
        SpanStyle {
            font_family: family("Cambria"),
            font_family_cs: family("Traditional Arabic"),
            ..s()
        },
    ];
    let lines = [
        UnderlineStyle::Single,
        UnderlineStyle::Double,
        UnderlineStyle::Dotted,
        UnderlineStyle::Dashed,
        UnderlineStyle::Wavy,
    ];
    out.extend(lines.map(|line| SpanStyle {
        underline: Some(line),
        ..s()
    }));
    out.extend(
        [VertAlign::Superscript, VertAlign::Subscript].map(|raised| SpanStyle {
            vert_align: Some(raised),
            ..s()
        }),
    );
    out
}

#[test]
fn every_look_of_a_run_comes_back() {
    for text in [
        "Latin  text",
        "\u{646}\u{635}\t\u{639}\u{631}\u{628}\u{64A}",
    ] {
        for style in looks() {
            let run = StyleRun {
                start: 0,
                end: text.len() as u32,
                style: style.clone(),
            };
            let p = Paragraph {
                text: text.into(),
                spans: std::iter::once(run).collect(),
                ..Default::default()
            };
            let doc = DocumentTree::from_blocks([Block::Paragraph(p.clone())]);
            let html = to_clipboard_html(&[Block::Paragraph(p)], &doc).html;
            let back = pasted(&html);
            let p = back[0].as_paragraph().expect("text");
            assert_eq!((back.len(), p.text.as_str()), (1, text), "{html}");
            /* "Not bold" where nothing is bold says nothing. */
            let mut want = style.clone();
            for half in [
                &mut want.bold,
                &mut want.bold_cs,
                &mut want.italic,
                &mut want.italic_cs,
            ] {
                *half = half.filter(|on| *on);
            }
            let looks: Vec<_> = p.spans.iter().map(|r| (r.start, r.end, &r.style)).collect();
            assert_eq!(looks, [(0, text.len() as u32, &want)], "{html}");
        }
    }
}

#[test]
fn a_border_that_is_switched_off_draws_no_line() {
    let lines = |off: &str| {
        let html =
            format!("<table><tr><td style=\"border:solid red 1.0pt;{off}\">x</td></tr></table>");
        let blocks = pasted(&html);
        let table = blocks.iter().find_map(|b| match b {
            Block::Table(t) => Some(t),
            Block::Paragraph(_) => None,
        });
        let cell = &table.expect("a table").rows[0].cells[0];
        let b = cell.props.borders.clone().unwrap_or_default();
        [b.top, b.right, b.bottom, b.left]
            .into_iter()
            .flatten()
            .filter(|line| line.style != BorderStyle::None)
            .count()
    };
    assert_eq!(lines(""), 4);
    for off in [
        "border:0",
        "border:none",
        "border:0px solid red",
        "border-style:hidden",
        "border-width:0",
    ] {
        assert_eq!(lines(off), 0, "{off}");
    }
    assert_eq!(lines("border-left:none;border-right:0"), 2);
}
