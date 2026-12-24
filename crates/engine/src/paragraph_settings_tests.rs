use super::{Ask, BODY_TEXT_LEVEL, ParagraphPatch, ParagraphSettings};
use crate::numbering::ListSynthesisKind;
use crate::{
    AlignTo, Alignment, AutoSpacing, Block, BlockPath, DocumentTree, GrabBag, Indent, LineHeight,
    LogicalPos, ParaProperties, Paragraph, ParagraphStyle, PathStep, Spacing, Table, TableCell,
    TableRegion, TableRow, TableStyle, TextDirection,
};

/// Word's template: 8 pt after from docDefaults; "NoSpacing" switches it
/// off, "Web" has automatic gaps.
fn doc(styles: &[Option<&str>]) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.style_defaults.set_space_after(160);
    let mut style = |id: &str, para: ParaProperties| {
        d.styles.insert(
            id.into(),
            ParagraphStyle {
                id: id.into(),
                para,
                ..Default::default()
            },
        );
    };
    let mut none = ParaProperties::default();
    none.set_space_after(0);
    style("NoSpacing", none);
    style(
        "Web",
        ParaProperties {
            auto_spacing: AutoSpacing {
                before: Some(true),
                after: Some(true),
            },
            ..Default::default()
        },
    );
    let blocks: Vec<Block> = styles
        .iter()
        .map(|s| Block::Paragraph(para(&d, *s)))
        .collect();
    d.blocks = blocks.into();
    d
}

fn para(d: &DocumentTree, style: Option<&str>) -> Paragraph {
    let mut p = Paragraph {
        text: "text".into(),
        style_id: style.map(str::to_string),
        ..Default::default()
    };
    d.style_cascade().recompute(&mut p, &d.style_defaults);
    p
}

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn shown(d: &DocumentTree, block: u32) -> (i32, i32) {
    let Spacing {
        before_twips,
        after_twips,
    } = settings(d, block).gaps;
    (before_twips, after_twips)
}

fn settings(d: &DocumentTree, block: u32) -> ParagraphSettings {
    let paths = [BlockPath::top(block)];
    let mut shown = d.paragraph_settings(&paths);
    shown.next().expect("a paragraph")
}

/// Each gap on its own: the other keeps coming from the style.
#[test]
fn one_gap_is_set_and_the_other_stays() {
    let d = doc(&[None, Some("NoSpacing")]);
    let d = d
        .try_set_paragraph_spacing(at(0), at(1), Some(12.0), None)
        .expect("changed");
    assert_eq!((shown(&d, 0), shown(&d, 1)), ((240, 160), (240, 0)));
    let p = d.nth_paragraph(0).unwrap();
    assert!(p.direct_overrides.names_space_before() && !p.direct_overrides.names_space_after());
    /* The resolved view is the cascade's: a restyle keeps the direct gap. */
    let mut again = p.clone();
    d.style_cascade().recompute(&mut again, &d.style_defaults);
    assert_eq!(again.props, p.props);
}

/// Zero is a value: it holds the template's 8 pt off.
#[test]
fn zero_is_stored_as_a_value() {
    let d = doc(&[None])
        .try_set_paragraph_spacing(at(0), at(0), None, Some(0.0))
        .expect("changed");
    assert_eq!(shown(&d, 0), (0, 0));
    let p = d.nth_paragraph(0).unwrap();
    assert!(p.direct_overrides.spacing_zero.after);
}

/// Nothing to change: no new document (so no undo step). A mixed range
/// changes only what differs.
#[test]
fn a_no_op_changes_nothing() {
    let d = doc(&[None, Some("NoSpacing")]);
    let set = |b, a| d.try_set_paragraph_spacing(at(0), at(0), b, a);
    assert!(set(None, None).is_none());
    assert!(set(Some(0.0), Some(8.0)).is_none(), "what it shows already");
    let both = d
        .try_set_paragraph_spacing(at(0), at(1), None, Some(8.0))
        .expect("the second one changes");
    let direct = |i| {
        both.nth_paragraph(i)
            .unwrap()
            .direct_overrides
            .names_space_after()
    };
    assert!(!direct(0) && direct(1));
}

/// A number switches the automatic gap off on its side only.
#[test]
fn a_number_replaces_an_automatic_gap() {
    let d = doc(&[Some("Web")]);
    assert_eq!(shown(&d, 0), (280, 280));
    let d = d
        .try_set_paragraph_spacing(at(0), at(0), Some(6.0), None)
        .expect("changed");
    assert_eq!(shown(&d, 0), (120, 280));
    let auto = d.nth_paragraph(0).unwrap().direct_overrides.auto_spacing;
    assert_eq!((auto.before, auto.after), (Some(false), None));
}

/// In a table whose style takes the space away ("Table Grid"), the shown
/// gap is the laid-out one — so 8 pt, the template's own number, is a
/// change there.
#[test]
fn a_cell_compares_with_what_its_table_style_leaves() {
    let mut d = doc(&[]);
    let cell = |d: &DocumentTree| TableCell {
        blocks: vec![Block::Paragraph(para(d, None))],
        ..Default::default()
    };
    let mut table = Table {
        rows: vec![TableRow {
            cells: vec![cell(&d), cell(&d)],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    table.props.table_style_id = Some("TableGrid".into());
    let mut grid = TableStyle::default();
    grid.parts
        .entry(TableRegion::WholeTable)
        .or_default()
        .para
        .set_space_after(0);
    d.table_styles.insert("TableGrid".into(), grid);
    d.blocks.push_back(Block::Table(table));
    let path = |col| BlockPath {
        steps: vec![
            PathStep::Block(0),
            PathStep::Cell { row: 0, col },
            PathStep::Block(0),
        ],
    };
    let after = |d: &DocumentTree, col| {
        let paths = [path(col)];
        let shown = d.paragraph_settings(&paths).next();
        shown.expect("a cell").gaps.after_twips
    };
    assert_eq!((after(&d, 0), after(&d, 1)), (0, 0));
    let pos = |col| LogicalPos::new(path(col), 0);
    let d = d
        .try_set_paragraph_spacing(pos(0), pos(0), None, Some(8.0))
        .expect("0 -> 8 pt");
    assert_eq!((after(&d, 0), after(&d, 1)), (160, 0));
}

/// Word's built-in Heading 6 - 9 say `w:after="0"`: over the template's
/// 8 pt that zero has to be named (#623), or the materialized style (#785)
/// keeps the 8 pt.
#[test]
fn a_built_in_headings_zero_holds_the_templates_gap_off() {
    for (id, want) in [
        ("Heading1", (360, 80)),
        ("Heading6", (40, 0)),
        ("Heading8", (0, 0)),
        ("Title", (0, 80)),
    ] {
        let (mut d, style) = doc(&[]).with_style_for(id);
        let p = para(&d, Some(&style));
        d.blocks.push_back(Block::Paragraph(p));
        assert_eq!(shown(&d, 0), want, "{id}");
    }
}

/// A style that switches everything on (and widow control off), and what a
/// paragraph of it would have to say to be ordinary.
fn loud() -> DocumentTree {
    let mut d = doc(&[None]);
    let mut indent = Indent::default();
    indent.set_start(720);
    indent.set_hanging(360);
    d.styles.insert(
        "Loud".into(),
        ParagraphStyle {
            id: "Loud".into(),
            para: ParaProperties {
                alignment: Some(Alignment::Center),
                outline_level: Some(1),
                indent,
                line_height: Some(LineHeight::Exact { twips: 400 }),
                contextual_spacing: Some(true),
                widow_control: Some(false),
                keep_next: Some(true),
                keep_lines: Some(true),
                page_break_before: Some(true),
                suppress_line_numbers: Some(true),
                suppress_auto_hyphens: Some(true),
                ..ParaProperties::default()
            },
            ..Default::default()
        },
    );
    let p = para(&d, Some("Loud"));
    d.blocks = vec![Block::Paragraph(p)].into();
    d
}

fn quiet() -> ParagraphPatch {
    ParagraphPatch {
        align: Ask::Is(AlignTo::Left),
        outline_level: Ask::Is(BODY_TEXT_LEVEL),
        start: Ask::Is(0),
        first_line: Ask::Is(0),
        line: Ask::Is(LineHeight::SINGLE),
        contextual_spacing: Ask::Is(false),
        widow_control: Ask::Is(true),
        keep_next: Ask::Is(false),
        keep_lines: Ask::Is(false),
        page_break_before: Ask::Is(false),
        suppress_line_numbers: Ask::Is(false),
        suppress_auto_hyphens: Ask::Is(false),
        ..ParagraphPatch::default()
    }
}

fn change(d: &DocumentTree, patch: &ParagraphPatch) -> Option<DocumentTree> {
    d.try_set_paragraph_settings(at(0), at(0), patch)
}

fn own(d: &DocumentTree) -> (ParaProperties, Vec<String>) {
    let p = d.nth_paragraph(0).expect("a paragraph");
    let bag = GrabBag::fragments_of(&p.direct_overrides.grab_bag).iter();
    let bag = bag.map(|f| String::from_utf8_lossy(f).into_owned());
    (p.direct_overrides.clone(), bag.collect())
}

/// "Off" is a value like any other: it wins over the style's "on", in the
/// model and in the elements the writer takes from the grab bag. Asked back,
/// nothing of the paragraph's own is left.
#[test]
fn off_wins_over_a_style_that_says_on() {
    let d = loud();
    assert!(settings(&d, 0).page_break_before && settings(&d, 0).keep_next);
    let off = change(&d, &quiet()).expect("changed");
    assert_eq!(
        settings(&off, 0),
        ParagraphSettings {
            gaps: settings(&d, 0).gaps,
            indent: settings(&off, 0).indent,
            direction: TextDirection::Ltr,
            alignment: Alignment::Start,
            outline_level: BODY_TEXT_LEVEL,
            line: LineHeight::SINGLE,
            contextual_spacing: false,
            widow_control: true,
            keep_next: false,
            keep_lines: false,
            page_break_before: false,
            suppress_line_numbers: false,
            suppress_auto_hyphens: false,
        }
    );
    let shown = settings(&off, 0).indent;
    assert_eq!((shown.start_twips, shown.first_line()), (0, 0));
    let (direct, bag) = own(&off);
    assert_eq!(
        (
            direct.keep_next,
            direct.page_break_before,
            direct.widow_control
        ),
        (Some(false), Some(false), Some(true))
    );
    for element in [
        "<w:contextualSpacing w:val=\"0\"/>",
        "<w:widowControl/>",
        "<w:suppressAutoHyphens w:val=\"0\"/>",
        "<w:suppressLineNumbers w:val=\"0\"/>",
        "<w:outlineLvl w:val=\"9\"/>",
    ] {
        assert_eq!(bag.iter().filter(|f| *f == element).count(), 1, "{element}");
    }
    assert_eq!(bag.len(), 5);
    assert!(change(&off, &quiet()).is_none(), "it shows that already");

    /* What the style says, asked for by hand: nothing of its own is needed. */
    let style = settings(&d, 0);
    let on = ParagraphPatch {
        align: Ask::Is(AlignTo::Center),
        outline_level: Ask::Is(style.outline_level),
        start: Ask::Is(720),
        first_line: Ask::Is(-360),
        line: Ask::Is(style.line),
        contextual_spacing: Ask::Is(true),
        widow_control: Ask::Is(false),
        keep_next: Ask::Is(true),
        keep_lines: Ask::Is(true),
        page_break_before: Ask::Is(true),
        suppress_line_numbers: Ask::Is(true),
        suppress_auto_hyphens: Ask::Is(true),
        ..ParagraphPatch::default()
    };
    let again = change(&off, &on).expect("changed");
    assert_eq!(settings(&again, 0), style);
    assert_eq!(own(&again).0, own(&d).0, "nothing of its own is left");
}

/// "The style's" takes the paragraph's own value away and nothing else.
#[test]
fn the_styles_settings_come_back_one_by_one() {
    let d = change(&loud(), &quiet()).expect("changed");
    let some = ParagraphPatch {
        keep_next: Ask::Beneath,
        widow_control: Ask::Beneath,
        start: Ask::Beneath,
        line: Ask::Beneath,
        ..ParagraphPatch::default()
    };
    let d = change(&d, &some).expect("changed");
    let shown = settings(&d, 0);
    assert!(shown.keep_next && !shown.widow_control && !shown.keep_lines);
    assert_eq!(shown.line, LineHeight::Exact { twips: 400 });
    assert_eq!(
        (shown.indent.start_twips, shown.indent.first_line()),
        (720, 0)
    );
    let (direct, bag) = own(&d);
    assert_eq!((direct.keep_next, direct.keep_lines), (None, Some(false)));
    assert!(!bag.iter().any(|f| f.starts_with("<w:widowControl")));
    assert_eq!(bag.len(), 4);
    assert!(change(&d, &some).is_none());
    assert!(change(&d, &ParagraphPatch::default()).is_none());
}

/// A side of the page is resolved by the direction the paragraph has AFTER
/// the change; without one a paragraph that turns around changes sides.
#[test]
fn sides_follow_the_new_direction() {
    let d = doc(&[None]);
    let rtl = ParagraphPatch {
        direction: Ask::Is(TextDirection::Rtl),
        ..ParagraphPatch::default()
    };
    let turned = change(&d, &rtl).expect("changed");
    assert_eq!(settings(&turned, 0).side(), AlignTo::Right);
    assert_eq!(own(&turned).0.alignment, None);
    let kept = ParagraphPatch {
        align: Ask::Is(AlignTo::Left),
        left: Some(400),
        right: Some(100),
        ..rtl
    };
    let kept = change(&d, &kept).expect("changed");
    let shown = settings(&kept, 0);
    assert_eq!(shown.side(), AlignTo::Left);
    assert_eq!(shown.alignment, Alignment::End);
    assert_eq!(shown.indents_by_side(), (400, 100));
    assert_eq!(
        (shown.indent.start_twips, shown.indent.end_twips),
        (100, 400)
    );
}

/// The indents of a list item come from its list: one of its own wins, and
/// "the style's" brings the list's back.
#[test]
fn a_list_item_goes_back_to_the_indent_of_its_list() {
    let d = doc(&[None]);
    let d = d.toggle_list_on_range(at(0), at(0), ListSynthesisKind::Bullet);
    let list = settings(&d, 0).indent;
    assert!(list.start_twips > 0 && list.first_line() < 0);
    let own_indent = ParagraphPatch {
        start: Ask::Is(0),
        first_line: Ask::Is(0),
        ..ParagraphPatch::default()
    };
    let flush = change(&d, &own_indent).expect("changed");
    let shown = settings(&flush, 0).indent;
    assert_eq!((shown.start_twips, shown.first_line()), (0, 0));
    assert!(flush.nth_paragraph(0).unwrap().list_item.is_some());
    let back = ParagraphPatch {
        start: Ask::Beneath,
        first_line: Ask::Beneath,
        ..ParagraphPatch::default()
    };
    let back = change(&flush, &back).expect("changed");
    assert_eq!(settings(&back, 0).indent, list);
    assert!(own(&back).0.indent == Indent::default());
}

/// Issue #1143 — a session keeps "off" apart from "nothing said"; the `false`
/// of an older build, which could not, is the latter.
#[test]
fn a_session_keeps_a_page_break_that_is_off() {
    #[derive(serde::Serialize)]
    struct Older {
        page_break_before: bool,
    }
    let read = |bytes: &[u8]| {
        let props: ParaProperties = rmp_serde::from_slice(bytes).expect("decode");
        props.page_break_before
    };
    for page_break_before in [None, Some(false), Some(true)] {
        let said = ParaProperties {
            page_break_before,
            ..Default::default()
        };
        let bytes = rmp_serde::to_vec_named(&said).expect("encode");
        assert_eq!(read(&bytes), page_break_before);
    }
    for (page_break_before, means) in [(false, None), (true, Some(true))] {
        let bytes = rmp_serde::to_vec_named(&Older { page_break_before }).expect("encode");
        assert_eq!(read(&bytes), means);
    }
}
