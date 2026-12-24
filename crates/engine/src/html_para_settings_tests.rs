//! Issue #1103 — contextual spacing, widow control and the outline level of a
//! copied paragraph: its own come along, its style's follow the style there,
//! Word's are read.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{Block, DocumentTree, ParaProperties, Paragraph, ParagraphStyle};

fn paste(html: &str, doc: &DocumentTree) -> Paragraph {
    let mut target = HtmlTarget::new(doc);
    let blocks = from_html_blocks_into(html, &mut target);
    let [Block::Paragraph(p)] = blocks.as_slice() else {
        panic!("{blocks:?}");
    };
    p.clone()
}

/// The three of a paragraph.
fn of(p: &ParaProperties) -> (Option<bool>, Option<bool>, Option<u8>) {
    (p.contextual_spacing, p.widow_control, p.outline_level)
}

#[test]
fn a_style_gives_them_where_it_is_known() {
    let mut doc = DocumentTree::new_document();
    let mut tight = ParagraphStyle {
        id: "Tight".into(),
        name: "Tight".into(),
        based_on: Some("Normal".into()),
        para: ParaProperties {
            contextual_spacing: Some(true),
            widow_control: Some(false),
            outline_level: Some(6),
            ..ParaProperties::default()
        },
        ..ParagraphStyle::default()
    };
    doc.styles.insert("Tight".into(), tight.clone());
    let own = ParaProperties {
        contextual_spacing: Some(false),
        ..ParaProperties::default()
    };
    for own in [ParaProperties::default(), own] {
        let mut p = Paragraph {
            style_id: Some("Tight".into()),
            direct_overrides: own.clone(),
            ..Paragraph::typed("text")
        };
        doc.style_cascade().recompute(&mut p, &doc.style_defaults);
        let html = to_clipboard_html(&[Block::Paragraph(p.clone())], &doc).html;
        let back = paste(&html, &doc);
        assert_eq!(back.direct_overrides, own);
        assert_eq!(back.props, p.props);
        /* That document's style is another one. */
        let mut there = doc.clone();
        tight.para = ParaProperties::default();
        there.styles.insert("Tight".into(), tight.clone());
        let back = paste(&html, &there);
        assert_eq!(back.direct_overrides, own);
        /* Without the style its look stays: the level, the lines on a page.
        The gaps are the ones it has among its neighbours already. */
        let back = paste(&html, &DocumentTree::new_document());
        let close = own.contextual_spacing;
        assert_eq!(of(&back.direct_overrides), (close, Some(false), Some(6)));
        assert_eq!(back.style_id, None);
    }
}

#[test]
fn word_has_words_for_them() {
    let doc = DocumentTree::new_document();
    let read = |tag: &str, style: &str| {
        let html = format!(
            "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"><head><style>\
             p.MsoNormal {{margin:0in;mso-pagination:widow-orphan;}}\
             h1 {{margin:0in;mso-pagination:widow-orphan lines-together;\
             page-break-after:avoid;mso-outline-level:1;}}</style></head><body>\
             <!--StartFragment--><{tag} class=MsoNormal style='{style}'>text</{tag}>\
             <!--EndFragment--></body></html>"
        );
        paste(&html, &doc).direct_overrides
    };
    let three = |tag: &str, style: &str| of(&read(tag, style));
    assert_eq!(three("p", ""), (None, None, None));
    assert_eq!(three("h1", ""), (None, None, None));
    assert_eq!(three("p", "mso-add-space:auto"), (Some(true), None, None));
    let pages = |style: &str| {
        let own = read("p", style);
        (own.widow_control, own.keep_lines)
    };
    assert_eq!(pages("mso-pagination:none"), (Some(false), None));
    assert_eq!(
        pages("mso-pagination:lines-together"),
        (Some(false), Some(true))
    );
    assert_eq!(
        pages("mso-pagination:widow-orphan lines-together"),
        (None, Some(true))
    );
    for (level, want) in [
        ("1", Some(0)),
        ("9", Some(8)),
        ("body-text", None),
        ("0", None),
        ("10", None),
        ("-1", None),
    ] {
        let own = read("p", &format!("mso-outline-level:{level}"));
        assert_eq!(own.outline_level, want, "{level}");
    }
    assert_eq!(
        three("h1", "mso-outline-level:body-text"),
        (None, None, Some(9))
    );
    /* A web page has no such words. */
    let web = paste(
        "<p style=\"mso-pagination:none;mso-outline-level:2;mso-add-space:auto\">text</p>",
        &doc,
    );
    assert_eq!(of(&web.direct_overrides), (None, None, None));
}

#[test]
fn what_is_no_value_is_none() {
    let doc = DocumentTree::new_document();
    let back = paste(
        "<p data-nge-own=\"outline:10;widow:2;contextual:yes\">text</p>",
        &doc,
    );
    assert_eq!(of(&back.direct_overrides), (None, None, None));
    let back = paste("<p data-nge-own=\"outline:9;widow:1\">text</p>", &doc);
    assert_eq!(of(&back.direct_overrides), (None, Some(true), Some(9)));
}
