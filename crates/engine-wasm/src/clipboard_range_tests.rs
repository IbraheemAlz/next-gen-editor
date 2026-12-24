//! Issue #617 — the three clipboard flavours of ONE selection carry the
//! same text, whatever containers it crosses, and a paste of the HTML one
//! brings it back.
//!
//! `text/plain` has walked every paragraph a selection reaches since #561,
//! but `text/html` and the `.docx` fragment were sliced by two other
//! routines that kept only the START paragraph's tail once the two ends
//! had different parents — and a paste prefers HTML, so Ctrl+X then Ctrl+V
//! of a whole table brought back its first cell. Both rich flavours now
//! come from `DocumentTree::slice_targets`, over the very targets the
//! plain text walks.
//!
//! Issue #810 — Delete over a cell rectangle resolves its cells by GRID
//! column, like the copy.
//!
//! Every test drives real `Command`s. The real-UI twin is
//! `ts/e2e/clipboard-tables.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::HeaderFooterArea;
use engine::{Block, CellProperties, Paragraph, Table, TableCell, TableRow, VMergeRole};

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn cell(blocks: Vec<Block>) -> TableCell {
    TableCell {
        blocks,
        ..Default::default()
    }
}

/// A one-paragraph cell spanning `span` grid columns, with a merge role.
fn merged(text: &str, span: u8, v_merge: VMergeRole) -> TableCell {
    TableCell {
        props: CellProperties {
            grid_span: span,
            v_merge,
            ..Default::default()
        },
        blocks: vec![para(text)],
        ..Default::default()
    }
}

fn table_of(rows: Vec<Vec<TableCell>>) -> Table {
    let cols = rows
        .iter()
        .map(|r| r.iter().map(|c| c.props.grid_span.max(1) as usize).sum())
        .max()
        .unwrap_or(1);
    Table {
        grid: (0..cols).map(|c| 1500 + 100 * c as i32).collect(),
        rows: rows
            .into_iter()
            .map(|cells| TableRow {
                cells,
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    }
}

fn grid(texts: &[&[&str]]) -> Block {
    Block::Table(table_of(
        texts
            .iter()
            .map(|row| row.iter().map(|t| cell(vec![para(t)])).collect())
            .collect(),
    ))
}

fn doc_of(blocks: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks = blocks.into_iter().collect();
    d
}

fn b(idx: u32) -> BridgePathStep {
    BridgePathStep::Block { idx }
}

fn c(row: u32, col: u32) -> BridgePathStep {
    BridgePathStep::Cell { row, col }
}

fn pos(steps: Vec<BridgePathStep>, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset,
    }
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    #[cfg(feature = "fuzz-native")]
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    ok(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: anchor,
                end: caret.clone(),
            },
            caret,
        },
    );
}

fn is_rect(e: &Engine) -> bool {
    matches!(
        e.selection.as_ref().map(|s| &s.kind),
        Some(SelectionKind::TableCells { .. })
    )
}

/// Blocks as text: paragraphs quoted, tables `[cell | cell / cell]`; a
/// merged cell carries its spans (`2x1:` rows x columns), a covered one is
/// left out.
fn shape(blocks: &[Block]) -> String {
    let table = |t: &Table| {
        let spans = t.row_spans();
        let rows: Vec<String> = t
            .rows
            .iter()
            .zip(&spans)
            .map(|(r, spans)| {
                r.cells
                    .iter()
                    .zip(spans)
                    .filter(|(_, s)| **s > 0)
                    .map(|(cl, s)| {
                        let cols = cl.props.grid_span.max(1);
                        let at = if (*s, cols) == (1, 1) {
                            String::new()
                        } else {
                            format!("{s}x{cols}:")
                        };
                        format!("{at}{}", shape(&cl.blocks))
                    })
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .collect();
        format!("[{}]", rows.join(" / "))
    };
    blocks
        .iter()
        .map(|blk| match blk {
            Block::Paragraph(p) => format!("{:?}", p.text),
            Block::Table(t) => table(t),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn body_blocks(e: &Engine) -> Vec<Block> {
    e.undo.current().blocks.iter().cloned().collect()
}

fn body(e: &Engine) -> String {
    shape(&body_blocks(e))
}

/// Every word under `blocks`, document order, cells a vertical merge
/// covers left out (their content is not shown).
fn words(blocks: &[Block], out: &mut Vec<String>) {
    for blk in blocks {
        match blk {
            Block::Paragraph(p) => {
                let text = p.text.replace('\u{FFFC}', "");
                out.extend(text.split_whitespace().map(String::from));
            }
            Block::Table(t) => {
                for cl in t.rows.iter().flat_map(|r| &r.cells) {
                    if cl.props.v_merge != VMergeRole::Continue {
                        words(&cl.blocks, out);
                    }
                }
            }
        }
    }
}

struct Copied {
    plain: String,
    html: String,
    docx: Vec<u8>,
}

impl Copied {
    fn html_blocks(&self) -> Vec<Block> {
        engine::html::from_html_blocks(&self.html)
    }

    fn docx_doc(&self) -> DocumentTree {
        format_docx::read_docx(&self.docx)
            .expect("the fragment reads back")
            .document
    }
}

/// Copy the selection; the three flavours agree on the covered text.
fn copy(e: &mut Engine) -> Copied {
    let Event::ClipboardPayload {
        plain,
        html,
        docx_fragment,
        ..
    } = ok(e, Command::GetSelectionAsClipboard { include_docx: None })
    else {
        panic!("expected ClipboardPayload");
    };
    let out = Copied {
        plain,
        html,
        docx: docx_fragment,
    };
    /* `plain` keeps a note's self-mark sentinel (only pictures are left
    out of it, #579); the rich flavours write none. */
    let plain_text = out.plain.replace('\u{FFFC}', "");
    let of_plain: Vec<String> = plain_text.split_whitespace().map(String::from).collect();
    let mut of_html = Vec::new();
    words(&out.html_blocks(), &mut of_html);
    assert_eq!(of_html, of_plain, "text/html and text/plain: {}", out.html);
    let mut of_docx = Vec::new();
    let docx: Vec<Block> = out.docx_doc().blocks.iter().cloned().collect();
    words(&docx, &mut of_docx);
    assert_eq!(of_docx, of_plain, "the .docx fragment and text/plain");
    out
}

/// The Backspace the shell sends for the delete half of a cut.
fn cut(e: &mut Engine) -> Copied {
    let copied = copy(e);
    ok(
        e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    copied
}

fn paste(e: &mut Engine, copied: &Copied) {
    ok(
        e,
        Command::PasteHtml {
            html: copied.html.clone(),
            media: Vec::new(),
        },
    );
}

fn press_delete(e: &mut Engine) {
    ok(
        e,
        Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        },
    );
}

/// `Before`, a 3 x 3 table, `After`.
fn plain_doc() -> DocumentTree {
    doc_of(vec![
        para("Before"),
        grid(&[
            &["a1", "b1", "c1"],
            &["a2", "b2", "c2"],
            &["a3", "b3", "c3"],
        ]),
        para("After"),
    ])
}

/// `Before`, a 4-row, 3-column table with merges, `After`:
///
/// ```text
/// | a1  | b1 (2 columns)  |
/// | a2  | b2     | c2     |
/// | (a2)| b3     | c3     |
/// | a4 (2 columns)| c4    |
/// ```
fn merged_doc() -> DocumentTree {
    use VMergeRole::{Continue, None as Plain, Restart};
    doc_of(vec![
        para("Before"),
        Block::Table(table_of(vec![
            vec![merged("a1", 1, Plain), merged("b1", 2, Plain)],
            vec![
                merged("a2", 1, Restart),
                merged("b2", 1, Plain),
                merged("c2", 1, Plain),
            ],
            vec![
                merged("", 1, Continue),
                merged("b3", 1, Plain),
                merged("c3", 1, Plain),
            ],
            vec![merged("a4", 2, Plain), merged("c4", 1, Plain)],
        ])),
        para("After"),
    ])
}

const MERGED: &str =
    r#"["a1" | 1x2:"b1" / 2x1:"a2" | "b2" | "c2" / "b3" | "c3" / 1x2:"a4" | "c4"]"#;

/// The #551 document: a cell that starts with a nested table, one that
/// ends with one, one that holds only one.
fn nested_doc() -> DocumentTree {
    doc_of(vec![
        para("intro"),
        Block::Table(table_of(vec![
            vec![
                cell(vec![para("A")]),
                cell(vec![grid(&[&["N1", "N2"], &["N3", "N4"]]), para("after")]),
            ],
            vec![
                cell(vec![para("before"), grid(&[&["M1", "M2"], &["M3", "M4"]])]),
                cell(vec![grid(&[&["O1", "O2"], &["O3", "O4"]])]),
            ],
        ])),
        para("outro"),
    ])
}

/// Body text into a table, a table into body text, and across the whole
/// table: the table part is the whole rows the selection snapped to
/// (#615), as a table.
#[test]
fn a_selection_between_body_text_and_a_table_copies_both_parts() {
    let mut e = engine_with(plain_doc());
    select(
        &mut e,
        pos(vec![b(0)], 3),
        pos(vec![b(1), c(1, 1), b(0)], 1),
    );
    let got = copy(&mut e);
    assert_eq!(got.plain, "ore\na1\tb1\tc1\na2\tb2\tc2");
    assert_eq!(
        shape(&got.html_blocks()),
        r#""ore", ["a1" | "b1" | "c1" / "a2" | "b2" | "c2"]"#
    );
    assert_eq!(
        shape(&got.docx_doc().blocks.iter().cloned().collect::<Vec<_>>()),
        r#""ore", ["a1" | "b1" | "c1" / "a2" | "b2" | "c2"], """#,
        "a body never ends in a table"
    );

    select(
        &mut e,
        pos(vec![b(1), c(1, 1), b(0)], 1),
        pos(vec![b(2)], 2),
    );
    assert_eq!(
        shape(&copy(&mut e).html_blocks()),
        r#"["a2" | "b2" | "c2" / "a3" | "b3" | "c3"], "Af""#
    );

    select(&mut e, pos(vec![b(0)], 0), pos(vec![b(2)], 5));
    assert_eq!(
        shape(&copy(&mut e).html_blocks()),
        r#""Before", ["a1" | "b1" | "c1" / "a2" | "b2" | "c2" / "a3" | "b3" | "c3"], "After""#
    );
}

/// Whole rows keep every grid column: a row whose first cell continues a
/// merge from above keeps that (now empty) cell, one that starts a merge
/// the selection cuts short is one row tall.
#[test]
fn rows_cut_out_of_a_merge_keep_their_columns() {
    let mut e = engine_with(merged_doc());
    select(
        &mut e,
        pos(vec![b(1), c(2, 1), b(0)], 0),
        pos(vec![b(2)], 5),
    );
    assert_eq!(
        shape(&copy(&mut e).html_blocks()),
        r#"["" | "b3" | "c3" / 1x2:"a4" | "c4"], "After""#
    );
    select(
        &mut e,
        pos(vec![b(0)], 0),
        pos(vec![b(1), c(1, 1), b(0)], 0),
    );
    assert_eq!(
        shape(&copy(&mut e).html_blocks()),
        r#""Before", ["a1" | 1x2:"b1" / "a2" | "b2" | "c2"]"#
    );
}

/// The #551 cell spans: Tab selects a cell's whole content, a nested
/// table at its start, at its end, or alone; the copy is that content.
#[test]
fn a_tab_selected_cell_copies_its_nested_table() {
    let mut e = engine_with(nested_doc());
    let at = pos(vec![b(1), c(0, 0), b(0)], 1);
    select(&mut e, at.clone(), at);
    for want in [
        r#"["N1" | "N2" / "N3" | "N4"], "after""#,
        r#""before", ["M1" | "M2" / "M3" | "M4"]"#,
        r#"["O1" | "O2" / "O3" | "O4"]"#,
    ] {
        ok(
            &mut e,
            Command::MoveCaret {
                direction: MoveDirection::NextCell,
                extend: false,
            },
        );
        assert_eq!(shape(&copy(&mut e).html_blocks()), want);
    }
}

/// Between nesting levels: from the outer table's first cell into the
/// nested table of its last one. The outer table comes along with the
/// nested one's whole rows inside; a cell the range does not reach is
/// empty, so the columns stay.
#[test]
fn a_selection_into_a_nested_table_copies_both_levels() {
    let mut e = engine_with(nested_doc());
    select(
        &mut e,
        pos(vec![b(1), c(0, 0), b(0)], 0),
        pos(vec![b(1), c(1, 1), b(0), c(0, 1), b(0)], 2),
    );
    assert!(!is_rect(&e), "the ends sit in different tables");
    let got = copy(&mut e);
    assert_eq!(
        shape(&got.html_blocks()),
        concat!(
            r#"["A" | ["N1" | "N2" / "N3" | "N4"], "after" / "#,
            /* The nested table was all of its cell the selection covered:
            a paragraph closes the cell, as every cell. */
            r#""before", ["M1" | "M2" / "M3" | "M4"], "" | ["O1" | "O2"], ""]"#
        )
    );
    select(
        &mut e,
        pos(vec![b(1), c(0, 1), b(0), c(1, 0), b(0)], 1),
        pos(vec![b(1), c(1, 0), b(0)], 6),
    );
    assert_eq!(
        shape(&copy(&mut e).html_blocks()),
        r#"["" | ["3" | "N4"], "after" / "before" | ""]"#,
        "clipped like the plain text"
    );
}

/// A cell rectangle is a table of its rows by its columns, whichever
/// corner the drag started from; merged cells count once.
#[test]
fn a_cell_rectangle_copies_as_its_rows_and_columns() {
    let mut e = engine_with(plain_doc());
    for (from, to) in [((0, 1), (1, 2)), ((1, 1), (0, 2)), ((1, 2), (0, 1))] {
        select(
            &mut e,
            pos(vec![b(1), c(from.0, from.1), b(0)], 0),
            pos(vec![b(1), c(to.0, to.1), b(0)], 1),
        );
        assert!(is_rect(&e));
        let got = copy(&mut e);
        assert_eq!(got.plain, "b1\tc1\nb2\tc2");
        let blocks = got.html_blocks();
        assert_eq!(shape(&blocks), r#"["b1" | "c1" / "b2" | "c2"]"#);
        let Block::Table(t) = &blocks[0] else {
            panic!("a table");
        };
        assert_eq!(t.grid, vec![1600, 1700], "its own columns' widths");
    }

    let mut e = engine_with(merged_doc());
    /* Grid columns 1-2 of rows 0-1: the two-column `b1` counts once. */
    select(
        &mut e,
        pos(vec![b(1), c(0, 1), b(0)], 0),
        pos(vec![b(1), c(1, 2), b(0)], 1),
    );
    assert_eq!(
        shape(&copy(&mut e).html_blocks()),
        r#"[1x2:"b1" / "b2" | "c2"]"#
    );
    /* The two-row `a2` beside one of its rows takes the other row too. */
    select(
        &mut e,
        pos(vec![b(1), c(1, 0), b(0)], 0),
        pos(vec![b(1), c(1, 1), b(0)], 1),
    );
    assert_eq!(
        shape(&copy(&mut e).html_blocks()),
        r#"[2x1:"a2" | "b2" / "b3"]"#
    );
}

/// The user's case: Ctrl+X over a whole table, then Ctrl+V. The table
/// comes back where it was — every cell and merge, and no empty paragraph
/// in front of it — and each step undoes on its own.
#[test]
fn a_whole_table_cut_and_pasted_back_is_the_table() {
    for (doc, last, table) in [
        (
            plain_doc(),
            c(2, 2),
            r#"["a1" | "b1" | "c1" / "a2" | "b2" | "c2" / "a3" | "b3" | "c3"]"#,
        ),
        (merged_doc(), c(3, 1), MERGED),
    ] {
        let whole = format!(r#""Before", {table}, "After""#);
        let mut e = engine_with(doc);
        assert_eq!(body(&e), whole);
        select(
            &mut e,
            pos(vec![b(1), c(0, 0), b(0)], 0),
            pos(vec![b(1), last, b(0)], 2),
        );
        let got = cut(&mut e);
        assert_eq!(shape(&got.html_blocks()), table);
        assert_eq!(body(&e), r#""Before", "After""#);
        paste(&mut e, &got);
        assert_eq!(body(&e), whole);
        let caret = e.selection.clone().expect("a caret").caret;
        assert_eq!(caret, pos(vec![b(2)], 0), "behind the table");
        ok(&mut e, Command::Undo);
        assert_eq!(body(&e), r#""Before", "After""#);
        ok(&mut e, Command::Undo);
        assert_eq!(body(&e), whole);
    }
}

/// In review mode the pasted-back table is an inserted one: rejecting
/// everything leaves the document as it was before the paste.
#[test]
fn a_table_pasted_in_review_mode_is_an_insertion() {
    let mut e = engine_with(merged_doc());
    select(
        &mut e,
        pos(vec![b(1), c(0, 0), b(0)], 0),
        pos(vec![b(1), c(3, 1), b(0)], 2),
    );
    let got = cut(&mut e);
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    paste(&mut e, &got);
    assert_eq!(body(&e), format!(r#""Before", {MERGED}, "After""#));
    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(body(&e), r#""Before", "After""#);
}

/// Body text and part of a table, cut and pasted back: every cell is there.
#[test]
fn body_text_and_rows_cut_and_pasted_back_lose_nothing() {
    let mut e = engine_with(plain_doc());
    select(
        &mut e,
        pos(vec![b(0)], 3),
        pos(vec![b(1), c(1, 0), b(0)], 1),
    );
    let got = cut(&mut e);
    assert_eq!(body(&e), r#""Bef", ["a3" | "b3" | "c3"], "After""#);
    paste(&mut e, &got);
    assert_eq!(
        body(&e),
        concat!(
            r#""Before", ["a1" | "b1" | "c1" / "a2" | "b2" | "c2"], "", "#,
            r#"["a3" | "b3" | "c3"], "After""#
        )
    );
}

/// A rectangle pastes as a table of its size between paragraphs and inside
/// one (split around it); in a table its cells overwrite those they land on
/// (issue #833).
#[test]
fn a_rectangle_pastes_as_a_table_of_its_size() {
    let rect = r#"["b1" | "c1" / "b2" | "c2"]"#;
    let mut e = engine_with(plain_doc());
    select(
        &mut e,
        pos(vec![b(1), c(0, 1), b(0)], 0),
        pos(vec![b(1), c(1, 2), b(0)], 2),
    );
    let got = copy(&mut e);
    let table = r#"["a1" | "b1" | "c1" / "a2" | "b2" | "c2" / "a3" | "b3" | "c3"]"#;
    let put = |e: &mut Engine, at: BridgeLogicalPos| {
        select(e, at.clone(), at);
        paste(e, &got);
        let now = body(e);
        ok(e, Command::Undo);
        assert_eq!(body(e), format!(r#""Before", {table}, "After""#));
        now
    };
    assert_eq!(
        put(&mut e, pos(vec![b(0)], 0)),
        format!(r#"{rect}, "Before", {table}, "After""#)
    );
    assert_eq!(
        put(&mut e, pos(vec![b(0)], 3)),
        format!(r#""Bef", {rect}, "ore", {table}, "After""#)
    );
    assert_eq!(
        put(&mut e, pos(vec![b(2)], 0)),
        format!(r#""Before", {table}, "", {rect}, "After""#),
        "two tables never become adjacent"
    );
    assert_eq!(
        put(&mut e, pos(vec![b(1), c(1, 1), b(0)], 2)),
        r#""Before", ["a1" | "b1" | "c1" / "a2" | "b1" | "c1" / "a3" | "b2" | "c2"], "After""#
    );
}

/// Lists, headings and pictures inside the copied cells stay what they
/// are, in both rich flavours.
#[test]
fn cells_keep_their_lists_headings_and_pictures() {
    let mut e = engine_with(plain_doc());
    let in_cell = |row, col, offset| pos(vec![b(1), c(row, col), b(0)], offset);
    let whole = |row, col| BridgeLogicalRange {
        start: in_cell(row, col, 0),
        end: in_cell(row, col, 2),
    };
    ok(
        &mut e,
        Command::ToggleList {
            range: Some(whole(0, 1)),
            kind: bridge::ListKind::Bullet,
        },
    );
    ok(
        &mut e,
        Command::ApplyStyle {
            range: Some(whole(1, 1)),
            style_id: Some("Heading1".into()),
        },
    );
    let png = b"\x89PNG\r\n\x1a\nxxxx".to_vec();
    ok(
        &mut e,
        Command::InsertImage {
            at: Some(in_cell(1, 2, 2)),
            image: bridge::ImageBlob {
                bytes: png.clone(),
                mime: "image/png".into(),
                width: 16,
                height: 16,
            },
            fit: bridge::ImageFit::Original,
            more: Vec::new(),
            pasted: false,
        },
    );
    select(&mut e, in_cell(0, 1, 0), in_cell(1, 2, 2));
    assert!(is_rect(&e));
    let got = copy(&mut e);

    let check = |doc: &DocumentTree, what: &str| {
        let Some(Block::Table(t)) = doc.blocks.iter().find(|b| b.as_table().is_some()) else {
            panic!("{what}: a table");
        };
        let p = |r: usize, c: usize| {
            t.rows[r].cells[c].blocks[0]
                .as_paragraph()
                .cloned()
                .expect("a paragraph")
        };
        let item = p(0, 0)
            .list_item
            .unwrap_or_else(|| panic!("{what}: a list item"));
        assert!(
            matches!(
                doc.numbering.level_for(item.num_id, 0).map(|l| &l.num_fmt),
                Some(engine::numbering::NumFmt::Bullet)
            ),
            "{what}: a bullet list the target defines"
        );
        assert_eq!(p(0, 1).list_item, None, "{what}");
        assert_eq!(p(1, 0).style_id.as_deref(), Some("Heading1"), "{what}");
        let pic = p(1, 1);
        assert_eq!(pic.text, "c2\u{FFFC}", "{what}");
        let engine::InlineKind::Image {
            media_key, rel_id, ..
        } = &pic.inline_objects[0].kind
        else {
            panic!("{what}: a picture");
        };
        let key = media_key.as_deref().unwrap_or(rel_id);
        assert_eq!(
            doc.media.get(key).map(|m| m.data.as_slice()),
            Some(&png[..]),
            "{what}: the picture's bytes"
        );
    };
    check(&got.docx_doc(), "the .docx fragment");
    let mut other = engine_with(DocumentTree::from_text(""));
    paste(&mut other, &got);
    check(other.undo.current(), "a paste into another document");
}

/// A copy issued from a header (a table there), a note and a text box.
#[test]
fn stories_are_sources_too() {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    ok(
        &mut e,
        Command::InsertTable {
            at: BridgeBlockPath::top(0),
            rows: 2,
            cols: 2,
        },
    );
    for (r, col, text) in [(0, 0, "h1"), (0, 1, "h2"), (1, 0, "h3"), (1, 1, "h4")] {
        let at = pos(vec![b(0), c(r, col), b(0)], 0);
        select(&mut e, at.clone(), at);
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: text.into(),
            },
        );
    }
    select(
        &mut e,
        pos(vec![b(0), c(0, 0), b(0)], 0),
        pos(vec![b(0), c(1, 1), b(0)], 2),
    );
    assert_eq!(
        shape(&copy(&mut e).html_blocks()),
        r#"["h1" | "h2" / "h3" | "h4"]"#
    );
    ok(&mut e, Command::SelectAll);
    assert_eq!(copy(&mut e).plain.trim_end(), "h1\th2\nh3\th4");

    for insert in [
        Command::InsertFootnote {
            at: Some(pos(vec![b(0)], 4)),
        },
        Command::InsertTextBox {
            at: Some(pos(vec![b(0)], 4)),
            width_emu: 1_800_000,
            height_emu: 900_000,
        },
    ] {
        let mut e = engine_with(DocumentTree::from_text("body text"));
        ok(&mut e, insert);
        assert!(e.story_active());
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: "one".into(),
            },
        );
        ok(&mut e, Command::SplitParagraph { at: None });
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: "two".into(),
            },
        );
        ok(&mut e, Command::SelectAll);
        assert_eq!(
            copy(&mut e).plain.replace('\u{FFFC}', "").trim(),
            "one\ntwo"
        );
    }
}

/// Issue #810 — Delete over a rectangle beside merged cells clears exactly
/// the selected cells: grid columns, not cell indices.
#[test]
fn delete_over_a_rectangle_beside_merged_cells_clears_only_it() {
    let doc = || {
        use VMergeRole::None as Plain;
        doc_of(vec![
            para("Before"),
            Block::Table(table_of(vec![
                vec![merged("ab", 2, Plain), merged("c", 1, Plain)],
                vec![
                    merged("d", 1, Plain),
                    merged("e", 1, Plain),
                    merged("f", 1, Plain),
                ],
            ])),
            para("After"),
        ])
    };
    for (from, to, plain, want) in [
        (
            c(0, 1),
            c(1, 2),
            "c\nf",
            r#""Before", [1x2:"ab" | "" / "d" | "e" | ""], "After""#,
        ),
        (
            c(0, 0),
            c(1, 1),
            "ab\nd\te",
            r#""Before", [1x2:"" | "c" / "" | "" | "f"], "After""#,
        ),
    ] {
        let mut e = engine_with(doc());
        let original = body(&e);
        select(
            &mut e,
            pos(vec![b(1), from, b(0)], 0),
            pos(vec![b(1), to, b(0)], 1),
        );
        assert!(is_rect(&e));
        assert_eq!(copy(&mut e).plain, plain);
        press_delete(&mut e);
        assert_eq!(body(&e), want);
        ok(&mut e, Command::Undo);
        assert_eq!(body(&e), original);
    }
}

/// A styled Word table (a banded style; "Table Grid", whose lines come
/// from the style alone) cut and pasted back in its document paints as it
/// did — style, look, no direct formatting it never had — and still does
/// after a save and reopen.
#[test]
fn a_styled_word_table_cut_and_pasted_back_keeps_its_style() {
    use format_docx::test_fixtures::{banded_table_style_docx, table_grid_docx};
    let table = |doc: &DocumentTree| -> Table {
        match doc.blocks.get(1) {
            Some(Block::Table(t)) => t.clone(),
            other => panic!("block 1 is the table: {other:?}"),
        }
    };
    for bytes in [banded_table_style_docx(), table_grid_docx()] {
        let doc = format_docx::read_docx(&bytes).expect("read").document;
        let was = table(&doc);
        let painted = doc.table_format(&was);
        let (rows, cols) = (was.rows.len() as u32, was.rows[0].cells.len() as u32);
        let mut e = engine_with(doc);
        select(
            &mut e,
            pos(vec![b(1), c(0, 0), b(0)], 0),
            pos(vec![b(1), c(rows - 1, cols - 1), b(0)], 1),
        );
        let got = cut(&mut e);
        assert_eq!(e.undo.current().blocks.len(), 2, "the table is gone");
        paste(&mut e, &got);

        let Event::DocumentSaved { bytes, .. } = ok(
            &mut e,
            Command::SaveDocument {
                format: bridge::DocFormat::Docx,
            },
        ) else {
            panic!("expected DocumentSaved");
        };
        let reopened = format_docx::read_docx(&bytes).expect("reopen").document;
        for (doc, when) in [(e.undo.current(), "pasted"), (&reopened, "reopened")] {
            let now = table(doc);
            assert_eq!(now.props.table_style_id, was.props.table_style_id, "{when}");
            assert_eq!(now.props.look, was.props.look, "{when}");
            assert_eq!(now.props.width, was.props.width, "{when}");
            assert_eq!(now.grid, was.grid, "{when}");
            assert_eq!(doc.table_format(&now), painted, "{when}: it paints alike");
            for cl in now.rows.iter().flat_map(|r| &r.cells) {
                assert_eq!(
                    cl.props.borders, None,
                    "{when}: nothing inherited is baked in"
                );
                assert_eq!(cl.props.shading, None, "{when}");
            }
        }
    }
}
