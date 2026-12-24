//! Issue #920 — text becomes a table and a table becomes text.

use crate::tracked::mark_change;
use crate::*;

const TAB: TextSeparator = TextSeparator::Tab;
const COMMA: TextSeparator = TextSeparator::Comma;
const PARAGRAPH: TextSeparator = TextSeparator::Paragraph;

fn line(text: &str) -> Paragraph {
    let doc = DocumentTree::from_text(text);
    doc.blocks[0].as_paragraph().expect("a paragraph").clone()
}

fn body(lines: &[&str]) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = lines.iter().map(|t| Block::Paragraph(line(t))).collect();
    doc
}

fn run(from: u32, to: u32) -> ParagraphRun {
    ParagraphRun {
        container: Vec::new(),
        from,
        to,
        accepted: false,
    }
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn in_cell(table: u32, row: u32, col: u32, block: u32, offset: u32) -> LogicalPos {
    let steps = vec![
        PathStep::Block(table),
        PathStep::Cell { row, col },
        PathStep::Block(block),
    ];
    LogicalPos::new(BlockPath { steps }, offset)
}

/// Blocks as text: a table as its rows in brackets, `;` between two
/// paragraphs of a cell.
fn shown<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<String> {
    let block = |b: &Block| match b {
        Block::Paragraph(p) => p.text.clone(),
        Block::Table(t) => {
            let cell = |c: &TableCell| shown(&c.blocks).join(";");
            let row = |r: &TableRow| r.cells.iter().map(cell).collect::<Vec<_>>().join("|");
            let rows: Vec<String> = t.rows.iter().map(row).collect();
            format!("[{}]", rows.join(" / "))
        }
    };
    blocks.into_iter().map(block).collect()
}

fn table(doc: &DocumentTree, block: u32) -> &Table {
    doc.table_at_path(&BlockPath::top(block)).expect("a table")
}

fn to_table(doc: &DocumentTree, run: &ParagraphRun, by: TextSeparator, cols: u32) -> Converted {
    let out = doc.text_to_table(run, by, cols, false).expect("converted");
    assert_eq!(out.doc.table_shape_defects(), 0);
    out
}

fn to_text(doc: &DocumentTree, block: u32, rows: (u32, u32), by: TextSeparator) -> Converted {
    let path = BlockPath::top(block);
    let out = doc.table_to_text(&path, rows, by).expect("converted");
    assert_eq!(out.doc.table_shape_defects(), 0);
    out
}

fn commented(doc: DocumentTree, start: LogicalPos, end: LogicalPos) -> DocumentTree {
    let (doc, _) = doc.insert_comment(start, end, "c".into(), "A".into(), "d".into());
    doc
}

fn comment(doc: &DocumentTree) -> (LogicalPos, LogicalPos) {
    let c = &doc.comment_ranges[0];
    (c.start.clone(), c.end.clone())
}

#[test]
fn lines_become_rows_and_their_fields_cells() {
    let doc = body(&["x", "a\tb\tc", "d\te", "", "y"]);
    let out = to_table(&doc, &run(1, 3), TAB, 3);
    assert_eq!(shown(&out.doc.blocks), ["x", "[a|b|c / d|e| / ||]", "y"]);
    assert_eq!(out.start, in_cell(1, 0, 0, 0, 0));
    assert_eq!(out.end, in_cell(1, 2, 2, 0, 0));

    /* It is the table Insert Table makes. */
    let inserted = body(&["x", "y"]).insert_table(BlockPath::top(1), 3, 3);
    let (made, wanted) = (table(&out.doc, 1), table(&inserted, 1));
    assert_eq!(made.grid, wanted.grid);
    assert_eq!(made.props, wanted.props);
    for (cell, like) in made.rows[1].cells.iter().zip(&wanted.rows[1].cells) {
        assert_eq!(cell.props, like.props);
    }
    assert!(
        out.doc
            .table_style_for(builtin_table_styles::TABLE_GRID)
            .is_some()
    );
}

#[test]
fn more_fields_than_columns_go_on_below_and_paragraphs_fill_the_columns() {
    let doc = body(&["1,2,3,4,5", "6", "end"]);
    let out = to_table(&doc, &run(0, 1), COMMA, 2);
    assert_eq!(shown(&out.doc.blocks), ["[1|2 / 3|4 / 5| / 6|]", "end"]);
    let doc = body(&["a,b", "c", "d", "end"]);
    let out = to_table(&doc, &run(0, 2), PARAGRAPH, 2);
    assert_eq!(shown(&out.doc.blocks), ["[a,b|c / d|]", "end"]);
    let other = TextSeparator::Other('؛');
    let out = to_table(&body(&["ا؛ب؛", "end"]), &run(0, 0), other, 3);
    assert_eq!(shown(&out.doc.blocks), ["[ا|ب|]", "end"]);
}

#[test]
fn a_paragraph_stays_behind_the_table() {
    let doc = body(&["a\tb"]);
    let out = to_table(&doc, &run(0, 0), TAB, 2);
    assert_eq!(shown(&out.doc.blocks), ["[a|b]", ""]);
    let doc = body(&["a\tb", "z"]).insert_table(BlockPath::top(1), 1, 1);
    let out = to_table(&doc, &run(0, 0), TAB, 2);
    assert_eq!(shown(&out.doc.blocks), ["[a|b]", "", "[]", "z"]);

    /* The text of a cell: a table in it, as wide as the cell. */
    let mut doc = body(&["z"]).insert_table(BlockPath::top(0), 1, 2);
    doc = doc.insert_text(in_cell(0, 0, 1, 0, 0), "a\tb");
    let inner = ParagraphRun {
        container: vec![PathStep::Block(0), PathStep::Cell { row: 0, col: 1 }],
        from: 0,
        to: 0,
        accepted: false,
    };
    let out = to_table(&doc, &inner, TAB, 2);
    assert_eq!(shown(&out.doc.blocks), ["[|[a|b];]", "z"]);
    let outer = table(&out.doc, 0);
    let nested = outer.rows[0].cells[1].blocks[0].as_table().expect("nested");
    assert!(nested.grid.iter().sum::<i32>() <= outer.grid[1]);
    assert!(outer.dirty && outer.source_xml.is_none());
}

#[test]
fn formatting_links_objects_and_marks_stay_with_their_text() {
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let mut p = line("one,two \u{FFFC},,four");
    p.spans = vec![StyleRun {
        start: 4,
        end: 12,
        style: bold.clone(),
    }];
    p.hyperlinks = vec![Hyperlink {
        start: 0,
        end: 7,
        target: "https://example.org/".into(),
        attrs: Vec::new(),
        in_drawing: false,
    }];
    p.inline_objects = vec![InlineObject {
        at: 8,
        kind: InlineKind::FootnoteRef {
            id: 1,
            custom_mark_follows: false,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }];
    p.props.alignment = Some(Alignment::Center);
    let mut doc = body(&["", "end"]);
    doc.blocks.set(0, Block::Paragraph(p.clone()));
    let out = to_table(&doc, &run(0, 0), COMMA, 4);
    let cell = |col: usize| {
        let cell = &table(&out.doc, 0).rows[0].cells[col];
        cell.blocks[0].as_paragraph().expect("a paragraph")
    };
    let texts: Vec<&str> = (0..4).map(|c| cell(c).text.as_str()).collect();
    assert_eq!(texts, ["one", "two \u{FFFC}", "", "four"]);
    assert_eq!(cell(0).hyperlinks.len(), 1);
    assert_eq!(
        (cell(1).hyperlinks[0].start, cell(1).hyperlinks[0].end),
        (0, 3)
    );
    assert_eq!((cell(1).spans[0].start, cell(1).spans[0].end), (0, 7));
    assert_eq!(cell(1).inline_objects[0].at, 4);
    /* What is typed there looks as if typed behind the bold comma. */
    assert_eq!(cell(2).mark_style.as_deref(), Some(&bold));
    assert!((0..4).all(|c| cell(c).props.alignment == Some(Alignment::Center)));

    let back = to_text(&out.doc, 0, (0, 0), COMMA);
    let line = back.doc.blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(line.text, p.text);
    assert_eq!(line.inline_objects[0].at, 8);
    assert_eq!(line.props.alignment, Some(Alignment::Center));
    let style = |at: u32| line.style_at(at).bold;
    /* The comma behind the note mark is set like the text in front of the mark
    (issue #1238), as it was. */
    assert_eq!(
        [style(0), style(3), style(4), style(8), style(11), style(13)],
        [None, None, Some(true), Some(true), Some(true), None]
    );
}

#[test]
fn a_separator_in_a_field_or_a_tracked_deletion_is_text() {
    let mut p = line("a,b,c,d");
    p.fields = vec![Field {
        start: 2,
        end: 5,
        instruction: "AUTHOR".into(),
        span: None,
        source: None,
    }];
    let mut doc = body(&["", "end"]);
    doc.blocks.set(0, Block::Paragraph(p));
    let out = to_table(&doc, &run(0, 0), COMMA, 3);
    assert_eq!(shown(&out.doc.blocks)[0], "[a|b,c|d]");
    let cell = &table(&out.doc, 0).rows[0].cells[1].blocks[0];
    let fields = &cell.as_paragraph().expect("a paragraph").fields;
    assert_eq!((fields[0].start, fields[0].end), (0, 3));

    let mut p = line("a,b,c");
    p.revisions = vec![Revision {
        start: 1,
        end: 2,
        ..mark_change(RevisionKind::Delete, "A", "d")
    }];
    doc.blocks.set(0, Block::Paragraph(p));
    let out = to_table(&doc, &run(0, 0), COMMA, 3);
    assert_eq!(shown(&out.doc.blocks)[0], "[a,b|c|]");
}

#[test]
fn comments_and_bookmarks_follow_their_text() {
    let doc = body(&["x", "ab\tcd", "ef\tgh", "y"]);
    let two_cells = commented(doc.clone(), at(1, 1), at(2, 4));
    let out = to_table(&two_cells, &run(1, 2), TAB, 2);
    let there = (in_cell(1, 0, 0, 0, 1), in_cell(1, 1, 1, 0, 1));
    assert_eq!(comment(&out.doc), there);
    let back = to_text(&out.doc, 1, (0, 1), TAB);
    assert_eq!(comment(&back.doc), (at(1, 1), at(2, 4)));

    /* From in front of it to behind it, and one over the separator alone. */
    let around = commented(doc.clone(), at(0, 0), at(3, 1));
    let out = to_table(&around, &run(1, 2), TAB, 2);
    assert_eq!(comment(&out.doc), (at(0, 0), at(2, 1)));
    let back = to_text(&out.doc, 1, (0, 1), TAB);
    assert_eq!(comment(&back.doc), (at(0, 0), at(3, 1)));
    let between = commented(doc.clone(), at(1, 2), at(1, 3));
    let out = to_table(&between, &run(1, 2), TAB, 2);
    let there = (in_cell(1, 0, 0, 0, 2), in_cell(1, 0, 1, 0, 0));
    assert_eq!(comment(&out.doc), there);

    let named = doc.with_bookmark(&StoryRef::body(), "mark", &at(1, 3), &at(2, 1));
    let named = named.expect("a bookmark");
    let out = to_table(&named, &run(1, 2), TAB, 2);
    let mark = &out.doc.bookmarks()[0];
    let there = (in_cell(1, 0, 1, 0, 0), in_cell(1, 1, 0, 0, 1));
    assert_eq!((mark.start.clone(), mark.end.clone()), there);
    let back = to_text(&out.doc, 1, (0, 1), TAB);
    let mark = &back.doc.bookmarks()[0];
    assert_eq!((&mark.start, &mark.end), (&at(1, 3), &at(2, 1)));
}

#[test]
fn a_table_becomes_lines_and_a_table_inside_it_stays_one() {
    let mut doc = body(&["x", "y"]).insert_table(BlockPath::top(1), 2, 2);
    doc = doc.insert_text(in_cell(1, 0, 0, 0, 0), "a1a2");
    doc = doc.split_paragraph(in_cell(1, 0, 0, 0, 2));
    doc = doc.insert_text(in_cell(1, 0, 1, 0, 0), "b1b2");
    doc = doc.split_paragraph(in_cell(1, 0, 1, 0, 2));
    doc = doc.insert_text(in_cell(1, 1, 0, 0, 0), "c");
    doc = doc.insert_table(in_cell(1, 1, 1, 0, 0).path, 1, 1);
    doc = doc.insert_text(in_cell(1, 1, 1, 1, 0), "d");
    assert_eq!(shown(&doc.blocks)[1], "[a1;a2|b1;b2 / c|[];d]");

    let out = to_text(&doc, 1, (0, 1), TAB);
    assert_eq!(
        shown(&out.doc.blocks),
        ["x", "a1", "a2\tb1", "b2", "c\t", "[]", "d", "y"]
    );
    assert_eq!((out.start, out.end), (at(1, 0), at(6, 1)));
    let out = to_text(&doc, 1, (0, 1), PARAGRAPH);
    assert_eq!(
        shown(&out.doc.blocks),
        ["x", "a1", "a2", "b1", "b2", "c", "[]", "d", "y"]
    );
    /* In the nested one, and a comment in it as it comes out of its cell. */
    let deep = {
        let mut p = in_cell(1, 1, 1, 0, 0);
        let steps = [PathStep::Cell { row: 0, col: 0 }, PathStep::Block(0)];
        p.path.steps.extend(steps);
        p
    };
    let doc = commented(doc, deep.clone(), in_cell(1, 1, 1, 1, 1));
    let out = to_text(&doc, 1, (0, 1), TAB);
    assert_eq!(comment(&out.doc), (in_cell(5, 0, 0, 0, 0), at(6, 1)));
    let nested = BlockPath {
        steps: deep.path.steps[..3].to_vec(),
    };
    let out = doc.table_to_text(&nested, (0, 0), TAB).expect("converted");
    assert_eq!(shown(&out.doc.blocks)[1], "[a1;a2|b1;b2 / c|;d]");
    assert_eq!(comment(&out.doc).0, in_cell(1, 1, 1, 0, 0));
}

#[test]
fn the_other_rows_stay_a_table_and_a_merged_cell_ends_at_the_text() {
    let mut doc = body(&["y"]).insert_table(BlockPath::top(0), 5, 2);
    for row in 0..5 {
        for (col, name) in ["a", "b"].iter().enumerate() {
            let cell = in_cell(0, row, col as u32, 0, 0);
            doc = doc.insert_text(cell, &format!("{name}{row}"));
        }
    }
    let doc = commented(doc, in_cell(0, 4, 1, 0, 0), in_cell(0, 4, 1, 0, 2));
    let out = to_text(&doc, 0, (1, 2), TAB);
    let expected = ["[a0|b0]", "a1\tb1", "a2\tb2", "[a3|b3 / a4|b4]", "y"];
    assert_eq!(shown(&out.doc.blocks), expected);
    let moved = (in_cell(3, 1, 1, 0, 0), in_cell(3, 1, 1, 0, 2));
    assert_eq!(comment(&out.doc), moved);
    assert_eq!((out.start, out.end), (at(1, 0), at(2, 5)));
    for block in [0, 3] {
        assert_eq!(table(&out.doc, block).grid, table(&doc, 0).grid);
    }

    /* A cell over rows 1 to 3: its rows in the text have an empty field, what
    is left of it below is a cell of its own. */
    let merged = doc.merge_cells(BlockPath::top(0), 1, 0, 3, 0);
    let out = to_text(&merged, 0, (0, 2), TAB);
    let lower = table(&out.doc, 5);
    assert_eq!(lower.rows[0].cells[0].props.v_merge, VMergeRole::Restart);
    let expected = ["a0\tb0", "a1", "a2", "a3\tb1", "\tb2", "[|b3 / a4|b4]", "y"];
    assert_eq!(shown(&out.doc.blocks), expected);
}

#[test]
fn a_list_in_the_table_is_counted_anew() {
    let doc = body(&["one\tuno", "two\tdue", "end"]);
    let doc = doc.toggle_list_on_range(at(0, 0), at(1, 3), numbering::ListSynthesisKind::Number);
    let out = to_table(&doc, &run(0, 1), TAB, 2);
    let markers: Vec<_> = table(&out.doc, 0)
        .rows
        .iter()
        .flat_map(|r| &r.cells)
        .map(|c| c.blocks[0].as_paragraph().unwrap().resolved_marker.clone())
        .collect();
    let numbers = ["1.", "2.", "3.", "4."].map(|m| Some(m.to_owned()));
    assert_eq!(markers, numbers);
    let back = to_text(&out.doc, 0, (0, 1), TAB);
    let marker = |n: usize| {
        let p = back.doc.blocks[n].as_paragraph().unwrap();
        p.resolved_marker.clone()
    };
    assert_eq!([marker(0), marker(1)], ["1.", "2."].map(|m| Some(m.into())));
}

/* ---- content controls ---- */

fn opener(name: char) -> BodyFragment {
    let tag = if name.is_uppercase() {
        "sdt"
    } else {
        "customXml"
    };
    BodyFragment::Open {
        id: name as u32,
        open_xml: format!("<w:{tag}>").into_bytes(),
        close_xml: format!("</w:{tag}>").into_bytes(),
    }
}

/// `opens` begin on paragraph `from` of `doc`, and end on `to`.
fn enveloped(mut doc: DocumentTree, name: char, from: usize, to: usize) -> DocumentTree {
    let slot = |doc: &mut DocumentTree, n: usize, f: &dyn Fn(&mut BodyPassthrough)| {
        let mut block = doc.blocks[n].clone();
        f(block.body_xml_mut().get_or_insert_default());
        doc.blocks.set(n, block);
    };
    slot(&mut doc, from, &|b| b.before.push(opener(name)));
    let end = BodyFragment::Close { id: name as u32 };
    slot(&mut doc, to, &|b| b.after.insert(0, end.clone()));
    doc
}

fn ends(b: Option<&BodyPassthrough>) -> (Vec<u32>, Vec<u32>) {
    let id = |f: &BodyFragment| match f {
        BodyFragment::Open { id, .. } | BodyFragment::Close { id } => *id,
        BodyFragment::Verbatim { .. } => 0,
    };
    b.map(|b| {
        let list = |l: &[BodyFragment]| l.iter().map(id).collect();
        (list(&b.before), list(&b.after))
    })
    .unwrap_or_default()
}

#[test]
fn a_control_around_all_the_text_holds_the_table_and_no_other_is_torn() {
    let (a, x) = ('A' as u32, 'x' as u32);
    let doc = body(&["0", "a\tb", "c\td", "e", "5"]);
    let refused = |doc: &DocumentTree, by| {
        let out = doc.text_to_table(&run(1, 3), by, 2, false);
        out.err()
    };
    for (from, to) in [(1, 3), (0, 4), (0, 3), (1, 4)] {
        let doc = enveloped(doc.clone(), 'A', from, to);
        let out = to_table(&doc, &run(1, 3), TAB, 2);
        let around = ends(out.doc.blocks[1].body_xml());
        let has = |yes: bool| if yes { vec![a] } else { vec![] };
        assert_eq!(around, (has(from == 1), has(to == 3)), "{from} {to}");
        let cells = table(&out.doc, 1).rows.iter().flat_map(|r| &r.cells);
        let inside: Vec<_> = cells.map(|c| ends(c.blocks[0].body_xml())).collect();
        assert!(inside.iter().all(|e| *e == Default::default()));
        /* And back again. */
        let back = to_text(&out.doc, 1, (0, 2), TAB);
        let ends = |n: usize| ends(back.doc.blocks[n].body_xml());
        assert_eq!((ends(from).0, ends(to).1), (vec![a], vec![a]));
    }
    /* Over two of three, or over two cells of one line. */
    for (from, to) in [(1, 2), (2, 3), (2, 4), (0, 2), (1, 1), (2, 2)] {
        let torn = enveloped(doc.clone(), 'A', from, to);
        let why = refused(&torn, TAB);
        assert_eq!(why, Some(ConvertRefusal::Control), "{from} {to}");
        /* Custom XML, which nobody sees, grows around the table. */
        let grown = enveloped(doc.clone(), 'x', from, to);
        let out = to_table(&grown, &run(1, 3), TAB, 2);
        let around = ends(out.doc.blocks[1].body_xml());
        assert!(around.0.contains(&x) || around.1.contains(&x));
    }
    /* Around the text of one cell. */
    for (n, by) in [(3, TAB), (2, PARAGRAPH)] {
        let one = enveloped(doc.clone(), 'A', n, n);
        assert_eq!(refused(&one, by), None);
        let out = to_table(&one, &run(1, 3), by, 1);
        let cells = table(&out.doc, 1).rows.iter().flat_map(|r| &r.cells);
        let inside: Vec<_> = cells.map(|c| ends(c.blocks[0].body_xml())).collect();
        assert!(inside.contains(&(vec![a], vec![a])), "{inside:?}");
    }
}

#[test]
fn a_control_in_a_cell_is_not_joined_with_the_next() {
    let mut doc = body(&["y"]).insert_table(BlockPath::top(0), 2, 2);
    let _ = mutate_cell_blocks_in_top(
        &mut doc.blocks,
        &[PathStep::Block(0), PathStep::Cell { row: 0, col: 1 }],
        |cell| {
            *cell[0].body_xml_mut() = Some(Box::new(BodyPassthrough {
                before: vec![opener('A')],
                after: vec![BodyFragment::Close { id: 'A' as u32 }],
                placeholders: Vec::new(),
            }));
        },
    );
    let path = BlockPath::top(0);
    let refused = |by| doc.table_to_text(&path, (0, 1), by).err();
    assert_eq!(refused(TAB), Some(ConvertRefusal::Control));
    assert_eq!(refused(PARAGRAPH), None);
    let out = to_text(&doc, 0, (0, 1), PARAGRAPH);
    let a = vec!['A' as u32];
    assert_eq!(ends(out.doc.blocks[1].body_xml()), (a.clone(), a.clone()));
    /* The rows without it. */
    let out = to_text(&doc, 0, (1, 1), TAB);
    assert_eq!(shown(&out.doc.blocks), ["[|]", "\t", "y"]);

    /* Around rows: it holds their text, but is never cut in two. */
    let mut doc = body(&["y"]).insert_table(BlockPath::top(0), 4, 2);
    let mut t = table(&doc, 0).clone();
    let around = |before: Vec<BodyFragment>, after: Vec<BodyFragment>| {
        let body_xml = Some(Box::new(BodyPassthrough {
            before,
            after,
            placeholders: Vec::new(),
        }));
        Some(Box::new(RowSourceMarkup {
            body_xml,
            ..Default::default()
        }))
    };
    t.rows[1].source_markup = around(vec![opener('A')], vec![]);
    t.rows[2].source_markup = around(vec![], vec![BodyFragment::Close { id: 'A' as u32 }]);
    doc.blocks.set(0, Block::Table(t));
    for rows in [(0, 1), (1, 1), (2, 2), (2, 3)] {
        let out = doc.table_to_text(&path, rows, TAB);
        assert_eq!(out.err(), Some(ConvertRefusal::Control), "{rows:?}");
    }
    let out = to_text(&doc, 0, (1, 2), TAB);
    assert_eq!(ends(out.doc.blocks[1].body_xml()), (a.clone(), vec![]));
    assert_eq!(ends(out.doc.blocks[2].body_xml()), (vec![], a));
    to_text(&doc, 0, (3, 3), TAB);
}

#[test]
fn what_cannot_be_converted_says_why() {
    let doc = body(&["a\tb", "c", "d"]);
    let refused = |doc: &DocumentTree, by, cols| {
        let out = doc.text_to_table(&run(0, 1), by, cols, false);
        out.expect_err("a refusal")
    };
    assert_eq!(
        refused(&doc, TAB, 0),
        ConvertRefusal::Size(TableError::ZeroDimension)
    );
    assert!(matches!(
        refused(&doc, TAB, 64),
        ConvertRefusal::Size(TableError::TooManyCols { .. })
    ));
    for c in ['\n', '\u{2028}', '\u{0}', '\u{FFFC}', '\u{FFFE}', '\u{C}'] {
        let by = TextSeparator::Other(c);
        assert_eq!(refused(&doc, by, 2), ConvertRefusal::Separator, "{c:?}");
    }
    let with_table = body(&["a", "b"]).insert_table(BlockPath::top(1), 1, 1);
    assert_eq!(
        refused(&with_table, TAB, 1),
        ConvertRefusal::Run(RunRefusal::Table)
    );
    let mut marked = doc.clone();
    let mut p = line("a");
    p.mark_revisions = vec![mark_change(RevisionKind::Insert, "A", "d")];
    marked.blocks.set(1, Block::Paragraph(p));
    assert_eq!(refused(&marked, TAB, 2), ConvertRefusal::Tracked);

    let path = BlockPath::top(0);
    let none = doc.table_to_text(&path, (0, 0), TAB);
    assert_eq!(none.err(), Some(ConvertRefusal::NoTable));
    let rows = body(&["z"]).tracked_insert_table(path.clone(), 2, 2, "A", "d");
    let tracked = rows.table_to_text(&path, (0, 0), TAB);
    assert_eq!(tracked.err(), Some(ConvertRefusal::Tracked));
    let plain = body(&["z"]).insert_table(path.clone(), 2, 2);
    let past = plain.table_to_text(&path, (5, 9), TAB);
    assert_eq!(past.err(), Some(ConvertRefusal::NoTable));
}

#[test]
fn a_table_from_right_to_left_text_begins_on_the_right() {
    let doc = body(&["ا،ب", "end"]);
    let by = TextSeparator::Other('،');
    let out = doc.text_to_table(&run(0, 0), by, 3, true).expect("a table");
    let t = table(&out.doc, 0);
    assert!(t.props.bidi_visual);
    let empty = t.rows[0].cells[2].blocks[0].as_paragraph().unwrap();
    assert_eq!(empty.props.direction, Some(TextDirection::Rtl));
}

/// A line of 60 000 fields: cut one after the other, each cut would copy the
/// rest of it.
#[test]
fn a_very_long_line_is_cut_in_halves() {
    let long = "a,".repeat(60_000);
    let doc = body(&[&long, "end"]);
    let out = to_table(&doc, &run(0, 0), COMMA, 10);
    let t = table(&out.doc, 0);
    assert_eq!(t.rows.len(), 6_001);
    let again = to_text(&out.doc, 0, (0, 6_000), COMMA);
    assert_eq!(again.doc.blocks.len(), 6_002);
    let too_many = "a,".repeat(70_000);
    let out = body(&[&too_many, "end"]).text_to_table(&run(0, 0), COMMA, 2, false);
    assert!(matches!(
        out.err(),
        Some(ConvertRefusal::Size(TableError::TooManyRows { .. }))
    ));
}

/// Table to text to table with the same separator: the same cells.
#[test]
fn there_and_back_gives_the_same_cells() {
    let mut seed = 7u32;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % n
    };
    for _ in 0..60 {
        let (rows, cols) = (1 + next(5), 1 + next(5));
        let mut doc = body(&["x", "y"]).insert_table(BlockPath::top(1), rows, cols);
        for row in 0..rows {
            for col in 0..cols {
                let text = ["", "a", "بيت", "two words", "12.5"][next(5) as usize];
                doc = doc.insert_text(in_cell(1, row, col, 0, 0), text);
            }
        }
        let by = [TAB, COMMA, TextSeparator::Other('|')][next(3) as usize];
        let text = to_text(&doc, 1, (0, rows - 1), by);
        let lines = run(1, rows);
        assert_eq!(
            (&text.start, &text.end.path),
            (&at(1, 0), &lines.path(rows))
        );
        assert_eq!(text.doc.most_fields(&lines, by), cols);
        let again = to_table(&text.doc, &lines, by, cols);
        assert_eq!(shown(&again.doc.blocks), shown(&doc.blocks));
    }
}
