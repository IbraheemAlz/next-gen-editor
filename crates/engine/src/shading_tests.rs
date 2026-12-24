//! Issues #1060 / #955 — what a `<w:shd>` paints, and what taking a colour
//! away stores.

use crate::text_ground::NO_COLOR;
use crate::theme::{DocumentTheme, SchemeColor, ThemeColorRef};
use crate::{
    Block, BlockPath, BorderStroke, CellBorders, DocumentTree, LineSet, LogicalPos, Paragraph,
    ParagraphStyle, PathStep, Shade, ShadingPattern, SpanStyle, Table, TableCell, TableRegion,
    TableRow, TableStyle, TableStylePart, resolve_cell_shading, resolve_table_format,
};
use std::sync::Arc;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255; 4];
const ACCENT: [u8; 4] = [0x44, 0x72, 0xC4, 255];

fn theme() -> DocumentTheme {
    let mut theme = DocumentTheme::default();
    let [r, g, b, _] = ACCENT;
    theme.colors.set(SchemeColor::Accent1, [r, g, b]);
    theme
}

fn accent(tint: Option<&str>) -> ThemeColorRef {
    ThemeColorRef {
        color: "accent1".into(),
        tint: tint.map(Into::into),
        shade: None,
    }
}

fn pattern(val: &str, color: Option<[u8; 4]>) -> ShadingPattern {
    ShadingPattern {
        val: val.into(),
        color,
        ..Default::default()
    }
}

fn paints(fill: Option<[u8; 4]>, p: &ShadingPattern) -> Option<[u8; 4]> {
    let shade = Shade::painted(Shade::of(fill, Some(p), Some(&theme())));
    shade.map(|s| s.rgba)
}

#[test]
fn a_share_of_the_patterns_colour_is_one_even_colour() {
    let grey = |v: u8| Some([v, v, v, 255]);
    let on_white = |val: &str| paints(Some(WHITE), &pattern(val, None));
    assert_eq!(on_white("pct25"), grey(191));
    assert_eq!(on_white("pct5"), grey(242));
    assert_eq!(on_white("pct12"), grey(223), "an eighth");
    assert_eq!(on_white("solid"), grey(0));
    assert_eq!(on_white("clear"), Some(WHITE));
    /* Automatic is white under a pattern, black on it. */
    assert_eq!(paints(None, &pattern("pct25", None)), grey(191));
    assert_eq!(
        paints(Some(BLUE), &pattern("pct50", Some(RED))),
        Some([128, 0, 128, 255])
    );
    /* What nobody knows is the fill; nothing without one. */
    for val in ["nil", "clear", "wavy", "pct", "pct900", "thin"] {
        assert_eq!(paints(None, &pattern(val, Some(RED))), None, "{val}");
        assert_eq!(paints(Some(BLUE), &pattern(val, Some(RED))), Some(BLUE));
    }
}

#[test]
fn a_colour_of_the_theme_needs_no_hex_beside_it() {
    let fill = ShadingPattern::of_theme(accent(None));
    assert_eq!(paints(None, &fill), Some(ACCENT));
    /* It stands over the hex: a changed theme recolours the document. */
    assert_eq!(paints(Some(RED), &fill), Some(ACCENT));
    /* Where both say the same but for a rounding, it is the hex. */
    let near = [0x45, 0x72, 0xC3, 255];
    assert_eq!(paints(Some(near), &fill), Some(near));
    /* No theme, or a colour it has not: what stands beside it. */
    assert_eq!(Shade::of(None, Some(&fill), None), None);
    assert_eq!(Shade::of(Some(RED), Some(&fill), None), Some(RED.into()));
    let unknown = ShadingPattern::of_theme(ThemeColorRef {
        color: "none".into(),
        ..Default::default()
    });
    assert_eq!(paints(Some(RED), &unknown), Some(RED));
    /* The pattern's own colour too. */
    let ink = ShadingPattern {
        color_theme: Some(Box::new(accent(None))),
        ..pattern("solid", None)
    };
    assert_eq!(paints(Some(WHITE), &ink), Some(ACCENT));
}

#[test]
fn lines_say_their_two_colours_and_stand_for_their_average() {
    let of = |val: &str| Shade::of(Some(WHITE), Some(&pattern(val, None)), None).unwrap();
    let lines = |val: &str| of(val).lines.map(|l| (l.set, l.thin));
    assert_eq!(lines("horzStripe"), Some((LineSet::Horizontal, false)));
    assert_eq!(lines("thinHorzStripe"), Some((LineSet::Horizontal, true)));
    assert_eq!(lines("vertStripe"), Some((LineSet::Vertical, false)));
    assert_eq!(lines("diagStripe"), Some((LineSet::Rising, false)));
    assert_eq!(lines("reverseDiagStripe"), Some((LineSet::Falling, false)));
    assert_eq!(
        lines("thinReverseDiagStripe"),
        Some((LineSet::Falling, true))
    );
    assert_eq!(lines("horzCross"), Some((LineSet::Cross, false)));
    assert_eq!(lines("thinDiagCross"), Some((LineSet::DiagonalCross, true)));
    assert_eq!(of("horzStripe").rgba, [128, 128, 128, 255]);
    assert_eq!(of("thinHorzStripe").rgba, [191, 191, 191, 255]);
    /* Lines in the colour of their paper are no lines. */
    let same = Shade::of(Some(RED), Some(&pattern("horzStripe", Some(RED))), None);
    assert_eq!(same, Some(RED.into()));
}

fn cell(text: &str) -> TableCell {
    TableCell {
        blocks: vec![Block::Paragraph(Paragraph {
            text: text.into(),
            ..Default::default()
        })],
        ..Default::default()
    }
}

/// Two rows of one cell in a style whose first row is filled with accent 1,
/// said by the theme alone.
fn styled_table() -> DocumentTree {
    let mut d = DocumentTree {
        theme: Some(Arc::new(theme())),
        ..Default::default()
    };
    let mut style = TableStyle {
        id: "Styled".into(),
        ..Default::default()
    };
    style.parts.insert(
        TableRegion::FirstRow,
        TableStylePart {
            shading_pattern: Some(Box::new(ShadingPattern::of_theme(accent(None)))),
            borders: Some(CellBorders {
                bottom: Some(BorderStroke {
                    size_eighth_pt: 8,
                    color_theme: Some(Box::new(accent(None))),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    d.table_styles.insert(style.id.clone(), style);
    let mut table = Table {
        grid: vec![2000],
        ..Default::default()
    };
    table.props.table_style_id = Some("Styled".into());
    table.rows = ["head", "body"]
        .map(|t| TableRow {
            cells: vec![cell(t)],
            ..Default::default()
        })
        .into_iter()
        .collect();
    d.blocks = vec![Block::Table(table), Block::Paragraph(Paragraph::default())].into();
    d
}

fn at(d: &DocumentTree, row: usize) -> Option<[u8; 4]> {
    let table = d.blocks[0].as_table().unwrap();
    let format = resolve_table_format(table, d);
    let shown = format.cell(row, 0).unwrap().shading;
    assert_eq!(resolve_cell_shading(table, row, 0, d), shown);
    shown
}

#[test]
fn a_table_styles_theme_colours_reach_its_cells() {
    let d = styled_table();
    assert_eq!((at(&d, 0), at(&d, 1)), (Some(ACCENT), None));
    let format = d.table_format(d.blocks[0].as_table().unwrap());
    let line = format.cell(0, 0).unwrap().borders.bottom.clone().unwrap();
    assert_eq!((line.color, line.color_theme), (Some(ACCENT), None));
    /* The text on it is on that colour. */
    let path = BlockPath::top(0)
        .push(PathStep::Cell { row: 0, col: 0 })
        .push(PathStep::Block(0));
    assert_eq!(d.text_ground_at(&path), Some(ACCENT));
}

#[test]
fn no_colour_takes_a_styles_fill_off_a_cell_and_nothing_else() {
    let d = styled_table();
    let own = |d: &DocumentTree, row: usize| {
        d.blocks[0].as_table().unwrap().rows[row].cells[0]
            .props
            .shading
    };
    let table = BlockPath::top(0);
    let set = |d: &DocumentTree, row, color| d.try_set_cell_shading(table.clone(), row, 0, color);

    let off = set(&d, 0, None).expect("the style's fill goes");
    assert_eq!((own(&off, 0), at(&off, 0)), (Some(NO_COLOR), None));
    assert!(set(&off, 0, None).is_none(), "it shows none already");
    /* A cell without a style's fill says nothing. */
    let red = set(&d, 1, Some(RED)).unwrap();
    assert_eq!(at(&red, 1), Some(RED));
    let none = set(&red, 1, None).unwrap();
    assert_eq!((own(&none, 1), at(&none, 1)), (None, None));
    /* The colour it shows already is no change, whoever says it. */
    assert!(set(&d, 0, Some(ACCENT)).is_none());
}

#[test]
fn no_colour_takes_a_styles_fill_off_a_paragraph() {
    let mut d = DocumentTree::default();
    let mut style = ParagraphStyle {
        id: "Box".into(),
        ..Default::default()
    };
    style.para.shading = Some(BLUE);
    d.styles.insert("Box".into(), style);
    let shaded = Paragraph {
        text: "in a box".into(),
        style_id: Some("Box".into()),
        props: crate::ParaProperties {
            shading: Some(BLUE),
            ..Default::default()
        },
        ..Default::default()
    };
    let plain = Paragraph {
        text: "plain".into(),
        ..Default::default()
    };
    d.blocks = vec![Block::Paragraph(shaded), Block::Paragraph(plain)].into();
    let place = |i: u32, offset| LogicalPos {
        path: BlockPath::top(i),
        offset,
    };
    let at = |i: u32| (place(i, 0), place(i, 2));
    let para = |d: &DocumentTree, i: usize| d.blocks[i].as_paragraph().unwrap().clone();
    let set = |d: &DocumentTree, i, color| {
        let (from, to) = at(i);
        d.try_set_paragraph_shading(from, to, color)
    };

    let off = set(&d, 0, None).expect("the style's fill goes");
    let p = para(&off, 0);
    assert_eq!(p.direct_overrides.shading, Some(NO_COLOR));
    assert_eq!(p.props.shade(None), None);
    assert!(set(&off, 0, None).is_none());
    /* The style's own colour again: nothing of its own to say. */
    let back = set(&off, 0, Some(BLUE)).unwrap();
    assert_eq!(para(&back, 0).props.shade(None), Some(BLUE.into()));

    let red = set(&d, 1, Some(RED)).unwrap();
    let none = set(&red, 1, None).unwrap();
    assert_eq!(para(&none, 1).direct_overrides.shading, None);
    /* A colour picked takes the place of a pattern. */
    let mut striped = d.clone();
    let stripes = Some(pattern("horzStripe", Some(RED)));
    let mut p = para(&d, 1);
    p.props.shading_pattern.clone_from(&stripes);
    p.direct_overrides.shading_pattern = stripes;
    striped.blocks.set(1, Block::Paragraph(p));
    let even = set(&striped, 1, Some(BLUE)).unwrap();
    let p = para(&even, 1);
    assert_eq!(
        (p.props.shading, p.props.shading_pattern),
        (Some(BLUE), None)
    );
}

#[test]
fn a_shd_is_one_statement_in_every_cascade() {
    let striped = SpanStyle {
        bg_color: Some(BLUE),
        bg_pattern: Some(Box::new(pattern("horzStripe", Some(RED)))),
        ..Default::default()
    };
    let filled = SpanStyle {
        bg_color: Some(RED),
        ..Default::default()
    };
    let over = striped.clone().merged_with(filled.clone());
    assert_eq!((over.bg_color, over.bg_pattern), (Some(RED), None));
    let under = filled.merged_with(striped.clone());
    assert_eq!(under.bg_pattern, striped.bg_pattern);
    /* `nil` says nothing: the style's shading stays (measured). */
    let part = |shading, val: Option<&str>| TableStylePart {
        shading,
        shading_pattern: val.map(|v| Box::new(pattern(v, None))),
        ..Default::default()
    };
    let nil = crate::shading::merged(
        (
            part(Some(BLUE), Some("pct25")).shading,
            part(None, Some("pct25")).shading_pattern,
        ),
        (None, part(None, Some("nil")).shading_pattern),
    );
    assert_eq!(nil.0, Some(BLUE));
    assert_eq!(nil.1.unwrap().val, "pct25");
}
