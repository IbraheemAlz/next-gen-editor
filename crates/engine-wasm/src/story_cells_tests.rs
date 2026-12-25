//! Issue #904 — a paragraph command on a cell rectangle in a header, a note
//! or a text box changes the paragraphs of its cells, as in the body, not the
//! ones between its corners.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Block, Paragraph};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

const STORIES: [&str; 5] = ["body", "header", "footer", "footnote", "text box"];

/// The story `name` with a table of three rows and two columns, its cells
/// `a0 b0 a1 b1 a2 b2`.
fn opened(name: &str) -> Engine {
    let mut e = engine_with(DocumentTree::from_paragraphs(["first".into()]));
    let at = Some(bpos_top(0, 5));
    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    match name {
        "header" => ok(&mut e, band(bridge::HeaderFooterArea::Header)),
        "footer" => ok(&mut e, band(bridge::HeaderFooterArea::Footer)),
        "footnote" => ok(&mut e, Command::InsertFootnote { at }),
        "text box" => ok(
            &mut e,
            Command::InsertTextBox {
                at,
                width_emu: 2_743_200,
                height_emu: 1_371_600,
            },
        ),
        _ => apply(
            &mut e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: bpos_top(0, 5),
                    end: bpos_top(0, 5),
                },
                caret: bpos_top(0, 5),
            },
        ),
    };
    let cells = ["a0", "b0", "a1", "b1", "a2", "b2"];
    let row = |c: &[&str]| format!("<tr><td>{}</td><td>{}</td></tr>", c[0], c[1]);
    let rows: String = cells.chunks(2).map(row).collect();
    let html = format!("<table>{rows}</table>");
    ok(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    e
}

fn blocks(e: &Engine) -> Vec<Block> {
    let doc = e.undo.current();
    match e.active_story.part() {
        Some(at) => doc.story_blocks(&at).expect("the story"),
        None => doc.blocks.iter().cloned().collect(),
    }
}

/// Where the table is, and the paragraph of each of its cells.
fn cells(e: &Engine) -> (u32, Vec<Paragraph>) {
    let blocks = blocks(e);
    let found = blocks.iter().enumerate().find_map(|(i, b)| match b {
        Block::Table(t) => Some((i as u32, t)),
        Block::Paragraph(_) => None,
    });
    let (at, table) = found.expect("the table");
    let cells = table.rows.iter().flat_map(|r| &r.cells);
    let paras = cells.map(|c| c.blocks[0].as_paragraph().expect("text").clone());
    (at, paras.collect())
}

/// Selects the first column as cells.
fn select_column(e: &mut Engine) {
    let (table, _) = cells(e);
    let at = |row, offset| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: table },
                BridgePathStep::Cell { row, col: 0 },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    };
    let range = BridgeLogicalRange {
        start: at(0, 0),
        end: at(2, 2),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
}

/// What a paragraph command can change of `p`.
fn look(p: &Paragraph) -> String {
    let marker = p.resolved_marker.as_ref();
    format!(
        "{:?} {:?} {:?} {marker:?}",
        p.style_id, p.props, p.list_item
    )
}

fn commands() -> Vec<Command> {
    let range = None;
    let line = bridge::BridgeBorderStroke {
        style: bridge::BridgeBorderStyle::Single,
        size_eighth_pt: 8,
        color: None,
        space_pt: None,
        shadow: None,
    };
    vec![
        Command::SetParagraphAlign {
            range: range.clone(),
            align: bridge::Alignment::Center,
        },
        Command::SetParagraphDirection {
            range: range.clone(),
            direction: bridge::Direction::Rtl,
        },
        Command::SetParagraphIndent {
            range: range.clone(),
            start_pt: Some(18.0),
            end_pt: None,
            first_line_pt: None,
        },
        Command::SetTabStops {
            range: range.clone(),
            stops: vec![bridge::BridgeTabStop {
                position_pt: 72.0,
                kind: bridge::BridgeTabKind::Left,
                leader: None,
            }],
        },
        Command::SetLineSpacing {
            range: range.clone(),
            multiplier: 2.0,
        },
        Command::SetParagraphSpacing {
            range: range.clone(),
            before_pt: Some(6.0),
            after_pt: None,
        },
        Command::SetParagraphShading {
            range: range.clone(),
            color: Some(Color {
                r: 255,
                g: 242,
                b: 204,
                a: 255,
            }),
        },
        Command::SetParagraphBorders {
            range: range.clone(),
            borders: bridge::BridgeCellBorders {
                top: Some(line),
                ..Default::default()
            },
            edges: None,
        },
        Command::ApplyStyle {
            range: range.clone(),
            style_id: Some("Heading1".into()),
        },
        Command::ToggleList {
            range: range.clone(),
            kind: bridge::ListKind::Number,
        },
        Command::ChangeListLevel {
            range: range.clone(),
            delta: 1,
        },
        Command::ToggleList {
            range,
            kind: bridge::ListKind::Off,
        },
    ]
}

#[test]
fn a_paragraph_command_changes_the_cells_that_are_selected() {
    for name in STORIES {
        let mut e = opened(name);
        select_column(&mut e);
        for cmd in commands() {
            let before: Vec<String> = cells(&e).1.iter().map(look).collect();
            let depth = e.undo.depth();
            let what = format!("{name}: {cmd:?}");
            ok(&mut e, cmd);
            let after: Vec<String> = cells(&e).1.iter().map(look).collect();
            for (i, (was, is)) in before.iter().zip(&after).enumerate() {
                assert_eq!(was != is, i % 2 == 0, "cell {i} of {what}\n{was}\n{is}");
            }
            assert_eq!(e.undo.depth(), depth + 1, "{what}");
            ok(&mut e, Command::Undo);
            let undone: Vec<String> = cells(&e).1.iter().map(look).collect();
            assert_eq!(undone, before, "{what}");
            ok(&mut e, Command::Redo);
            select_column(&mut e);
        }
    }
}

/// A numbered rectangle is one list.
#[test]
fn the_cells_are_numbered_on() {
    for name in STORIES {
        let mut e = opened(name);
        select_column(&mut e);
        let kind = bridge::ListKind::Number;
        ok(&mut e, Command::ToggleList { range: None, kind });
        let markers: Vec<Option<String>> = cells(&e)
            .1
            .iter()
            .map(|p| p.resolved_marker.as_ref().map(ToString::to_string))
            .collect();
        let want = ["1.", "", "2.", "", "3.", ""].map(|m| (!m.is_empty()).then(|| m.to_owned()));
        assert_eq!(markers, want, "{name}");
    }
}
