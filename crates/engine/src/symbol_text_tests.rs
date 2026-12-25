//! Issue #766 — a symbol font reads the same in a copied text, a text file and
//! a table of contents, whichever level of the cascade names it.

use std::sync::Arc;

use crate::char_styles::CharacterStyle;
use crate::theme::{DocumentTheme, FontBinding, RunFontBindings};
use crate::toc::entry_text_at;
use crate::{
    Block, BlockPath, DocumentTree, FontFamily, LogicalPos, Paragraph, ParagraphStyle, PathStep,
    SpanStyle, StyleRun, Table, TableCell, TableRegion, TableRow, TableStyle, TableStylePart,
};

/// A bullet and an alpha in Symbol.
const CODES: &str = "\u{F0B7}a";
const SHOWN: &str = "\u{2022}\u{3B1}";

fn font(family: &str) -> SpanStyle {
    SpanStyle {
        font_family: FontFamily::from_display_name(family),
        ..SpanStyle::default()
    }
}

fn with_style(id: &str, run: SpanStyle) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    let style = ParagraphStyle {
        id: id.into(),
        name: id.into(),
        run,
        ..Default::default()
    };
    doc.styles.insert(id.into(), style);
    doc
}

/// What a copy of the paragraph at `path`, a text file and an entry of a table
/// of contents say of it.
fn readings(doc: &DocumentTree, path: &BlockPath) -> [String; 3] {
    let p = doc.paragraph_at_path(path).expect("the paragraph");
    let at = |offset| LogicalPos::new(path.clone(), offset);
    let targets = doc.range_targets(&at(0), &at(p.text.len() as u32));
    [
        doc.targets_plain_text(&targets),
        doc.to_plain_text_file(),
        entry_text_at(doc, path, p, &doc.hidden_text()),
    ]
}

fn assert_reads(doc: &DocumentTree, path: &BlockPath, want: &str) {
    assert_eq!(readings(doc, path), [want; 3]);
    assert_eq!(doc.to_plain_text(), want);
}

#[test]
fn every_level_that_names_the_font_is_read() {
    let plain = |style: Option<&str>| {
        Block::Paragraph(Paragraph {
            text: CODES.into(),
            style_id: style.map(Into::into),
            ..Default::default()
        })
    };
    let run = |style: SpanStyle| {
        Block::Paragraph(Paragraph {
            text: CODES.into(),
            spans: vec![StyleRun {
                start: 0,
                end: CODES.len() as u32,
                style,
            }],
            ..Default::default()
        })
    };
    let top = BlockPath::top(0);

    let mut defaults = DocumentTree::from_text("");
    defaults.style_run_defaults = font("Symbol");
    let mut style = with_style("Signs", font("Symbol"));
    /* One that inherits it. */
    let child = ParagraphStyle {
        id: "Child".into(),
        name: "Child".into(),
        based_on: Some("Signs".into()),
        ..Default::default()
    };
    style.styles.insert("Child".into(), child);
    let mut character = DocumentTree::from_text("");
    let signs = CharacterStyle {
        id: "Signs".into(),
        name: "Signs".into(),
        run: font("Symbol"),
        ..Default::default()
    };
    character.char_styles.insert("Signs".into(), signs);
    let in_signs = SpanStyle {
        char_style: Some("Signs".into()),
        ..SpanStyle::default()
    };
    for (doc, block) in [
        (&defaults, plain(None)),
        (&style, plain(Some("Signs"))),
        (&style, plain(Some("Child"))),
        (&character, run(in_signs)),
        (&DocumentTree::from_text(""), run(font("Symbol"))),
    ] {
        let mut doc = doc.clone();
        doc.blocks = [block].into_iter().collect();
        assert_reads(&doc, &top, SHOWN);
    }

    /* The style of a table, but not over that of the paragraph in the cell. */
    let mut doc = with_style("Words", font("Arial"));
    let mut look = TableStyle {
        id: "T".into(),
        ..TableStyle::default()
    };
    let part = TableStylePart {
        run: font("Symbol"),
        ..Default::default()
    };
    look.parts.insert(TableRegion::WholeTable, part);
    doc.table_styles.insert("T".into(), look);
    for (block, want) in [(plain(None), SHOWN), (plain(Some("Words")), CODES)] {
        let mut table = Table {
            grid: vec![2000],
            rows: vec![TableRow {
                cells: vec![TableCell {
                    blocks: vec![block],
                    ..Default::default()
                }],
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        };
        table.props.table_style_id = Some("T".into());
        doc.blocks = [Block::Table(table)].into_iter().collect();
        let cell = BlockPath {
            steps: vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 0 },
                PathStep::Block(0),
            ],
        };
        assert_reads(&doc, &cell, want);
    }
}

/// A run in a text font, and one in a font of the theme, are as they are
/// stored; the text around them is not.
#[test]
fn a_run_takes_itself_out_of_the_font_of_its_style() {
    let mut doc = with_style("Signs", font("Symbol"));
    let mut theme = DocumentTheme::default();
    theme.fonts.minor.latin = "Calibri".into();
    let bound = Some(FontBinding::Theme("minorHAnsi".into()));
    let of_the_theme = SpanStyle {
        font_bindings: Some(Box::new(RunFontBindings {
            ascii: bound.clone(),
            h_ansi: bound,
            ..RunFontBindings::default()
        })),
        ..SpanStyle::default()
    };
    for style in [font("Arial"), of_the_theme] {
        doc.theme = Some(Arc::new(theme.clone()));
        let paragraph = Paragraph {
            text: "a and a".into(),
            style_id: Some("Signs".into()),
            spans: vec![StyleRun {
                start: 1,
                end: 6,
                style,
            }],
            ..Default::default()
        };
        doc.blocks = [Block::Paragraph(paragraph)].into_iter().collect();
        assert_reads(&doc, &BlockPath::top(0), "\u{3B1} and \u{3B1}");
    }
}
