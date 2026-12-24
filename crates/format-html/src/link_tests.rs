//! Issue #918 — links of an exported file go where they go in the document;
//! issue #834 — so do the sides of a right-to-left table.

use crate::to_html;
use engine::{
    Block, Bookmark, BorderStroke, BorderStyle, CellBorders, DocumentTree, Field, Hyperlink,
    InlineKind, InlineObject, NoteStory, Paragraph, StyleRun, Table, TableCell, TableRow,
    TextBoxStory,
};

fn text(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Default::default()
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

fn exported(blocks: Vec<Paragraph>) -> String {
    let blocks: Vec<Block> = blocks.into_iter().map(Block::Paragraph).collect();
    to_html(&DocumentTree::from_blocks(blocks))
}

#[test]
fn a_link_is_a_link_and_a_place_can_be_gone_to() {
    let mut p = text("web mail place bad end");
    p.hyperlinks = vec![
        link(0, 3, "https://example.org/a?b=1&c=\"2\""),
        link(4, 8, "mailto:someone@example.org"),
        link(9, 14, "#Results"),
        link(15, 18, "java\nscript:alert(1)"),
    ];
    let mut place = text("Results");
    place.bookmarks = vec![Bookmark {
        name: "Results".into(),
        id: Some(1),
    }];
    let html = exported(vec![p, place]);
    assert!(
        html.contains("href=\"https://example.org/a?b=1&amp;c=&quot;2&quot;\""),
        "{html}"
    );
    assert!(html.contains(">web</a>") && html.contains("href=\"mailto:someone@example.org\""));
    assert!(html.contains("href=\"#Results\""), "{html}");
    assert!(
        html.contains("<span id=\"Results\"></span>Results"),
        "{html}"
    );
    assert!(
        html.contains(" bad end") && !html.contains("script:"),
        "{html}"
    );
}

/// Word names the text of a link itself (`_Hlk…`): an `<a>` for the place
/// would end the link in front of its text.
#[test]
fn a_place_in_a_link_leaves_it_whole() {
    let mut p = text("see it");
    p.hyperlinks = vec![link(0, 6, "https://example.org/")];
    p.bookmarks = vec![Bookmark {
        name: "_Hlk1".into(),
        id: Some(1),
    }];
    let html = exported(vec![p]);
    assert!(html.contains("<span id=\"_Hlk1\"></span>"), "{html}");
    assert_eq!(html.matches("<a ").count(), 1, "{html}");
    assert!(html.contains("see it</a>"), "{html}");
}

#[test]
fn a_hyperlink_field_is_a_link_too() {
    let mut p = text("see it now");
    p.fields = vec![Field {
        start: 4,
        end: 6,
        instruction: "HYPERLINK \"https://example.org/\" \\o \"A tip\"".into(),
        span: None,
        source: None,
    }];
    let html = exported(vec![p]);
    assert!(html.contains("href=\"https://example.org/\""), "{html}");
    assert!(
        html.contains("title=\"A tip\"") && html.contains(">it</a> now"),
        "{html}"
    );
}

/// HTML has no link in a link: a note's reference in one is its number.
#[test]
fn no_link_stands_in_a_link() {
    let mut p = text("a\u{fffc}b\u{fffc}c \u{fffc}");
    let inner = Paragraph {
        hyperlinks: vec![link(0, 2, "https://example.org/in")],
        ..text("in")
    };
    let object = |at, kind| InlineObject {
        at,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    let note = |id| InlineKind::FootnoteRef {
        id,
        custom_mark_follows: false,
    };
    let story = TextBoxStory {
        body: vec![Block::Paragraph(inner)],
        ..TextBoxStory::default()
    };
    p.inline_objects = vec![
        object(1, note(2)),
        object(
            5,
            InlineKind::TextBox {
                width_emu: 914_400,
                height_emu: 914_400,
                story: Box::new(story),
            },
        ),
        object(10, note(3)),
    ];
    p.hyperlinks = vec![link(0, 9, "https://example.org/out")];
    let mut doc = DocumentTree::from_blocks(vec![Block::Paragraph(p)]);
    for id in [2, 3] {
        let note = NoteStory {
            body: vec![Block::Paragraph(text("note"))],
            ..Default::default()
        };
        doc.footnote_stories.insert(id, note);
    }
    let html = to_html(&doc);
    let mut open = 0;
    for (at, _) in html.match_indices('<') {
        let tag = &html[at..];
        if tag.starts_with("<a ") {
            open += 1;
        } else if tag.starts_with("</a>") {
            open -= 1;
        }
        assert!((0..=1).contains(&open), "{html}");
    }
    /* Outside the link the reference leads to its note. */
    assert!(html.contains("role=\"doc-noteref\""), "{html}");
}

/// The look of a link that has none of its own is not a browser's blue.
#[test]
fn a_link_looks_as_it_does_on_the_page() {
    let mut p = text("dressed plain");
    p.hyperlinks = vec![
        link(0, 7, "https://example.org/1"),
        link(8, 13, "https://example.org/2"),
    ];
    p.spans = vec![StyleRun {
        start: 0,
        end: 7,
        style: engine::SpanStyle {
            color: Some([0x05, 0x63, 0xc1, 0xff]),
            underline: Some(engine::UnderlineStyle::Single),
            ..Default::default()
        },
    }];
    let html = exported(vec![p]);
    assert!(html.contains("color:#0563c1"), "{html}");
    assert!(
        html.contains(
            "href=\"https://example.org/2\" style=\"color:inherit;text-decoration:none\""
        ),
        "{html}"
    );
}

#[test]
fn a_table_begins_on_the_side_its_text_does() {
    let line = BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: 24,
        color: Some([0xff, 0, 0, 0xff]),
        ..Default::default()
    };
    let mut cell = TableCell::default();
    cell.props.borders = Some(CellBorders {
        left: Some(line),
        ..Default::default()
    });
    let mut table = Table {
        grid: vec![3000],
        rows: vec![TableRow {
            cells: vec![cell],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    let html = |t: &Table| to_html(&DocumentTree::from_blocks(vec![Block::Table(t.clone())]));
    assert!(html(&table).contains("border-left:4px solid #ff0000"));
    table.props.bidi_visual = true;
    assert!(html(&table).contains("border-right:4px solid #ff0000"));
}
