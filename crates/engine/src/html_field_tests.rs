//! Issue #1002 — a copied field is a field where it is pasted.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{Block, BlockPath, DocumentTree, Field, FieldSpan, LogicalPos, Paragraph};

fn field(start: u32, end: u32, code: &str) -> Field {
    Field {
        start,
        end,
        instruction: code.into(),
        span: None,
        source: None,
    }
}

fn paragraph(text: &str, fields: Vec<Field>) -> Paragraph {
    Paragraph {
        text: text.into(),
        fields,
        ..Paragraph::default()
    }
}

fn doc(paragraphs: Vec<Paragraph>) -> DocumentTree {
    let blocks: Vec<Block> = paragraphs.into_iter().map(Block::Paragraph).collect();
    DocumentTree::from_blocks(blocks)
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// What a paste of the text between two places makes of it.
fn copied(d: &DocumentTree, from: LogicalPos, to: LogicalPos) -> Vec<Block> {
    let slice = d.slice_targets(&d.range_targets(&from, &to));
    paste(&to_clipboard_html(&slice, d).html)
}

fn paste(html: &str) -> Vec<Block> {
    let target = DocumentTree::from_text("");
    from_html_blocks_into(html, &mut HtmlTarget::new(&target))
}

fn fields(blocks: &[Block]) -> Vec<(&str, &[Field])> {
    blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => (p.text.as_str(), p.fields.as_slice()),
            Block::Table(_) => ("a table", &[] as &[Field]),
        })
        .collect()
}

#[test]
fn a_field_stays_a_field_with_its_result() {
    let codes = vec![
        field(5, 6, "PAGE"),
        field(10, 20, "DATE \\@ \"d MMM yyyy\""),
        field(24, 25, "SEQ Figure \\* ARABIC"),
        field(29, 30, "REF _Ref12 \\h"),
        field(30, 30, "XE \"entry <b>\""),
    ];
    let text = "page 7 on 1 Jan 2026 Nr 3 of 3 end";
    let d = doc(vec![paragraph(text, codes.clone())]);
    let blocks = copied(&d, at(0, 0), at(0, text.len() as u32));
    assert_eq!(fields(&blocks), [(text, codes.as_slice())]);
    /* Half a field is its text. */
    let blocks = copied(&d, at(0, 0), at(0, 14));
    assert_eq!(fields(&blocks), [("page 7 on 1 Ja", &codes[..1])]);
}

/// Another program sees the result, and Word the field.
#[test]
fn a_field_is_its_result_for_everyone_else() {
    let d = doc(vec![paragraph("p 7", vec![field(2, 3, "PAGE")])]);
    let slice: Vec<Block> = d.blocks.iter().cloned().collect();
    let html = to_clipboard_html(&slice, &d).html;
    let span = "<span data-nge-field=\"PAGE\" style=\"mso-field-code:&quot; PAGE &quot;\">7</span>";
    let look = "style=\"margin-top:0pt;margin-bottom:0pt;\" data-nge-own=\"\"";
    assert_eq!(html, format!("<p {look}>p {span}</p>"));
}

fn contents() -> DocumentTree {
    let head = Field {
        start: 0,
        end: 5,
        instruction: "TOC \\o \"1-3\" \\h".into(),
        span: Some(FieldSpan::Head),
        source: None,
    };
    let tail = Field {
        start: 0,
        end: 5,
        instruction: String::new(),
        span: Some(FieldSpan::Tail),
        source: None,
    };
    doc(vec![
        paragraph("before", vec![]),
        paragraph("One 1", vec![field(4, 5, "PAGEREF _Toc1 \\h"), head]),
        paragraph("Two 2", vec![]),
        paragraph("Six 6", vec![tail]),
        paragraph("behind", vec![]),
    ])
}

#[test]
fn a_whole_table_of_contents_is_one_again() {
    let d = contents();
    let blocks = copied(&d, at(0, 3), at(4, 2));
    let got = fields(&blocks);
    let texts: Vec<&str> = got.iter().map(|(text, _)| *text).collect();
    assert_eq!(texts, ["ore", "One 1", "Two 2", "Six 6", "be"]);
    let spans = |n: usize| -> Vec<(u32, u32, Option<FieldSpan>)> {
        got[n].1.iter().map(|f| (f.start, f.end, f.span)).collect()
    };
    assert_eq!(spans(1), [(4, 5, None), (0, 5, Some(FieldSpan::Head))]);
    assert_eq!(spans(3), [(0, 5, Some(FieldSpan::Tail))]);
    assert_eq!(got[1].1[1].instruction, "TOC \\o \"1-3\" \\h");
    assert!(got[2].1.is_empty());

    /* Into the middle of a paragraph: its ends are where its text is. */
    let blocks = copied(&d, at(1, 0), at(3, 5));
    let (out, _) = doc(vec![paragraph("xyz", vec![])]).insert_rich_blocks(at(0, 1), &blocks);
    let all: Vec<Block> = out.blocks.iter().cloned().collect();
    let got = fields(&all);
    let texts: Vec<&str> = got.iter().map(|(text, _)| *text).collect();
    assert_eq!(texts, ["xOne 1", "Two 2", "Six 6yz"]);
    let head = got[0]
        .1
        .iter()
        .find(|f| f.span.is_some())
        .expect("its head");
    assert_eq!((head.start, head.end), (1, 6));
    assert_eq!((got[2].1[0].start, got[2].1[0].end), (0, 5));
    assert_eq!(out.toc_regions().len(), 1);
}

#[test]
fn a_part_of_a_table_of_contents_is_text() {
    let d = contents();
    for (from, to) in [
        (at(1, 0), at(2, 5)),
        (at(2, 0), at(4, 1)),
        (at(1, 2), at(3, 5)),
    ] {
        let blocks = copied(&d, from, to);
        let spans = fields(&blocks);
        assert!(
            spans
                .iter()
                .all(|(_, f)| f.iter().all(|f| f.span.is_none())),
            "{spans:?}"
        );
    }
}

/// Word's own spelling: the field in comments, its result between them.
#[test]
fn word_writes_a_field_in_comments() {
    let html = "<p class=MsoNormal>Page <!--[if supportFields]><span \
                style='mso-element:field-begin'></span><span \
                style='mso-spacerun:yes'>\u{a0}</span>PAGE<span \
                style='mso-spacerun:yes'>\u{a0} </span>\\* MERGEFORMAT <span \
                style='mso-element:field-separator'></span><![endif]--><span \
                style='mso-no-proof:yes'>12</span><!--[if supportFields]><span \
                style='mso-element:field-end'></span><![endif]--> of <span \
                style=\"mso-field-code:' NUMPAGES '\">20</span></p>";
    let blocks = paste(html);
    let want = [
        field(5, 7, "PAGE \\* MERGEFORMAT"),
        field(11, 13, "NUMPAGES"),
    ];
    let got = fields(&blocks);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, "Page 12 of 20");
    let codes: Vec<(u32, u32, String)> = got[0]
        .1
        .iter()
        .map(|f| {
            let words: Vec<&str> = f.instruction.split_whitespace().collect();
            (f.start, f.end, words.join(" "))
        })
        .collect();
    let want: Vec<(u32, u32, String)> = want
        .into_iter()
        .map(|f| (f.start, f.end, f.instruction))
        .collect();
    assert_eq!(codes, want);
}

#[test]
fn a_field_that_reaches_out_is_its_text() {
    let long = format!("PAGE {}", "x".repeat(4000));
    let codes = [
        "INCLUDETEXT \"c:\\\\secret.txt\"",
        "INCLUDEPICTURE \"https://example.org/p.png\"",
        "DDEAUTO cmd \"/k calc\"",
        "DDE a b",
        "LINK Excel.Sheet.8 \"x\"",
        "EMBED Package",
        "MACROBUTTON Run now",
        "FILLIN \"password?\"",
        "HYPERLINK \"javascript:alert(1)\"",
        "DATABASE \\d x",
        "FORMCHECKBOX",
        "",
        " ",
        &long,
    ];
    for code in codes {
        let mut attribute = String::new();
        crate::html::escape_attr_into(code, &mut attribute);
        for html in [
            format!("<p>a <span data-nge-field=\"{attribute}\">b</span> c</p>"),
            format!("<p>a <span style=\"mso-field-code:'{attribute}'\">b</span> c</p>"),
            format!(
                "<p>a <!--[if supportFields]><span style='mso-element:field-begin'></span>\
                 {attribute}<span style='mso-element:field-separator'></span><![endif]-->b\
                 <!--[if supportFields]><span style='mso-element:field-end'></span>\
                 <![endif]--> c</p>"
            ),
        ] {
            let blocks = paste(&html);
            let got = fields(&blocks);
            assert_eq!(got.len(), 1, "{html}");
            assert_eq!(got[0].0, "a b c", "{html}");
            assert!(got[0].1.is_empty(), "{html}: {:?}", got[0].1);
        }
    }
    /* Not closed, closed twice, in the wrong order. */
    let end = "<!--[if supportFields]><span style='mso-element:field-end'></span><![endif]-->";
    let begin = "<!--[if supportFields]><span style='mso-element:field-begin'></span>PAGE<span \
                 style='mso-element:field-separator'></span><![endif]-->";
    for html in [
        format!("<p>a{begin}</p><p>b</p>"),
        format!("<p>a{end}{end}</p><p>b{begin}</p>"),
        format!("<table><tr><td>{begin}a</td></tr></table><p>b{end}</p>"),
    ] {
        let blocks = paste(&html);
        let spans = fields(&blocks);
        assert!(
            spans
                .iter()
                .all(|(_, f)| f.iter().all(|f| f.span.is_none())),
            "{html}: {spans:?}"
        );
    }
}
