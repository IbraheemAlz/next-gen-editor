//! Issues #846 / #850 — the headings of a document in order, and where its
//! bookmarks start (`outline.rs`).

use crate::math::{MathBuilder, MathJustify, MathKind, MathRun};
use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, Bookmark, CellProperties, DocumentTree,
    InlineKind, InlineObject, Paragraph, PathStep, SourceMarker, SourceMarkup, Table, TableCell,
    TableRow, TocSwitches, VMergeRole, is_hidden_bookmark,
};

fn heading(text: &str, level: u8) -> Paragraph {
    Paragraph {
        text: text.into(),
        style_id: Some(format!("Heading{level}")),
        ..Default::default()
    }
}

fn body(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Default::default()
    }
}

fn cell(blocks: Vec<Paragraph>, v_merge: VMergeRole) -> TableCell {
    TableCell {
        blocks: blocks.into_iter().map(Block::Paragraph).collect(),
        props: CellProperties {
            v_merge,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn doc(blocks: Vec<Block>) -> DocumentTree {
    DocumentTree::from_blocks(blocks)
}

/// Headings come in document order with their level, their text on one
/// line and the number they show; a heading in a table cell is listed with
/// its full path, an empty heading and body text are not.
#[test]
fn headings_are_listed_in_document_order() {
    let mut numbered = heading("Method\tand\u{2028}scope", 2);
    numbered.resolved_marker = Some("1.1".into());
    let table = Table {
        rows: vec![TableRow {
            cells: vec![
                cell(vec![body("x"), heading("In a cell", 3)], VMergeRole::None),
                cell(vec![heading("Covered", 1)], VMergeRole::Continue),
            ],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    let d = doc(vec![
        Block::Paragraph(heading("Introduction", 1)),
        Block::Paragraph(body("Text")),
        Block::Paragraph(heading("", 1)),
        Block::Paragraph(numbered),
        Block::Table(table),
    ]);
    let got: Vec<_> = d
        .headings()
        .into_iter()
        .map(|h| (h.path.steps, h.level, h.text, h.number))
        .collect();
    assert_eq!(
        got,
        [
            (vec![PathStep::Block(0)], 1, "Introduction".into(), None),
            (
                vec![PathStep::Block(3)],
                2,
                "Method and scope".into(),
                Some("1.1".into())
            ),
            (
                vec![
                    PathStep::Block(4),
                    PathStep::Cell { row: 0, col: 0 },
                    PathStep::Block(1),
                ],
                3,
                "In a cell".into(),
                None
            ),
        ]
    );
}

/// `p` with an object of `kind` standing for its first free U+FFFC.
fn with_object(mut p: Paragraph, kind: InlineKind) -> Paragraph {
    let taken = p.inline_objects.len();
    let at = p.text.match_indices('\u{FFFC}').nth(taken);
    p.inline_objects.push(InlineObject {
        at: at.expect("a sentinel").0 as u32,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    p
}

/// What stands for characters in a heading is part of its text, in the
/// navigation pane, the link dialog and a table of contents: a formula reads
/// as its linear text, a `<w:sym>` as its character. A heading that is only a
/// formula is a heading.
#[test]
fn a_heading_reads_with_its_formulas_and_symbols() {
    let formula = || {
        let mut b = MathBuilder::new();
        b.open(MathKind::Line, Default::default());
        let run = MathRun {
            text: "E=m".into(),
            ..Default::default()
        };
        b.run(run, Default::default());
        b.close();
        InlineKind::Math {
            formula: std::sync::Arc::new(b.finish(false, MathJustify::default())),
        }
    };
    let alpha = InlineKind::Symbol {
        font: "Symbol".into(),
        char: "F061".into(),
    };
    let mixed = with_object(heading("The \u{FFFC} law, \u{FFFC} decay", 1), formula());
    let d = doc(vec![
        Block::Paragraph(with_object(mixed, alpha)),
        Block::Paragraph(with_object(heading("\u{FFFC}", 1), formula())),
        Block::Paragraph(heading("\u{FFFC}", 1)),
    ]);
    let want = ["The E=m law, α decay", "E=m"];
    let listed: Vec<_> = d.headings().into_iter().map(|h| h.text).collect();
    assert_eq!(listed, want);
    let in_toc: Vec<_> = d
        .toc_headings(&TocSwitches::default())
        .into_iter()
        .map(|h| h.text)
        .collect();
    assert_eq!(in_toc, want);
}

fn marker(at: u32, name: &str) -> SourceMarker {
    SourceMarker::verbatim(
        at,
        format!(r#"<w:bookmarkStart w:id="7" w:name="{name}"/>"#).into_bytes(),
    )
}

/// All three places a bookmark can come from, each with the offset it
/// starts at: modeled (`_Toc…`), a marker in the text, and the markup just
/// before the paragraph. A name is listed once.
#[test]
fn a_bookmark_is_found_wherever_the_file_keeps_it() {
    let mut p = body("Body text");
    p.bookmarks = vec![
        Bookmark {
            name: "_Toc1".into(),
            id: Some(1),
        },
        Bookmark {
            name: "_Toc2".into(),
            id: Some(2),
        },
    ];
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: 9,
        markers: vec![
            marker(5, "Mid&amp;Way"),
            SourceMarker {
                toc_bookmark: Some("_Toc2".into()),
                ..marker(2, "_Toc2")
            },
        ],
        ..Default::default()
    }));
    p.body_xml = Some(Box::new(BodyPassthrough {
        before: vec![BodyFragment::Verbatim {
            xml: br#"<w:bookmarkStart w:name='Before' w:id="3"/><w:bookmarkEnd w:id="3"/>"#
                .to_vec(),
        }],
        ..Default::default()
    }));
    assert_eq!(
        p.bookmarks_at(),
        [
            ("Before".into(), 0),
            ("_Toc1".into(), 0),
            ("_Toc2".into(), 2),
            ("Mid&Way".into(), 5),
        ],
        "in document order"
    );

    /* A start nothing closes is no bookmark (ECMA-376 §17.13.6.2). */
    let doc = doc(vec![Block::Paragraph(body("x")), Block::Paragraph(p)]);
    let got: Vec<_> = doc
        .bookmarks()
        .into_iter()
        .map(|b| (b.name, b.start.path == BlockPath::top(1), b.start.offset))
        .collect();
    assert_eq!(
        got,
        [
            ("Before".into(), true, 0),
            ("_Toc1".into(), true, 0),
            ("_Toc2".into(), true, 2),
        ]
    );
    assert!(is_hidden_bookmark("_Toc1") && !is_hidden_bookmark("Mid&Way"));
}

/// A marker past the text (a stale offset) still names a place in it.
#[test]
fn a_bookmark_past_the_text_is_at_its_end() {
    let mut p = body("né");
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: 3,
        markers: vec![marker(2, "Inside"), marker(99, "Past")],
        ..Default::default()
    }));
    assert_eq!(
        p.bookmarks_at(),
        [("Inside".into(), 1), ("Past".into(), 3)],
        "snapped to a character boundary, clamped to the text"
    );
}
