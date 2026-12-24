//! Issue #901 — a selection that ends at the very start of a paragraph
//! (Shift+Down over one line) formats and shows the paragraph above it only:
//! every paragraph tool, through the real dispatcher, in the body, a table
//! and a header.

use super::*;
use bridge::{ClearFormattingScope, HeaderFooterArea, ListKind, SelectionFormat as F};
use engine::{Alignment as Align, ParaProperties};

fn block_on<X: std::future::Future>(fut: X) -> X::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn engine_with(texts: &[&str]) -> Engine {
    let mut e = assemble_engine(None, None);
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let font = LoadedFont::parse("liberation".to_string(), bytes).expect("parse test font");
    e.fonts.insert("liberation".to_string(), Arc::new(font));
    e.layout_cfg = Some(RenderConfig::shell_default());
    let texts = texts.iter().map(|t| (*t).to_string());
    e.undo = UndoStack::new(DocumentTree::from_paragraphs(texts), 100);
    e
}

fn select(e: &mut Engine, start: (u32, u32), end: (u32, u32)) -> Event {
    let range = BridgeLogicalRange {
        start: bpos_top(start.0, start.1),
        end: bpos_top(end.0, end.1),
    };
    let caret = range.end.clone();
    apply(e, Command::SetSelection { range, caret })
}

fn props(e: &Engine, idx: u32) -> ParaProperties {
    let doc = e.selection_doc();
    doc.nth_paragraph(idx).expect("paragraph").props.clone()
}

fn alignments<const N: usize>(e: &Engine) -> [Option<Align>; N] {
    std::array::from_fn(|i| props(e, i as u32).alignment)
}

/// Every paragraph tool that takes a range, named for the assertion.
fn tools(range: BridgeLogicalRange) -> Vec<(&'static str, Command)> {
    let red = Color {
        r: 200,
        g: 0,
        b: 0,
        a: 255,
    };
    let side = bridge::BridgeBorderStroke {
        style: bridge::BridgeBorderStyle::Single,
        size_eighth_pt: 8,
        color: Some(red),
        ..Default::default()
    };
    vec![
        (
            "align",
            Command::SetParagraphAlign {
                range: Some(range.clone()),
                align: BridgeAlignment::Center,
            },
        ),
        (
            "direction",
            Command::SetParagraphDirection {
                range: Some(range.clone()),
                direction: Direction::Rtl,
            },
        ),
        (
            "indent",
            Command::SetParagraphIndent {
                range: Some(range.clone()),
                start_pt: Some(36.0),
                end_pt: Some(0.0),
                first_line_pt: Some(0.0),
            },
        ),
        (
            "line spacing",
            Command::SetLineSpacing {
                range: Some(range.clone()),
                multiplier: 2.0,
            },
        ),
        (
            "spacing",
            Command::SetParagraphSpacing {
                range: Some(range.clone()),
                before_pt: Some(12.0),
                after_pt: None,
            },
        ),
        (
            "shading",
            Command::SetParagraphShading {
                range: Some(range.clone()),
                color: Some(red),
            },
        ),
        (
            "borders",
            Command::SetParagraphBorders {
                range: Some(range.clone()),
                borders: bridge::BridgeCellBorders {
                    top: Some(side.clone()),
                    bottom: Some(side),
                    ..Default::default()
                },
                edges: None,
            },
        ),
        (
            "tab stops",
            Command::SetTabStops {
                range: Some(range.clone()),
                stops: vec![bridge::BridgeTabStop {
                    position_pt: 100.0,
                    kind: bridge::BridgeTabKind::Left,
                    leader: None,
                }],
            },
        ),
        (
            "list",
            Command::ToggleList {
                range: Some(range.clone()),
                kind: ListKind::Bullet,
            },
        ),
        (
            "style",
            Command::ApplyStyle {
                range: Some(range),
                style_id: Some("Heading1".into()),
            },
        ),
        ("indent key", Command::FormatSelection { op: F::IndentMore }),
        (
            "spacing key",
            Command::FormatSelection {
                op: F::SpacingDouble,
            },
        ),
        (
            "list key",
            Command::FormatSelection {
                op: F::NumberedList,
            },
        ),
        (
            "alignment key",
            Command::FormatSelection { op: F::AlignCenter },
        ),
    ]
}

/// One line selected with Shift+Down: every tool changes that paragraph, one
/// undo step, and leaves the next one alone.
#[test]
fn every_paragraph_tool_formats_the_paragraph_above_only() {
    let range = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(1, 0),
    };
    for (name, cmd) in tools(range) {
        let mut e = engine_with(&["one", "two", "three"]);
        select(&mut e, (0, 0), (1, 0));
        let before: Vec<_> = (0..3).map(|i| props(&e, i)).collect();
        let steps = e.undo.depth();
        apply(&mut e, cmd);
        assert_eq!(e.undo.depth(), steps + 1, "{name}: one step");
        assert_ne!(props(&e, 0), before[0], "{name}: the selected paragraph");
        assert_eq!(props(&e, 1), before[1], "{name}: the next one");
        let next = e.undo.current().nth_paragraph(1).unwrap().clone();
        assert_eq!(next.style_id, None, "{name}");
        assert!(!next.dirty, "{name}: the next one is not touched at all");
    }
}

/// The same tools at a bare caret in front of a paragraph format it.
#[test]
fn a_caret_at_the_start_formats_its_own_paragraph() {
    let caret = BridgeLogicalRange {
        start: bpos_top(1, 0),
        end: bpos_top(1, 0),
    };
    for (name, cmd) in tools(caret) {
        let mut e = engine_with(&["one", "two", "three"]);
        select(&mut e, (1, 0), (1, 0));
        let before = props(&e, 1);
        apply(&mut e, cmd);
        assert_ne!(props(&e, 1), before, "{name}");
        assert_eq!(props(&e, 0), ParaProperties::default(), "{name}");
    }
}

/// The toolbar shows the paragraph the tools act on, not the one the caret
/// touches; a key that toggles asks the same one.
#[test]
fn the_toolbar_reads_the_paragraph_the_tools_format() {
    let mut e = engine_with(&["one", "two"]);
    select(&mut e, (0, 0), (0, 0));
    apply(&mut e, Command::FormatSelection { op: F::IndentMore });
    apply(&mut e, Command::FormatSelection { op: F::AlignCenter });
    apply(
        &mut e,
        Command::ApplyStyle {
            range: None,
            style_id: Some("Heading1".into()),
        },
    );
    let Event::SelectionChanged {
        paragraph_alignment,
        paragraph_style_id,
        paragraph_indent,
        paragraph_direction,
        paragraph_spacing,
        ..
    } = select(&mut e, (0, 0), (1, 0))
    else {
        panic!("a selection");
    };
    assert_eq!(paragraph_alignment, BridgeAlignment::Center);
    assert_eq!(paragraph_style_id.as_deref(), Some("Heading1"));
    assert_eq!(paragraph_indent.start_pt, 36.0);
    assert_eq!(paragraph_direction, Some(Direction::Ltr));
    assert!(
        paragraph_spacing.before_pt.is_some_and(|pt| pt > 0.0),
        "Heading 1's own space before, not mixed: {paragraph_spacing:?}"
    );
    /* It is centred already, so the key takes it back. */
    apply(&mut e, Command::FormatSelection { op: F::AlignCenter });
    assert_eq!(alignments(&e), [Some(Align::Start), None]);

    /* One character further and both are read, and formatted. */
    select(&mut e, (0, 0), (1, 1));
    apply(&mut e, Command::FormatSelection { op: F::AlignCenter });
    assert_eq!(alignments(&e), [Some(Align::Center); 2]);
}

/// Upwards (the anchor in front of the lower paragraph) is the same range.
#[test]
fn the_direction_of_the_selection_does_not_matter() {
    let mut e = engine_with(&["one", "two"]);
    let range = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(1, 0),
    };
    let caret = range.start.clone();
    apply(&mut e, Command::SetSelection { range, caret });
    apply(&mut e, Command::FormatSelection { op: F::AlignRight });
    assert_eq!(alignments(&e), [Some(Align::End), None]);
}

/// Ctrl+Q and the list level (Tab over whole items) follow the same rule.
#[test]
fn a_paragraph_reset_and_a_list_level_leave_the_next_one() {
    let mut e = engine_with(&["one", "two"]);
    select(&mut e, (0, 0), (1, 3));
    apply(&mut e, Command::FormatSelection { op: F::AlignCenter });
    select(&mut e, (0, 0), (1, 0));
    let scope = ClearFormattingScope::Paragraph;
    apply(&mut e, Command::ClearFormatting { scope });
    assert_eq!(alignments(&e), [None, Some(Align::Center)]);

    select(&mut e, (0, 0), (1, 3));
    apply(&mut e, Command::FormatSelection { op: F::BulletList });
    select(&mut e, (0, 0), (1, 0));
    apply(&mut e, Command::TabKey { shift: false });
    let level = |e: &Engine, i| {
        let item = e.undo.current().nth_paragraph(i).unwrap().list_item;
        item.expect("a list item").ilvl
    };
    assert_eq!((level(&e, 0), level(&e, 1)), (1, 0));
}

/// Select All holds the mark of an empty last paragraph, which ends where it
/// starts.
#[test]
fn select_all_reaches_an_empty_last_paragraph() {
    let mut e = engine_with(&["one", "two", ""]);
    apply(&mut e, Command::SelectAll);
    apply(&mut e, Command::FormatSelection { op: F::AlignCenter });
    assert_eq!(alignments(&e), [Some(Align::Center); 3]);
    /* The same range placed by hand does not hold it. */
    let mut e = engine_with(&["one", "two", ""]);
    select(&mut e, (0, 0), (2, 0));
    apply(&mut e, Command::FormatSelection { op: F::AlignCenter });
    assert_eq!(
        alignments(&e),
        [Some(Align::Center), Some(Align::Center), None]
    );
}

fn in_cell(row: u32, col: u32, inner: u32) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row, col },
            BridgePathStep::Block { idx: inner },
        ],
    }
}

/// A selected cell is selected with all its marks: an empty last paragraph
/// in it is formatted too.
#[test]
fn a_cell_rectangle_reaches_its_empty_paragraphs() {
    let mut e = engine_with(&["body"]);
    let doc = e.undo.current().insert_table(EngineBlockPath::top(1), 1, 2);
    e.undo = UndoStack::new(doc, 100);
    let place = |e: &mut Engine, a: BridgeLogicalPos, b: BridgeLogicalPos| {
        let caret = b.clone();
        let range = BridgeLogicalRange { start: a, end: b };
        apply(e, Command::SetSelection { range, caret });
    };
    let at = |path, offset| BridgeLogicalPos { path, offset };
    place(&mut e, at(in_cell(0, 0, 0), 0), at(in_cell(0, 0, 0), 0));
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "text".into(),
        },
    );
    apply(&mut e, Command::SplitParagraph { at: None });
    place(&mut e, at(in_cell(0, 0, 0), 0), at(in_cell(0, 1, 0), 0));
    assert!(matches!(
        e.selection.as_ref().unwrap().kind,
        SelectionKind::TableCells { .. }
    ));
    apply(&mut e, Command::FormatSelection { op: F::AlignCenter });
    for path in [in_cell(0, 0, 0), in_cell(0, 0, 1), in_cell(0, 1, 0)] {
        let doc = e.undo.current();
        let p = doc
            .paragraph_at_path(&bridge_to_engine_path(path.clone()))
            .unwrap();
        assert_eq!(p.props.alignment, Some(Align::Center), "{path:?}");
    }
}

/// A header: the buttons (which had a path of their own there) and the keys.
#[test]
fn a_header_follows_the_same_rule() {
    let mut e = engine_with(&["body"]);
    select(&mut e, (0, 0), (0, 0));
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    for (i, line) in ["one", "two"].into_iter().enumerate() {
        if i > 0 {
            apply(&mut e, Command::SplitParagraph { at: None });
        }
        apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: line.into(),
            },
        );
    }
    select(&mut e, (0, 0), (1, 0));
    let range = || BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(1, 0),
    };
    let steps = e.undo.depth();
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(range()),
            align: BridgeAlignment::Center,
        },
    );
    assert_eq!(e.undo.depth(), steps + 1);
    assert_eq!(alignments(&e), [Some(Align::Center), None]);
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(range()),
            kind: ListKind::Number,
        },
    );
    assert!(props(&e, 0).list_item.is_some());
    assert!(props(&e, 1).list_item.is_none());
    /* What is there already is no step. */
    let steps = e.undo.depth();
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(range()),
            align: BridgeAlignment::Center,
        },
    );
    assert_eq!(e.undo.depth(), steps);
    assert_eq!(props(&e, 0).alignment, Some(Align::Center));
    let body = e.undo.current().nth_paragraph(0).unwrap();
    assert_eq!(body.props.alignment, None);
}
