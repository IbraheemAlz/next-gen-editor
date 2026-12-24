//! Issue #1240 — what goes past what.

use super::*;
use crate::{
    BodyFragment, BodyPassthrough, CellProperties, CommentRange, DropCap, DropCapKind,
    DropCapSettings, DropCapSize, Field, FieldSpan, LogicalPos, Paragraph, PathStep, SpanStyle,
    TableCell,
};

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_owned(),
        ..Default::default()
    })
}

/// A table of one column, a row for each of `rows`; `^` goes on in the cell
/// above.
fn table(rows: &[&str]) -> Block {
    let cell = |text: &str| TableCell {
        props: CellProperties {
            v_merge: match text {
                "^" => VMergeRole::Continue,
                _ => VMergeRole::None,
            },
            ..Default::default()
        },
        blocks: vec![para(text)],
        ..Default::default()
    };
    Block::Table(Table {
        grid: vec![2000],
        rows: rows
            .iter()
            .map(|text| TableRow {
                cells: vec![cell(text)],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    })
}

fn doc(blocks: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks = blocks.into_iter().collect();
    d
}

fn body(from: u32, to: u32) -> ParagraphRun {
    ParagraphRun {
        container: Vec::new(),
        from,
        to,
        accepted: false,
    }
}

/// `block` with the start (`+1`) or the end (`-1`) of the control 1.
fn at_control(mut block: Block, ends: &[i32]) -> Block {
    let mut around = BodyPassthrough::default();
    for end in ends {
        match end {
            1 => around.before.push(BodyFragment::Open {
                id: 1,
                open_xml: b"<w:sdt><w:sdtContent>".to_vec(),
                close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
            }),
            _ => around.after.push(BodyFragment::Close { id: 1 }),
        }
    }
    *block.slot() = Some(Box::new(around));
    block
}

fn says(block: &Block) -> String {
    let around = block.envelope();
    let ends = |part: fn(&BodyPassthrough) -> &Vec<BodyFragment>, with: &'static str| {
        let any = around.is_some_and(|b| !part(b).is_empty());
        if any { with } else { "" }
    };
    let text = match block {
        Block::Paragraph(p) => p.text.clone(),
        Block::Table(t) => {
            let rows = t.rows.iter().map(|r| match r.cells[0].blocks.first() {
                Some(Block::Paragraph(p)) => p.text.clone(),
                _ => String::new(),
            });
            format!("[{}]", rows.collect::<Vec<_>>().join(" "))
        }
    };
    format!(
        "{}{text}{}",
        ends(|b| &b.before, "("),
        ends(|b| &b.after, ")")
    )
}

fn read(d: &DocumentTree) -> String {
    d.blocks.iter().map(says).collect::<Vec<_>>().join("|")
}

/// What `from ..= to` of `d` past its neighbour reads, and where it is.
fn moved(d: &DocumentTree, (from, to): (u32, u32), up: bool) -> Option<(String, u32, u32)> {
    let moved = d.try_move_blocks(&body(from, to), up).expect("may move");
    moved.map(|(d, now)| (read(&d), now.from, now.to))
}

fn went(text: &str, from: u32, to: u32) -> Option<(String, u32, u32)> {
    Some((text.to_owned(), from, to))
}

#[test]
fn paragraphs_go_past_the_one_beside_them() {
    let d = doc(vec![para("a"), para("b"), para("c"), para("d")]);
    assert_eq!(moved(&d, (1, 1), true), went("b|a|c|d", 0, 0));
    assert_eq!(moved(&d, (1, 1), false), went("a|c|b|d", 2, 2));
    assert_eq!(moved(&d, (1, 2), true), went("b|c|a|d", 0, 1));
    assert_eq!(moved(&d, (1, 2), false), went("a|d|b|c", 2, 3));
    assert_eq!(moved(&d, (0, 1), true), None);
    assert_eq!(moved(&d, (2, 3), false), None);
}

#[test]
fn a_table_is_one_neighbour_and_a_paragraph_stays_behind_it() {
    let d = doc(vec![para("a"), table(&["1", "2"]), para("b")]);
    assert_eq!(moved(&d, (0, 0), false), went("[1 2]|a|b", 1, 1));
    assert_eq!(moved(&d, (2, 2), true), went("a|b|[1 2]|", 1, 1));
    assert_eq!(moved(&d, (1, 1), false), went("a|b|[1 2]|", 2, 2));
    assert_eq!(moved(&d, (1, 1), true), went("[1 2]|a|b", 0, 0));
}

#[test]
fn a_control_is_passed_whole_and_not_left() {
    let d = doc(vec![
        para("a"),
        at_control(para("b"), &[1]),
        para("c"),
        at_control(para("d"), &[-1]),
        para("e"),
    ]);
    assert_eq!(read(&d), "a|(b|c|d)|e");
    /* From outside. */
    assert_eq!(moved(&d, (0, 0), false), went("(b|c|d)|a|e", 3, 3));
    assert_eq!(moved(&d, (4, 4), true), went("a|e|(b|c|d)", 1, 1));
    /* Inside, up to its edge. */
    assert_eq!(moved(&d, (2, 2), true), went("a|(c|b|d)|e", 1, 1));
    assert_eq!(moved(&d, (2, 2), false), went("a|(b|d|c)|e", 3, 3));
    assert_eq!(moved(&d, (1, 1), true), None);
    assert_eq!(moved(&d, (3, 3), false), None);
    /* A selection across the edge takes all of it along. */
    assert_eq!(moved(&d, (3, 4), true), went("(b|c|d)|e|a", 0, 3));
    /* One around a single paragraph is that paragraph's. */
    let one = doc(vec![para("a"), at_control(para("b"), &[1, -1])]);
    assert_eq!(moved(&one, (1, 1), true), went("(b)|a", 0, 0));
}

#[test]
fn what_would_come_apart_is_refused() {
    let mut blocks = vec![para("a"), para("b"), para("c")];
    if let Block::Paragraph(p) = &mut blocks[1] {
        p.section_end = Some(Default::default());
    }
    let d = doc(blocks);
    let refused = d.try_move_blocks(&body(1, 1), true).err();
    assert_eq!(refused, Some(RunRefusal::SectionBreak));
    /* The others may pass it, into the section beside. */
    assert_eq!(moved(&d, (0, 0), false), went("b|a|c", 1, 1));

    /* A field with no end. */
    let d = doc(vec![para("a"), half("toc", FieldSpan::Head), para("b")]);
    for (at, up) in [(0, false), (1, true), (1, false), (2, true)] {
        let refused = d.try_move_blocks(&body(at, at), up).err();
        assert_eq!(refused, Some(RunRefusal::Field), "{at} {up}");
    }
}

/// A paragraph a field over several begins or ends in.
fn half(text: &str, span: FieldSpan) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_owned(),
        fields: vec![Field {
            start: 0,
            end: 0,
            instruction: String::new(),
            span: Some(span),
            source: None,
        }],
        ..Default::default()
    })
}

#[test]
fn a_table_of_contents_is_passed_and_moves_whole() {
    let d = doc(vec![
        para("a"),
        half("toc", FieldSpan::Head),
        para("one"),
        half("two", FieldSpan::Tail),
        para("b"),
    ]);
    assert_eq!(moved(&d, (0, 0), false), went("toc|one|two|a|b", 3, 3));
    assert_eq!(moved(&d, (4, 4), true), went("a|b|toc|one|two", 1, 1));
    for (from, to) in [(1, 1), (2, 2), (3, 3), (1, 3)] {
        let up = moved(&d, (from, to), true);
        assert_eq!(up, went("toc|one|two|a|b", 0, 2), "{from} {to}");
    }
}

#[test]
fn places_and_comments_go_along() {
    let d = doc(vec![para("first"), para("second"), para("third")]);
    let mut d = d;
    d.comment_ranges.push(CommentRange {
        id: 1,
        start: LogicalPos::new(BlockPath::top(1), 0),
        end: LogicalPos::new(BlockPath::top(1), 6),
    });
    let ends = [
        LogicalPos::new(BlockPath::top(1), 2),
        LogicalPos::new(BlockPath::top(1), 4),
    ];
    let (mut out, _) = d
        .with_places_aboard(&ends)
        .try_move_blocks(&body(1, 1), false)
        .expect("may move")
        .expect("moves");
    let landed = out.land_places(2, &d).expect("came along");
    assert_eq!(read(&out), "first|third|second");
    assert!(landed.iter().all(|p| p.path == BlockPath::top(2)));
    assert_eq!((landed[0].offset, landed[1].offset), (2, 4));
    let comment = &out.comment_ranges[0];
    assert_eq!(
        (&comment.start.path, comment.end.offset),
        (&BlockPath::top(2), 6)
    );
}

#[test]
fn a_cell_has_its_own_paragraphs() {
    let mut inner = table(&["x"]);
    if let Block::Table(t) = &mut inner {
        t.rows.get_mut(0).expect("a row").cells[0].blocks = vec![para("x"), para("y")];
    }
    let d = doc(vec![para("a"), inner, para("b")]);
    let run = ParagraphRun {
        container: vec![PathStep::Block(1), PathStep::Cell { row: 0, col: 0 }],
        from: 1,
        to: 1,
        accepted: false,
    };
    let (out, now) = d.try_move_blocks(&run, true).expect("may").expect("moves");
    let texts = |d: &DocumentTree| {
        let at = |n| d.paragraph_at_path(&run.path(n)).map(|p| p.text.clone());
        [at(0), at(1)]
    };
    assert_eq!(texts(&out), [Some("y".to_owned()), Some("x".to_owned())]);
    assert_eq!((now.from, now.to), (0, 0));
    assert!(matches!(out.try_move_blocks(&now, true), Ok(None)));
}

fn rows(d: Option<DocumentTree>) -> Option<String> {
    d.map(|d| read(&d))
}

#[test]
fn rows_go_past_rows_and_a_merged_cell_holds_them_together() {
    let at = BlockPath::top(0);
    let d = doc(vec![table(&["1", "2", "3"]), para("")]);
    let up = |d: &DocumentTree, r| rows(d.try_move_rows(&at, r, true));
    let down = |d: &DocumentTree, r| rows(d.try_move_rows(&at, r, false));
    assert_eq!(up(&d, (1, 1)).as_deref(), Some("[2 1 3]|"));
    assert_eq!(down(&d, (0, 1)).as_deref(), Some("[3 1 2]|"));
    assert_eq!(up(&d, (0, 0)), None);
    assert_eq!(down(&d, (2, 2)), None);

    let merged = doc(vec![table(&["1", "2", "^", "4"]), para("")]);
    assert_eq!(down(&merged, (0, 0)).as_deref(), Some("[2 ^ 1 4]|"));
    assert_eq!(up(&merged, (3, 3)).as_deref(), Some("[1 4 2 ^]|"));
    assert_eq!(up(&merged, (2, 2)).as_deref(), Some("[2 ^ 1 4]|"));
}

#[test]
fn a_tracked_row_is_struck_and_comes_anew() {
    let at = BlockPath::top(0);
    let review = ReviewStamp {
        author: "A",
        date: "2026-12-24T09:00:00Z",
    };
    let d = doc(vec![table(&["1", "2", "3"]), para("")]);
    let (out, lands) = d
        .tracked_move_rows(&at, (2, 2), true, review)
        .expect("may")
        .expect("moves");
    assert_eq!(read(&out), "[1 3 2 3]|", "it goes, not its neighbour");
    let resolved = |accept| read(&out.resolve_all_revisions(accept));
    assert_eq!(resolved(true), "[1 3 2]|");
    assert_eq!(resolved(false), "[1 2 3]|");
    /* Again: it goes on from where it is, and leaves no second trace. */
    let now = lands[2];
    let (again, lands) = out
        .tracked_move_rows(&at, (now, now), true, review)
        .expect("may")
        .expect("moves");
    assert_eq!(read(&again), "[3 1 2 3]|");
    let resolved = |accept| read(&again.resolve_all_revisions(accept));
    assert_eq!(resolved(true), "[3 1 2]|");
    assert_eq!(resolved(false), "[1 2 3]|");
    let first = lands[now as usize];
    let further = again.tracked_move_rows(&at, (first, first), true, review);
    assert!(matches!(further, Ok(None)));

    let both = d.tracked_move_rows(&at, (0, 1), false, review);
    let (both, lands) = both.expect("may").expect("moves");
    assert_eq!(read(&both), "[1 2 3 1 2]|");
    assert_eq!(lands, [3, 4, 2]);

    let merged = doc(vec![table(&["1", "2", "^"]), para("")]);
    let refused = merged.tracked_move_rows(&at, (0, 0), false, review).err();
    assert_eq!(refused, Some(SortRefusal::VerticalMerge));
}

#[test]
fn a_drop_cap_and_its_text_are_one_paragraph() {
    let d = doc(["one", "two", "three"].map(para).into());
    let want = DropCapSettings {
        cap: DropCap {
            kind: DropCapKind::Drop,
            lines: 3,
            h_space_pt: 0.0,
        },
        font: SpanStyle::default(),
    };
    let size = DropCapSize {
        height_twips: 828,
        half_points: 107,
        lowered: 8,
    };
    let site = d.drop_cap_site(&BlockPath::top(1)).expect("a site");
    let d = d.try_set_drop_cap(&site, Some(&want), |_, _| size);
    let d = d.expect("a drop cap");
    assert_eq!(read(&d), "one|t|wo|three");
    let went = |from, to, up| moved(&d, (from, to), up).map(|(text, ..)| text);
    assert_eq!(went(0, 0, false).as_deref(), Some("t|wo|one|three"));
    assert_eq!(went(3, 3, true).as_deref(), Some("one|three|t|wo"));
    for part in [1, 2] {
        assert_eq!(went(part, part, true).as_deref(), Some("t|wo|one|three"));
    }
}
