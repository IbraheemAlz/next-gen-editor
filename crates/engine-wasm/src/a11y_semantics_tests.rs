//! Issues #758 / #628 — list items and headings in the accessibility
//! mirror's tree, and the deltas that keep them current.
//!
//! The tree tests read `format_docx::test_fixtures::lists_and_headings_docx`
//! (every list / heading shape in one document); the delta tests build
//! plain 200-item lists and drive real `Command`s. The structure the shell
//! makes of these facts (nested `role="list"`s, `role="heading"`) is
//! `ts/src/a11y/tree.test.ts`'s and `a11y-lists-headings.spec.ts`'s.

use super::*;
use format_docx::test_fixtures::lists_and_headings_docx;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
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

fn caret(e: &mut Engine, block: u32, offset: u32) {
    e.selection = Some(SelectionState {
        anchor: bpos_top(block, offset),
        caret: bpos_top(block, offset),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
}

fn range(first: u32, last: u32) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(first, 0),
        end: bpos_top(last, 1),
    }
}

fn fixture() -> Engine {
    let archive = format_docx::read_docx(&lists_and_headings_docx()).expect("read");
    tests::test_engine_with_doc(archive.document)
}

/// `count` paragraphs of about sixty characters, all items of one `kind`
/// list, with the boot `Replace` already taken.
fn long_list(count: u32, kind: bridge::ListKind) -> Engine {
    let mut doc = DocumentTree::new();
    doc.blocks = (0..count)
        .map(|i| {
            engine::Block::Paragraph(engine::Paragraph {
                text: format!("Item number {i} of the list, about sixty characters of plain text"),
                ..Default::default()
            })
        })
        .collect();
    let mut e = tests::test_engine_with_doc(doc);
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(range(0, count - 1)),
            kind,
        },
    );
    assert!(matches!(
        e.build_a11y_delta().as_slice(),
        [A11yPatch::Replace { .. }]
    ));
    e
}

fn paragraph(node: &A11yNode) -> &A11yParagraph {
    let A11yNode::Paragraph(p) = node else {
        panic!("expected a paragraph, got {node:?}");
    };
    p
}

fn text(p: &A11yParagraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// `<h2> III. text` / `<li 1 L2> a) text` — one line per paragraph, regions
/// and tables indented under their name.
fn outline(nodes: &[A11yNode], indent: &str, out: &mut Vec<String>) {
    let deeper = format!("{indent}  ");
    for node in nodes {
        match node {
            A11yNode::Paragraph(p) => {
                let heading = p.heading.map(|h| format!("<h{h}> ")).unwrap_or_default();
                let list = p
                    .list
                    .as_ref()
                    .map(|l| format!("<list {} level {}> {} ", l.num_id, l.level, l.marker))
                    .unwrap_or_default();
                out.push(format!("{indent}{heading}{list}{}", text(p)));
            }
            A11yNode::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    out.push(format!("{indent}[cell {} {}]", cell.row, cell.col));
                    outline(&cell.nodes, &deeper, out);
                }
            }
            A11yNode::Story(s) => {
                out.push(format!("{indent}[header {}]", s.header));
                outline(&s.nodes, &deeper, out);
            }
            A11yNode::TextBox(b) => {
                out.push(format!("{indent}[text box]"));
                outline(&b.nodes, &deeper, out);
            }
            A11yNode::Note(n) => {
                out.push(format!("{indent}[note {}]", n.marker));
                outline(&n.nodes, &deeper, out);
            }
            A11yNode::Comment(c) => out.push(format!("{indent}[comment {}] {}", c.id, c.text)),
        }
    }
}

/// Issues #758 / #628 — the marker the page shows and the level reach the
/// mirror for every list item wherever it sits (body, cell, header,
/// footnote, text box), and a heading its level: by a localized style id
/// whose built-in name is `heading 1`, by the outline level of a custom
/// style.
#[test]
fn every_list_item_and_heading_of_the_fixture_is_described() {
    let mut got = Vec::new();
    outline(&fixture().build_a11y_nodes(), "", &mut got);
    let want = [
        "<h1> Safety rules (draft)",
        "Before you start:",
        "<list 1 level 1> 1. Switch off the power",
        "<list 1 level 2> a) At the main switch",
        "<list 1 level 2> b) At the machine",
        "<list 1 level 1> 2. Wait ten minutes",
        "The display goes dark.",
        "<list 1 level 1> 3. Open the cover",
        "<list 2 level 1> 1. Close the cover",
        "<list 3 level 1> \u{2022} \u{645}\u{641}\u{62a}\u{627}\u{62d} \u{631}\u{628}\u{637}",
        "<h2> <list 4 level 1> I. Maintenance",
        "[cell 0 0]",
        "  <list 3 level 1> \u{2022} cell item one",
        "  <list 3 level 1> \u{2022} cell item two",
        "[cell 0 1]",
        "  cell text",
        "<list 3 level 1> \u{2022} See the box",
        "[text box]",
        "  <list 5 level 1> 1. Hammer",
        "  <list 5 level 1> 2. Pliers",
        "<list 3 level 1> \u{2022} See the note1",
        "[note 1]",
        "  1 Tools:",
        "  <list 3 level 1> \u{2022} Note item",
        "<list 3 level 1> \u{2022} Last item",
        "[header true]",
        "  <list 1 level 1> 1. Header item",
    ];
    assert_eq!(got, want, "\n{}", got.join("\n"));
}

/// Issue #758 — found with the fixture: a list in a text box of an opened
/// `.docx` had no marker at all, on the page or in the mirror (the reader's
/// numbering pass never entered a box). Both show the same markers now.
#[test]
fn a_list_in_a_text_box_paints_the_markers_the_mirror_reads() {
    let (pages, _, _, _) = fixture().build_pages(1.0, false, None).expect("layout");
    let painted: Vec<&str> = pages
        .iter()
        .flat_map(|p| &p.floats)
        .filter_map(|f| f.text_box.as_deref())
        .flat_map(|b| &b.blocks)
        .filter_map(|b| b.as_paragraph()?.marker.as_ref())
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(painted, ["1.", "2."]);
}

/// Issue #628 — a heading bold through its STYLE alone mirrors bold; a run
/// in it that turns bold off does not.
#[test]
fn a_style_bold_heading_mirrors_bold_and_a_direct_off_does_not() {
    let nodes = fixture().build_a11y_nodes();
    let heading = paragraph(&nodes[0]);
    let runs: Vec<(&str, bool)> = heading
        .runs
        .iter()
        .map(|r| (r.text.as_str(), r.bold))
        .collect();
    assert_eq!(runs, [("Safety rules", true), (" (draft)", false)]);
    assert!(paragraph(&nodes[1]).runs.iter().all(|r| !r.bold));
}

/// Issue #628 — a style edit re-sends the paragraphs in that style, with
/// the formatting they now show, and nothing else.
#[test]
fn modifying_the_heading_style_re_sends_its_paragraphs() {
    let mut e = fixture();
    e.build_a11y_delta();
    apply(
        &mut e,
        Command::ModifyStyle {
            style_id: "berschrift1".into(),
            properties: BridgeStyleProperties {
                run_props: Some(bridge::BridgeSpanStylePatch {
                    italic: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            },
        },
    );
    let delta = e.build_a11y_delta();
    let [A11yPatch::Update { index: 0, node }] = delta.as_slice() else {
        panic!("one Update of the heading: {delta:?}");
    };
    assert!(paragraph(node).runs.iter().all(|r| r.italic));
}

/// Applying a heading style through the real command makes the paragraph a
/// heading; back to the default style, it is none.
#[test]
fn applying_a_heading_style_sends_the_level() {
    let mut e = fixture();
    e.build_a11y_delta();
    for (style, heading) in [(Some("berschrift1"), Some(1)), (None, None)] {
        apply(
            &mut e,
            Command::ApplyStyle {
                range: Some(range(1, 1)),
                style_id: style.map(Into::into),
            },
        );
        let delta = e.build_a11y_delta();
        let [A11yPatch::Update { index: 1, node }] = delta.as_slice() else {
            panic!("one Update: {delta:?}");
        };
        assert_eq!(paragraph(node).heading, heading);
    }
}

/// A list paragraph whose level shows no marker reads as the plain text the
/// page shows.
#[test]
fn a_list_paragraph_without_a_marker_is_no_list_item() {
    let mut e = long_list(3, bridge::ListKind::Number);
    let mut doc = e.undo.current().clone();
    for (i, marker) in [None, Some("  "), Some(" 7) ")].into_iter().enumerate() {
        let Some(engine::Block::Paragraph(p)) = doc.blocks.get_mut(i) else {
            unreachable!()
        };
        p.resolved_marker = marker.map(Into::into);
    }
    e.undo = UndoStack::new(doc, 10);
    let markers: Vec<Option<String>> = e
        .build_a11y_nodes()
        .iter()
        .map(|n| paragraph(n).list.as_ref().map(|l| l.marker.clone()))
        .collect();
    assert_eq!(markers, [None, None, Some("7)".to_string())]);
}

fn wire(delta: &[A11yPatch]) -> usize {
    serde_json::to_string(delta).expect("json").len()
}

/// Issue #758 — one keystroke in a 200-item list sends that paragraph and
/// nothing else: 283 bytes of JSON, 46 of them the item's own facts (it
/// was 237 before they existed; the full tree is about 50 KB).
#[test]
fn a_keystroke_in_a_long_list_sends_one_small_update() {
    for kind in [bridge::ListKind::Bullet, bridge::ListKind::Number] {
        let mut e = long_list(200, kind);
        caret(&mut e, 100, 4);
        apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: "x".into(),
            },
        );
        let delta = e.build_a11y_delta();
        assert!(
            matches!(delta.as_slice(), [A11yPatch::Update { index: 100, .. }]),
            "{delta:?}"
        );
        assert!(wire(&delta) <= 300, "{} bytes", wire(&delta));
    }
}

/// Issue #758 — an Enter at the top of a numbered list gives every later
/// item another number: they are all re-labelled, in a few bytes each
/// (1.8 KB; 56 KB when the renumbered items were sent whole), and no
/// item's text is sent again. A bullet list re-labels nothing.
#[test]
fn an_enter_at_the_top_relabels_the_rest_of_a_numbered_list() {
    let mut e = long_list(200, bridge::ListKind::Number);
    caret(&mut e, 0, 4);
    apply(&mut e, Command::SplitParagraph { at: None });
    let delta = e.build_a11y_delta();
    let [
        A11yPatch::Update { index: 0, .. },
        A11yPatch::Insert { index: 1, node },
        A11yPatch::Relabel { index: 2, markers },
    ] = delta.as_slice()
    else {
        panic!("update, insert, relabel: {delta:?}");
    };
    assert_eq!(paragraph(node).list.as_ref().unwrap().marker, "2.");
    let want: Vec<String> = (3..=201).map(|n| format!("{n}.")).collect();
    assert_eq!(*markers, want);
    assert!(wire(&delta) < 2_500, "{} bytes", wire(&delta));

    let mut e = long_list(200, bridge::ListKind::Bullet);
    caret(&mut e, 0, 4);
    apply(&mut e, Command::SplitParagraph { at: None });
    let delta = e.build_a11y_delta();
    assert!(
        matches!(
            delta.as_slice(),
            [A11yPatch::Update { .. }, A11yPatch::Insert { .. }]
        ),
        "{delta:?}"
    );
}

/// Issue #829 — an Enter above a table: the table, the text box behind it and
/// the item that is anchored in get their new block number, and nothing but
/// that number.
#[test]
fn an_enter_above_a_table_moves_only_its_number() {
    let mut e = fixture();
    let mut mirror = Vec::new();
    apply_patches(&mut mirror, e.build_a11y_delta());
    caret(&mut e, 0, 0);
    apply(&mut e, Command::SplitParagraph { at: None });
    let delta = e.build_a11y_delta();
    assert!(
        matches!(
            delta.as_slice(),
            [
                A11yPatch::Shift {
                    index: 11,
                    count: 3,
                    by: 1
                },
                A11yPatch::Insert { index: 0, .. }
            ]
        ),
        "{delta:?}"
    );
    apply_patches(&mut mirror, delta);
    assert_eq!(mirror, e.build_a11y_nodes());
}

/// Issue #829 — text goes in, out and back in above a table of 500 cells, and
/// a text box with a table and a box in it stands behind that: no table is
/// sent again, whatever the edit.
#[test]
fn an_edit_above_a_large_table_sends_no_table() {
    let e = fixture();
    let mut doc = e.undo.current().clone();
    let boxed = doc.blocks.iter().find_map(|b| match b {
        engine::Block::Paragraph(p) => p.inline_objects.first().cloned(),
        engine::Block::Table(_) => None,
    });
    let mut boxed = boxed.expect("the fixture's text box");
    let host = |object: engine::InlineObject| {
        engine::Block::Paragraph(engine::Paragraph {
            text: format!("\u{FFFC}{}", "x".repeat(4)),
            inline_objects: vec![engine::InlineObject { at: 0, ..object }],
            ..Default::default()
        })
    };
    let inner = host(boxed.clone());
    let engine::InlineKind::TextBox { story, .. } = &mut boxed.kind else {
        panic!("a text box");
    };
    let cell = || engine::TableCell {
        blocks: vec![inner.clone()],
        ..Default::default()
    };
    let row = |cells: Vec<engine::TableCell>| engine::TableRow {
        cells,
        ..Default::default()
    };
    let table = |rows: Vec<engine::TableRow>| {
        engine::Block::Table(engine::Table {
            rows: rows.into(),
            ..Default::default()
        })
    };
    story.body = vec![table(vec![row(vec![cell()])]), inner.clone()];
    let plain = || engine::TableCell {
        blocks: vec![engine::Block::Paragraph(engine::Paragraph {
            text: "one cell of five hundred".into(),
            ..Default::default()
        })],
        ..Default::default()
    };
    doc.blocks.push_back(table(
        (0..50)
            .map(|_| row((0..10).map(|_| plain()).collect()))
            .collect(),
    ));
    doc.blocks.push_back(host(boxed));
    let mut e = tests::test_engine_with_doc(doc);
    let mut mirror = Vec::new();
    apply_patches(&mut mirror, e.build_a11y_delta());

    caret(&mut e, 0, 3);
    let paste = Command::PastePlain {
        text: "one\ntwo\nthree".into(),
    };
    for cmd in [
        Command::SplitParagraph { at: None },
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
        paste,
        Command::Undo,
        Command::Redo,
        Command::Undo,
    ] {
        let what = format!("{cmd:?}");
        apply(&mut e, cmd);
        let delta = e.build_a11y_delta();
        let kinds: Vec<&A11yPatch> = delta
            .iter()
            .filter(|p| !matches!(p, A11yPatch::Shift { .. }))
            .collect();
        assert_eq!(kinds.len() + 1, delta.len(), "{what}: one shift: {delta:?}");
        assert!(
            kinds.iter().all(|p| match p {
                A11yPatch::Update { node, .. } | A11yPatch::Insert { node, .. } =>
                    matches!(node, A11yNode::Paragraph(_)),
                _ => true,
            }),
            "{what}: {delta:?}"
        );
        assert!(wire(&delta) < 1_200, "{what}: {} bytes", wire(&delta));
        apply_patches(&mut mirror, delta);
        assert_eq!(mirror, e.build_a11y_nodes(), "{what}");
    }
}

/// Issue #922 — an edit reads the blocks it changed, not the document.
#[test]
fn an_edit_reads_its_own_blocks() {
    let mut e = long_list(200, bridge::ListKind::Bullet);
    let read = |e: &mut Engine, cmd: Command| {
        apply(e, cmd);
        e.build_a11y_delta();
        e.a11y_cache.as_ref().expect("a mirror").read
    };
    caret(&mut e, 100, 4);
    let letter = Command::InsertText {
        at: None,
        text: "x".into(),
    };
    assert_eq!(read(&mut e, letter), 1);
    assert_eq!(read(&mut e, Command::SplitParagraph { at: None }), 2);
    caret(&mut e, 100, 5);
    let join = Command::DeleteAtCaret {
        forward: true,
        by_word: false,
    };
    assert_eq!(read(&mut e, join), 1);
    assert_eq!(read(&mut e, Command::Undo), 2);
}

/// The region `id` inside `node`.
fn region_in<'a>(node: &'a mut A11yNode, id: &str) -> Option<&'a mut A11yNode> {
    let nodes: Vec<&mut A11yNode> = match node {
        A11yNode::Paragraph(_) | A11yNode::Comment(_) => Vec::new(),
        A11yNode::Table(t) => {
            let cells = t.rows.iter_mut().flat_map(|r| &mut r.cells);
            cells.flat_map(|c| &mut c.nodes).collect()
        }
        A11yNode::Story(s) => s.nodes.iter_mut().collect(),
        A11yNode::TextBox(b) => b.nodes.iter_mut().collect(),
        A11yNode::Note(n) => n.nodes.iter_mut().collect(),
    };
    nodes.into_iter().find_map(|n| {
        if a11y_delta::region_id(n) == Some(id) {
            return Some(n);
        }
        region_in(n, id)
    })
}

/// A mirror that does what the patches say.
pub(super) fn apply_patches(mirror: &mut Vec<A11yNode>, patches: Vec<A11yPatch>) {
    for patch in patches {
        match patch {
            A11yPatch::Replace { tree } => *mirror = tree.nodes,
            A11yPatch::Shift { index, count, by } => {
                for node in &mut mirror[index as usize..][..count as usize] {
                    *node = shifted(node, by.into());
                }
            }
            A11yPatch::Update { index, node } => mirror[index as usize] = node,
            A11yPatch::Rows {
                index,
                from,
                removed,
                rows,
            } => {
                let A11yNode::Table(t) = &mut mirror[index as usize] else {
                    panic!("rows for a node that is no table");
                };
                let (from, by) = (from as usize, rows.len() as i64 - i64::from(removed));
                let behind = from + rows.len();
                t.rows.splice(from..from + removed as usize, rows);
                for cell in t.rows[behind..].iter_mut().flat_map(|r| &mut r.cells) {
                    cell.row = (i64::from(cell.row) + by) as u32;
                }
            }
            A11yPatch::UpdateRegion { index, id, node } => {
                let region = region_in(&mut mirror[index as usize], &id);
                *region.expect("the region is there") = node;
            }
            A11yPatch::Insert { index, node } => mirror.insert(index as usize, node),
            A11yPatch::Remove { index } => drop(mirror.remove(index as usize)),
            A11yPatch::Relabel { index, markers } => {
                for (i, marker) in markers.into_iter().enumerate() {
                    let A11yNode::Paragraph(p) = &mut mirror[index as usize + i] else {
                        panic!("a Relabel addresses paragraphs");
                    };
                    p.list.as_mut().expect("of a list").marker = marker;
                }
            }
        }
    }
}

/// `node` with its block numbers moved, read off what goes over the wire.
fn shifted(node: &A11yNode, by: i64) -> A11yNode {
    use serde_json::Value;
    fn walk(v: &mut Value, by: i64) {
        match v {
            Value::Object(o) => {
                let kind = o.get("kind").and_then(Value::as_str).unwrap_or_default();
                if ["NOTE", "IMAGE"].contains(&kind) {
                    return;
                }
                if let Some(Value::String(id)) = o.get_mut("id")
                    && let Some(end) = id.find(|c: char| !c.is_ascii_digit())
                    && let Ok(block) = id[..end].parse::<i64>()
                {
                    *id = format!("{}{}", block + by, &id[end..]);
                }
                o.values_mut().for_each(|v| walk(v, by));
            }
            Value::Array(a) => a.iter_mut().for_each(|v| walk(v, by)),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(node).unwrap();
    walk(&mut v, by);
    if let Some(block) = v.get("block_index").and_then(Value::as_i64) {
        v["block_index"] = (block + by).into();
    }
    serde_json::from_value(v).unwrap()
}

/// The delta stream reproduces the tree: a mirror that applies every patch
/// of a list-editing session holds exactly the engine's nodes. The session
/// covers Enter, Backspace over a paragraph end, a level change, the list
/// switched off in the middle and on again, and undo / redo of all of it.
#[test]
fn applying_the_deltas_rebuilds_the_tree() {
    let mut e = fixture();
    let mut mirror = Vec::new();
    apply_patches(&mut mirror, e.build_a11y_delta());
    let mut session: Vec<(u32, u32, Command)> = vec![
        (2, 6, Command::SplitParagraph { at: None }),
        /* Delete at an item's end joins the next one; Backspace at an
        item's start takes its bullet first (issue #752, below). */
        (
            2,
            6,
            Command::DeleteAtCaret {
                forward: true,
                by_word: false,
            },
        ),
        (2, 0, Command::SplitParagraph { at: None }),
        (
            4,
            0,
            Command::ChangeListLevel {
                range: Some(range(4, 4)),
                delta: -1,
            },
        ),
        (
            3,
            0,
            Command::ToggleList {
                range: Some(range(3, 5)),
                kind: bridge::ListKind::Off,
            },
        ),
        (
            3,
            0,
            Command::ToggleList {
                range: Some(range(3, 7)),
                kind: bridge::ListKind::Number,
            },
        ),
        (
            4,
            0,
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        ),
    ];
    /* Above and below the table (block 13 by now): it, and the text box
    behind it, name other block indices after each. */
    session.extend([
        (0, 6, Command::SplitParagraph { at: None }),
        (15, 0, Command::SplitParagraph { at: None }),
        (
            1,
            0,
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        ),
    ]);
    let steps = session.len();
    session.extend((0..steps).map(|_| (0, 0, Command::Undo)));
    session.extend((0..steps).map(|_| (0, 0, Command::Redo)));
    let mut relabels = 0;
    for (i, (block, offset, cmd)) in session.into_iter().enumerate() {
        caret(&mut e, block, offset);
        let what = format!("step {i}: {cmd:?}");
        apply(&mut e, cmd);
        let delta = e.build_a11y_delta();
        assert!(!delta.is_empty(), "{what}: no delta");
        relabels += delta
            .iter()
            .filter(|p| matches!(p, A11yPatch::Relabel { .. }))
            .count();
        apply_patches(&mut mirror, delta);
        assert_eq!(mirror, e.build_a11y_nodes(), "{what}");
    }
    assert!(relabels >= 4, "the session renumbers: {relabels}");
}
