//! Issues #714 / #716 — a copy → paste keeps what the copied paragraphs
//! and tables ARE, not only their text.
//!
//! `GetSelectionAsClipboard` used to write every paragraph as a bare `<p>`
//! and a table without its merges, and `PasteHtml` read neither back: a
//! paste lost the paragraph direction (an RTL paragraph starting with a
//! Latin word flipped to LTR), the alignment, list membership and level,
//! the heading style and every link target; a merged table lost its
//! merges and shifted the cells after a vertical one a column left.
//!
//! Every test drives the real doors through `Engine::apply_sync` on
//! headless engines: the fragment is copied in one and pasted into
//! another (a fresh document, like a second tab) or back into the first.

use super::*;
use bridge::{Alignment as BridgeAlignment, Direction, ListKind};
use engine::{Block, VMergeRole};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

fn top(idx: u32) -> BridgeBlockPath {
    BridgeBlockPath::top(idx)
}

fn cell(table: u32, row: u32, col: u32) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: table },
            BridgePathStep::Cell { row, col },
            BridgePathStep::Block { idx: 0 },
        ],
    }
}

fn pos(path: BridgeBlockPath, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos { path, offset }
}

fn range(start: BridgeLogicalPos, end: BridgeLogicalPos) -> BridgeLogicalRange {
    BridgeLogicalRange { start, end }
}

fn para(e: &Engine, idx: usize) -> engine::Paragraph {
    match e.undo.current().blocks.get(idx) {
        Some(Block::Paragraph(p)) => p.clone(),
        other => panic!("block {idx} is not a paragraph: {other:?}"),
    }
}

fn table(e: &Engine, idx: usize) -> engine::Table {
    match e.undo.current().blocks.get(idx) {
        Some(Block::Table(t)) => t.clone(),
        other => panic!("block {idx} is not a table: {other:?}"),
    }
}

/// `(gridSpan, vMerge, text)` of every cell, row by row.
fn shape(t: &engine::Table) -> Vec<Vec<(u8, VMergeRole, String)>> {
    t.rows
        .iter()
        .map(|r| {
            r.cells
                .iter()
                .map(|c| {
                    let text: String = c
                        .blocks
                        .iter()
                        .filter_map(Block::as_paragraph)
                        .map(|p| p.text.as_str())
                        .collect();
                    (c.props.grid_span.max(1), c.props.v_merge, text)
                })
                .collect()
        })
        .collect()
}

fn is_bullet(e: &Engine, item: engine::ListItem) -> bool {
    matches!(
        e.undo
            .current()
            .numbering
            .level_for(item.num_id, item.ilvl)
            .map(|l| &l.num_fmt),
        Some(engine::numbering::NumFmt::Bullet)
    )
}

const RTL_LATIN_FIRST: &str = "Hello \u{645}\u{631}\u{62d}\u{628}\u{627}";
const LINK: &str = "https://example.com/x?a=1&b=2";

/// The source document:
/// 0. an explicitly RTL, centred bullet item whose first strong letter is
///    Latin (first-strong would make it LTR);
/// 1. a level-1 item of the same list;
/// 2. a `Heading2` paragraph;
/// 3. a paragraph whose word `site` links to [`LINK`];
/// 4. a 3×3 table: column 0 merged over rows 0–1, row 2 merged over
///    columns 1–2;
/// 5. `after`.
fn source() -> Engine {
    let mut doc = DocumentTree::from_paragraphs(
        [
            RTL_LATIN_FIRST,
            "second item",
            "Heading text",
            "visit site",
            "after",
        ]
        .map(String::from),
    );
    let mut blocks = doc.blocks.clone();
    if let Some(Block::Paragraph(p)) = blocks.get_mut(3) {
        p.hyperlinks.push(engine::Hyperlink {
            start: 6,
            end: 10,
            target: LINK.into(),
            ..Default::default()
        });
    }
    doc.blocks = blocks;
    let mut e = Engine::new_headless(doc);
    let whole = |i: u32, len: u32| range(pos(top(i), 0), pos(top(i), len));
    ok(
        &mut e,
        Command::SetParagraphDirection {
            range: Some(whole(0, 1)),
            direction: Direction::Rtl,
        },
    );
    ok(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(whole(0, 1)),
            align: BridgeAlignment::Center,
        },
    );
    ok(
        &mut e,
        Command::ToggleList {
            range: Some(range(pos(top(0), 0), pos(top(1), 1))),
            kind: ListKind::Bullet,
        },
    );
    ok(
        &mut e,
        Command::ChangeListLevel {
            range: Some(whole(1, 1)),
            delta: 1,
        },
    );
    ok(
        &mut e,
        Command::ApplyStyle {
            /* All of its text: part of it would take the style's character
            half (issue #801). */
            range: Some(whole(2, "Heading text".len() as u32)),
            style_id: Some("Heading2".into()),
        },
    );
    ok(
        &mut e,
        Command::InsertTable {
            at: top(4),
            rows: 3,
            cols: 3,
        },
    );
    for r in 0..3 {
        for c in 0..3 {
            let at = pos(cell(4, r, c), 0);
            ok(
                &mut e,
                Command::SetSelection {
                    range: range(at.clone(), at.clone()),
                    caret: at,
                },
            );
            ok(
                &mut e,
                Command::InsertText {
                    at: None,
                    text: format!("r{r}c{c}"),
                },
            );
        }
    }
    for (from_row, from_col, to_row, to_col) in [(0, 0, 1, 0), (2, 1, 2, 2)] {
        ok(
            &mut e,
            Command::MergeCells {
                table_path: top(4),
                from_row,
                from_col,
                to_row,
                to_col,
            },
        );
    }
    e
}

/// Select `[start, end)` and copy it: the clipboard's HTML flavour.
fn copy(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) -> String {
    ok(
        e,
        Command::SetSelection {
            range: range(start, end.clone()),
            caret: end,
        },
    );
    let Event::ClipboardPayload { html, .. } = ok(
        e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        },
    ) else {
        panic!("expected ClipboardPayload");
    };
    html
}

fn paste(e: &mut Engine, html: &str) {
    ok(
        e,
        Command::PasteHtml {
            html: html.to_string(),
            media: Vec::new(),
        },
    );
}

/// The acceptance case: the whole fragment copied in one document and
/// pasted into a fresh one keeps every paragraph's direction, alignment,
/// list membership + level (a bullet list of the TARGET), style and link,
/// and the table its merges, cells and grid.
#[test]
fn a_copied_fragment_pastes_into_another_document_with_its_structure() {
    let mut src = source();
    let src_table = table(&src, 4);
    let cells = |row: &[(u8, VMergeRole, String)]| -> Vec<(u8, VMergeRole)> {
        row.iter().map(|(s, v, _)| (*s, *v)).collect()
    };
    let src_shape = shape(&src_table);
    assert_eq!(
        src_shape.iter().map(|r| cells(r)).collect::<Vec<_>>(),
        vec![
            vec![
                (1, VMergeRole::Restart),
                (1, VMergeRole::None),
                (1, VMergeRole::None)
            ],
            vec![
                (1, VMergeRole::Continue),
                (1, VMergeRole::None),
                (1, VMergeRole::None)
            ],
            vec![(1, VMergeRole::None), (2, VMergeRole::None)],
        ],
        "setup: the merges"
    );
    assert_eq!(src_shape[1][1].2, "r1c1", "setup: one text per cell");
    let html = copy(&mut src, pos(top(0), 0), pos(top(5), 5));

    let mut dst = Engine::new_headless(DocumentTree::from_text(""));
    paste(&mut dst, &html);

    let first = para(&dst, 0);
    assert_eq!(first.text, RTL_LATIN_FIRST);
    assert_eq!(first.props.direction, Some(engine::TextDirection::Rtl));
    assert_eq!(first.props.alignment, Some(engine::Alignment::Center));
    let item = first.list_item.expect("still a list item");
    assert_eq!(item.ilvl, 0);
    assert!(is_bullet(&dst, item), "a bullet list of the target");
    assert!(first.resolved_marker.is_some(), "the marker is stamped");

    let second = para(&dst, 1);
    assert_eq!(second.text, "second item");
    assert_eq!(
        second.list_item,
        Some(engine::ListItem {
            num_id: item.num_id,
            ilvl: 1
        })
    );

    assert_eq!(para(&dst, 2).style_id.as_deref(), Some("Heading2"));
    assert_eq!(para(&dst, 2).list_item, None);

    let linked = para(&dst, 3);
    assert_eq!(linked.text, "visit site");
    assert_eq!(linked.hyperlinks.len(), 1, "{:?}", linked.hyperlinks);
    let link = &linked.hyperlinks[0];
    assert_eq!((link.start, link.end, link.target.as_str()), (6, 10, LINK));

    let pasted = table(&dst, 4);
    assert_eq!(shape(&pasted), shape(&src_table));
    assert_eq!(pasted.grid, src_table.grid);
    assert_eq!(pasted.row_spans(), src_table.row_spans());

    assert_eq!(para(&dst, 5).text, "after");

    /* The paste is one undo step. */
    ok(&mut dst, Command::Undo);
    assert_eq!(dst.undo.current().blocks.len(), 1);
}

/// A paste back into the document it was copied from continues its own
/// list (no new list definition).
#[test]
fn a_list_pasted_back_into_its_document_continues_its_list() {
    let mut src = source();
    let html = copy(&mut src, pos(top(0), 0), pos(top(1), 11));
    let own = para(&src, 0).list_item.expect("setup: a list item");
    let lists_before = src.undo.current().numbering.num_instances.len();
    /* Paste into an empty paragraph behind the last one: text there would
    keep its own look (issue #1114). */
    let end = pos(top(5), para(&src, 5).text.len() as u32);
    ok(
        &mut src,
        Command::SetSelection {
            range: range(end.clone(), end.clone()),
            caret: end,
        },
    );
    ok(&mut src, Command::SplitParagraph { at: None });
    paste(&mut src, &html);
    assert_eq!(para(&src, 6).list_item, Some(own));
    assert_eq!(
        para(&src, 7).list_item,
        Some(engine::ListItem {
            num_id: own.num_id,
            ilvl: 1
        })
    );
    assert_eq!(
        src.undo.current().numbering.num_instances.len(),
        lists_before
    );
}
