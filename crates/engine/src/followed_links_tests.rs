//! Issue #1035 - a cross-reference with `\h` leads to its bookmark.

use crate::{BlockPath, DocumentTree, Field, Hyperlink, LogicalPos, Paragraph};

const TEXT: &str = "See Figure 1 on page 12.";

fn field(start: u32, end: u32, code: &str) -> Field {
    Field {
        start,
        end,
        instruction: code.into(),
        span: None,
        source: None,
    }
}

fn link(start: u32, end: u32, target: &str) -> Hyperlink {
    Hyperlink {
        start,
        end,
        target: target.into(),
        ..Hyperlink::default()
    }
}

/// The text, the address and "is a reference" of all that leads somewhere.
fn followed(p: &Paragraph) -> Vec<(&str, String, bool)> {
    let text = |a: u32, b: u32| &p.text[a as usize..b as usize];
    p.followed_links()
        .into_iter()
        .map(|l| (text(l.start, l.end), l.address.clone(), l.is_reference()))
        .collect()
}

fn paragraph(fields: Vec<Field>, hyperlinks: Vec<Hyperlink>) -> Paragraph {
    Paragraph {
        text: TEXT.into(),
        fields,
        hyperlinks,
        ..Paragraph::default()
    }
}

#[test]
fn only_the_switch_h_makes_a_reference_a_link() {
    for (code, to) in [
        (r" REF _Ref1 \h ", Some("#_Ref1")),
        (r" pageref  Figures \p \h", Some("#Figures")),
        (r#" NOTEREF "_Ref1" \f \h \* MERGEFORMAT "#, Some("#_Ref1")),
        (" REF _Ref1 ", None),
        (r" REF \h ", None),
        (r" SEQ Figure \h ", None),
        (r#" INCLUDETEXT "a.docx" \h "#, None),
    ] {
        let p = paragraph(vec![field(4, 12, code)], vec![]);
        let to = to.map(|to| ("Figure 1", to.to_owned(), true));
        assert_eq!(followed(&p), Vec::from_iter(to), "{code}");
        assert!(p.links().is_empty(), "no link to edit: {code}");
    }
}

/// In an entry of a table of contents the number is part of the entry's link,
/// and a link in the text a reference repeats stays one.
#[test]
fn of_a_link_and_a_reference_in_each_other_the_link_counts() {
    let number = || field(21, 23, r"PAGEREF _Toc1 \h");
    let p = paragraph(vec![number()], vec![link(4, 23, "#_Toc1")]);
    let entry = ("Figure 1 on page 12", "#_Toc1".to_owned(), false);
    assert_eq!(followed(&p), std::slice::from_ref(&entry));
    let whole = field(4, 23, r#"HYPERLINK \l "_Toc1""#);
    assert_eq!(followed(&paragraph(vec![whole, number()], vec![])), [entry]);

    let around = field(0, 12, r"REF Text \h");
    let p = paragraph(
        vec![around, number()],
        vec![link(4, 10, "https://a.example")],
    );
    assert_eq!(
        followed(&p),
        [
            ("Figure", "https://a.example".to_owned(), false),
            ("12", "#_Toc1".to_owned(), true),
        ]
    );
    /* One reference in another: the outer one. */
    let p = paragraph(
        vec![field(0, 12, r"REF Out \h"), field(4, 12, r"REF In \h")],
        vec![],
    );
    assert_eq!(followed(&p), [("See Figure 1", "#Out".to_owned(), true)]);
}

/// Neither the dialog nor a command takes a reference for a link.
#[test]
fn a_reference_is_nothing_to_edit() {
    let p = paragraph(vec![field(4, 12, r"REF _Ref1 \h")], vec![]);
    let touching = |at: u32| p.followed_touching(at).map(|l| l.address);
    assert_eq!(touching(4).as_deref(), Some("#_Ref1"));
    assert_eq!(touching(12).as_deref(), Some("#_Ref1"));
    assert_eq!((touching(3), touching(13)), (None, None));
    let doc = DocumentTree::from_blocks(vec![crate::Block::Paragraph(p)]);
    let caret = LogicalPos::new(BlockPath::top(0), 12);
    let scope = doc.link_scope(Some(&caret), &[]).expect("a place");
    assert!(matches!(scope, crate::LinkScope::Text { .. }), "{scope:?}");
    assert!(doc.try_remove_links(&scope, None).is_none());
}
