//! Issue #862 — deletions around the edges of block-level controls. A
//! document is written as `P|A(one|two)A|N`: blocks between bars, `A(` and
//! `)A` the two ends of the control `A` (a small letter: custom XML), `#t` a
//! table of one cell with the text `t`.

use std::collections::{BTreeMap, BTreeSet};

use crate::tracked::mark_change;
use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, Caption, CommentRange, DocumentTree, DropCap,
    DropCapKind, DropCapSettings, DropCapSize, LogicalPos, PageNumFormat, Paragraph, PathStep,
    RevisionKind, RowDelete, RowSourceMarkup, SpanStyle, Table, TableCell, TableRow,
};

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

/// One `A(B(text)B)A` of the notation.
fn part(spec: &str) -> (String, Option<Box<BodyPassthrough>>) {
    let mut around = BodyPassthrough::default();
    let mut text = spec;
    while let [name, b'(', ..] = text.as_bytes() {
        around.before.push(opener(*name as char));
        text = &text[2..];
    }
    while let [.., b')', name] = text.as_bytes() {
        let close = BodyFragment::Close {
            id: u32::from(*name),
        };
        around.after.insert(0, close);
        text = &text[..text.len() - 2];
    }
    let around = (!around.is_empty()).then(|| Box::new(around));
    (text.to_owned(), around)
}

fn paragraph(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

fn row(blocks: Vec<Block>) -> TableRow {
    TableRow {
        cells: vec![TableCell {
            blocks,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn table(rows: Vec<TableRow>) -> Block {
    Block::Table(Table {
        grid: vec![2000],
        rows: rows.into(),
        ..Default::default()
    })
}

fn blocks(spec: &str) -> Vec<Block> {
    spec.split('|')
        .map(|s| {
            let (text, around) = part(s);
            let mut block = match text.strip_prefix('#') {
                Some(cell) => table(vec![row(vec![paragraph(cell)])]),
                None => paragraph(&text),
            };
            *block.body_xml_mut() = around;
            block
        })
        .collect()
}

fn tree(spec: &str) -> DocumentTree {
    DocumentTree {
        blocks: blocks(spec).into_iter().collect(),
        ..Default::default()
    }
}

fn fragments(of: &[BodyFragment]) -> String {
    of.iter()
        .map(|f| match f {
            BodyFragment::Open { id, .. } => format!("{}(", char::from_u32(*id).unwrap()),
            BodyFragment::Close { id } => format!("){}", char::from_u32(*id).unwrap()),
            BodyFragment::Verbatim { .. } => "~".to_owned(),
        })
        .collect()
}

fn spelled(text: &str, around: Option<&BodyPassthrough>) -> String {
    let around = around.cloned().unwrap_or_default();
    [
        fragments(&around.before),
        text.to_owned(),
        fragments(&around.after),
    ]
    .concat()
}

fn show_blocks<'a>(blocks: impl Iterator<Item = &'a Block>) -> String {
    let parts: Vec<String> = blocks
        .map(|b| {
            let text = match b {
                Block::Paragraph(p) => p.text.clone(),
                Block::Table(t) => format!(
                    "#{}",
                    t.rows[0].cells[0].blocks[0].as_paragraph().unwrap().text
                ),
            };
            spelled(&text, b.body_xml())
        })
        .collect();
    parts.join("|")
}

fn show(doc: &DocumentTree) -> String {
    show_blocks(doc.blocks.iter())
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn delete(spec: &str, from: (u32, u32), to: (u32, u32)) -> String {
    let (start, end) = (at(from.0, from.1), at(to.0, to.1));
    show(&tree(spec).delete_range_at(start, end, RowDelete::Remove).0)
}

/// Backspace at the start of the later paragraph, Delete at the end of the
/// earlier one: only an empty line outside the control goes.
#[test]
fn a_step_over_a_mark_does_not_cross_an_edge() {
    let step = |spec: &str, from: (u32, u32), to: u32| {
        let doc = tree(spec);
        let stops = doc.step_stops_at_control(&BlockPath::top(from.0), &BlockPath::top(to));
        (stops, delete(spec, from, (to, 0)))
    };
    for (spec, from, to, left) in [
        ("P|A(one|two)A|N", (0, 1), 1, None),
        ("P|A(one|two)A|N", (2, 3), 3, None),
        ("A(one)A|B(two)B", (0, 3), 1, None),
        ("|A(one|two)A|N", (0, 0), 1, Some("A(one|two)A|N")),
        ("P|A(one|two)A||N", (2, 3), 3, Some("P|A(one|two)A|N")),
        ("P|A(one|)A||N", (2, 0), 3, Some("P|A(one|)A|N")),
        ("P|A(one|two)A|N", (1, 3), 2, Some("P|A(onetwo)A|N")),
        ("P|x(one|two)x|N", (0, 1), 1, Some("x(Pone|two)x|N")),
        ("P|x(one|two)x|N", (2, 3), 3, Some("P|x(one|twoN)x")),
    ] {
        let expected = (left.is_none(), left.unwrap_or(spec).to_owned());
        assert_eq!(step(spec, from, to), expected, "{spec} {from:?}");
    }
    /* The empty last paragraph of a control stays for a step behind it. */
    for spec in ["P|A(one|)A|N", "P|A()A|N", "P|A()A|B()B"] {
        let empty = tree(spec).blocks.len() as u32 - 2;
        let (a, b) = (BlockPath::top(empty), BlockPath::top(empty + 1));
        assert!(tree(spec).step_stops_at_control(&a, &b), "{spec}");
    }
}

#[test]
fn a_range_over_an_edge_leaves_the_control_around_what_is_left() {
    for (spec, from, to, left) in [
        ("P|A(one|two)A|N", (0, 0), (1, 0), "A(one|two)A|N"),
        ("P|A(one|two)A|N", (2, 0), (3, 0), "P|A(one)A|N"),
        ("P|A(one|two)A|N", (1, 0), (2, 0), "P|A(two)A|N"),
        ("Pq|A(one|two)A|Nm", (0, 1), (2, 1), "P|A(wo)A|Nm"),
        ("Pq|A(one|two)A|Nm", (1, 1), (3, 1), "Pq|A(o)A|m"),
        ("one)A|", (0, 3), (1, 0), "one)A"),
        ("A(one)A|B(two)B", (0, 1), (1, 1), "A(o)A|B(wo)B"),
        ("P|A(B(one)B|two)A|N", (1, 0), (2, 0), "P|A(two)A|N"),
        (
            "P|A(one|B(two|six)B)A|N",
            (2, 1),
            (4, 0),
            "P|A(one|B(t)B)A|N",
        ),
        /* The content itself: the control stays, empty. */
        ("P|A(one|two)A|N", (1, 0), (2, 3), "P|A()A|N"),
        /* More than the content: it goes as well. */
        ("P|A(one|two)A|N", (1, 0), (3, 0), "P|N"),
        ("Pq|A(one|two)A|N", (0, 1), (2, 3), "P|N"),
        ("P|A(one|two)A|Nm", (1, 0), (3, 1), "P|m"),
        ("A(one)A|B(two)B", (0, 0), (1, 1), "B(wo)B"),
        ("Pp|A(one)A|B(two|six)B|N", (0, 1), (3, 1), "P|B(ix)B|N"),
    ] {
        assert_eq!(delete(spec, from, to), left, "{spec} {from:?}..{to:?}");
    }
}

/// Text typed over a whole paragraph goes where the paragraph was; typed over
/// a whole control and more, it takes the control's place.
#[test]
fn a_paragraph_that_is_replaced_stays_on_its_side() {
    let replace = |spec: &str, from: (u32, u32), to: (u32, u32)| {
        let (start, end) = (at(from.0, from.1), at(to.0, to.1));
        let out = tree(spec).delete_range_for_text(&start, &end);
        out.map(|d| show(&d.insert_text(start, "x")))
    };
    let spec = "Pq|A(one|two)A|Nm";
    for (from, to, left) in [
        ((0, 0), (1, 0), Some("x|A(one|two)A|Nm")),
        ((0, 0), (2, 1), Some("x|A(wo)A|Nm")),
        ((2, 0), (3, 0), Some("Pq|A(one|x)A|Nm")),
        ((1, 0), (3, 0), None),
        ((1, 0), (2, 3), None),
        ((0, 0), (2, 3), None),
        ((1, 0), (2, 0), None),
        ((0, 0), (0, 1), None),
    ] {
        assert_eq!(replace(spec, from, to).as_deref(), left, "{from:?} {to:?}");
    }
    let two = replace("A(one)A|B(two)B", (0, 0), (1, 1));
    assert_eq!(two.as_deref(), Some("x|B(wo)B"));
}

/// The locks see a range that takes the empty last line of a control.
#[test]
fn an_empty_last_line_is_part_of_the_control() {
    let refusal = |spec: &str, lock: &str, from: u32, to: LogicalPos| {
        let mut doc = tree(spec);
        for k in 0..doc.blocks.len() {
            let mut block = doc.blocks[k].clone();
            for f in block.body_xml_mut().iter_mut().flat_map(|b| &mut b.before) {
                if let BodyFragment::Open { open_xml, .. } = f {
                    *open_xml =
                        format!("<w:sdt><w:sdtPr><w:lock w:val=\"{lock}\"/></w:sdtPr>").into();
                }
            }
            doc.blocks.set(k, block);
        }
        doc.control_refusal(&at(from, 0), &to, false)
    };
    use crate::content_control::ControlRefusal::{ContentLocked, ControlLocked};
    let in_table = LogicalPos::new(
        BlockPath::top(2)
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(0)),
        0,
    );
    for (spec, lock, from, to, why) in [
        (
            "P|A(one|)A|N",
            "contentLocked",
            2,
            at(3, 0),
            Some(ContentLocked),
        ),
        ("P|A(one|)A|N", "sdtLocked", 2, at(3, 0), None),
        ("P|A()A|N", "sdtLocked", 1, at(2, 0), Some(ControlLocked)),
        ("P|A()A|#t", "sdtLocked", 1, in_table, Some(ControlLocked)),
        /* Here the line behind goes, or the control is not reached. */
        ("P|A()A||N", "sdtContentLocked", 1, at(2, 0), None),
        ("P|A(one)A||N", "sdtContentLocked", 2, at(3, 0), None),
    ] {
        assert_eq!(refusal(spec, lock, from, to), why, "{spec} {lock}");
    }
}

/// An accepted deletion leaves what the deletion itself does.
#[test]
fn an_accepted_deletion_of_a_mark_keeps_the_control() {
    let accept = |spec: &str, i: u32| {
        let mut doc = tree(spec);
        let mut p = doc.blocks[i as usize].as_paragraph().unwrap().clone();
        p.mark_revisions
            .push(mark_change(RevisionKind::Delete, "A", "d"));
        doc.blocks.set(i as usize, Block::Paragraph(p));
        let out = doc.resolve_all_revisions(true);
        assert!(!out.has_revisions(), "{spec}");
        show(&out)
    };
    for (spec, i, left) in [
        ("P|A(one|two)A|N", 0, "P|A(one|two)A|N"),
        ("P|A(one|two)A|N", 2, "P|A(one|two)A|N"),
        ("|A(one|two)A|N", 0, "A(one|two)A|N"),
        ("P|A(one|)A|N", 2, "P|A(one)A|N"),
        ("P|A(one|two)A||N", 2, "P|A(one|two)A|N"),
        ("P|A(one|two)A|N", 1, "P|A(onetwo)A|N"),
    ] {
        assert_eq!(accept(spec, i), left, "{spec} {i}");
    }
}

#[test]
fn a_table_that_goes_leaves_the_control_around_the_rest() {
    for (spec, i, left) in [
        ("P|A(#t|one)A|N", 1, "P|A(one)A|N"),
        ("P|A(one|#t)A|N", 2, "P|A(one)A|N"),
        ("P|A(#t)A|N", 1, "P|N"),
    ] {
        assert_eq!(show(&tree(spec).delete_table(BlockPath::top(i))), left);
        let whole = tree(spec).delete_whole_table(&BlockPath::top(i));
        assert_eq!(show(&whole.expect("a table").0), left);
    }
    let alone = tree("A(#t)A").delete_whole_table(&BlockPath::top(0));
    assert_eq!(show(&alone.expect("a table").0), "A()A");

    /* An empty line in front of a table goes; the control it was in the
    front of begins at the table. */
    let joined = tree("A(|#t|one)A").join_paragraph_into_next_table(&BlockPath::top(0));
    assert_eq!(show(&joined.expect("joined").0), "A(#t|one)A");
}

#[test]
fn a_row_that_goes_leaves_the_control_around_the_rest() {
    let mut rows: Vec<TableRow> = ["a", "b", "c"]
        .into_iter()
        .map(|t| row(vec![paragraph(t)]))
        .collect();
    let mut around = |i: usize, spec: &str| {
        rows[i].source_markup = Some(Box::new(RowSourceMarkup {
            body_xml: part(spec).1,
            ..Default::default()
        }));
    };
    around(0, "A(");
    around(1, ")A");
    let doc = DocumentTree {
        blocks: [table(rows)].into_iter().collect(),
        ..Default::default()
    };
    let show = |doc: &DocumentTree| -> String {
        let rows = doc.blocks[0].as_table().unwrap().rows.iter().map(|r| {
            let text = &r.cells[0].blocks[0].as_paragraph().unwrap().text;
            let markup = r.source_markup.as_deref();
            spelled(text, markup.and_then(|m| m.body_xml.as_deref()))
        });
        rows.collect::<Vec<_>>().join("|")
    };
    let table = BlockPath::top(0);
    assert_eq!(show(&doc.delete_row(table.clone(), 0)), "A(b)A|c");
    assert_eq!(show(&doc.delete_row(table.clone(), 1)), "A(a)A|c");
    assert_eq!(show(&doc.delete_row(table, 2)), "A(a|b)A");
}

/// The same rules among the paragraphs of a cell.
#[test]
fn the_edges_hold_inside_a_cell() {
    let inside = |spec: &str, from: (u32, u32), to: (u32, u32)| {
        let doc = DocumentTree {
            blocks: [table(vec![row(blocks(spec))]), paragraph("after")]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let at = |(block, offset): (u32, u32)| {
            let cell = BlockPath::top(0).push(PathStep::Cell { row: 0, col: 0 });
            LogicalPos::new(cell.push(PathStep::Block(block)), offset)
        };
        let out = doc.delete_range(at(from), at(to));
        let cell = &out.blocks[0].as_table().unwrap().rows[0].cells[0];
        show_blocks(cell.blocks.iter())
    };
    let spec = "Pq|A(one|two)A|Nm";
    assert_eq!(inside(spec, (2, 0), (3, 0)), "Pq|A(one)A|Nm");
    assert_eq!(inside(spec, (0, 0), (1, 0)), "A(one|two)A|Nm");
    assert_eq!(inside(spec, (0, 1), (2, 1)), "P|A(wo)A|Nm");
    assert_eq!(inside(spec, (0, 2), (1, 0)), spec);
}

/// The line that is left is the control's, with its own look and mark.
#[test]
fn a_blank_line_that_goes_leaves_the_other_one_as_it_was() {
    let look = |doc: &DocumentTree, i: usize| {
        let p = doc.blocks[i].as_paragraph().unwrap();
        (p.style_id.clone(), p.section_end.is_some())
    };
    for text in ["one", ""] {
        let mut doc = tree(&format!("P|A({text})A||N"));
        for (i, style) in [(1, "Title"), (2, "Quote")] {
            let mut p = doc.blocks[i].as_paragraph().unwrap().clone();
            p.style_id = Some(style.into());
            p.section_end = (i == 1).then(Default::default);
            doc.blocks.set(i, Block::Paragraph(p));
        }
        let was = look(&doc, 1);
        let out = doc.delete_range(at(1, text.len() as u32), at(2, 0));
        assert_eq!(show(&out), format!("P|A({text})A|N"));
        assert_eq!(look(&out, 1), was);
        /* The other way round the line goes whole. */
        let out = doc.delete_range(at(2, 0), at(3, 0));
        assert_eq!(
            (show(&out), look(&out, 1)),
            (format!("P|A({text})A|N"), was)
        );
    }
}

/// A comment behind the edge stays on its words.
#[test]
fn comments_follow_their_text() {
    let mut doc = tree("Pq|zz|A(one|two)A");
    doc.comment_ranges.push(CommentRange {
        id: 1,
        start: at(3, 1),
        end: at(3, 3),
    });
    let out = doc.delete_range(at(0, 1), at(2, 2));
    assert_eq!(show(&out), "P|A(e|two)A");
    let c = &out.comment_ranges[0];
    assert_eq!((&c.start, &c.end), (&at(2, 1), &at(2, 3)));
}

/// The controls each letter is in; the markup has to close in order.
fn membership(shown: &str) -> BTreeMap<char, BTreeSet<char>> {
    let mut open: Vec<char> = Vec::new();
    let mut out = BTreeMap::new();
    let mut chars = shown.chars().peekable();
    while let Some(c) = chars.next() {
        if chars.peek() == Some(&'(') {
            chars.next();
            open.push(c);
        } else if c == ')' {
            assert_eq!(open.pop(), chars.next(), "crossed ends: {shown}");
        } else if c != '|' && c != '#' {
            out.insert(c, open.iter().copied().collect());
        }
    }
    assert!(open.is_empty(), "never closed: {shown}");
    out
}

/// Whatever range goes, directly or as an accepted change: what is left is in
/// the controls it was in, and each control still has both its ends.
#[test]
fn no_range_moves_a_letter_over_an_edge() {
    for spec in [
        "ab|A(cd|ef)A|gh",
        "A(ab)A|B(cd)B|ef",
        "A(B(ab)B|cd)A|ef",
        "ab|A(cd|B(ef)B|gh)A|ij",
        "ab|A(cd|B(ef|gh)B)A|ij",
        "|A(|ab||cd)A||ef",
        "ab|A()A|cd|B(ef|)B",
        "ab|A(#c|de)A|#f|gh",
    ] {
        let doc = tree(spec);
        let was = membership(spec);
        let mut places: Vec<LogicalPos> = Vec::new();
        for (i, b) in doc.blocks.iter().enumerate() {
            let (path, len) = match b {
                Block::Paragraph(p) => (BlockPath::top(i as u32), p.text.len() as u32),
                Block::Table(_) => {
                    let cell = BlockPath::top(i as u32).push(PathStep::Cell { row: 0, col: 0 });
                    (cell.push(PathStep::Block(0)), 1)
                }
            };
            places.extend((0..=len).map(|o| LogicalPos::new(path.clone(), o)));
        }
        let letters =
            |s: &str| -> String { membership(s).keys().filter(|c| c.is_lowercase()).collect() };
        for (i, start) in places.iter().enumerate() {
            for end in &places[i + 1..] {
                let kept = |p: &LogicalPos, from: bool| -> String {
                    let flat: Vec<char> = letters(spec).chars().collect();
                    let n = places[..=places.iter().position(|q| q == p).unwrap()]
                        .windows(2)
                        .filter(|w| w[0].path == w[1].path)
                        .count();
                    match from {
                        true => flat[n..].iter().collect(),
                        false => flat[..n].iter().collect(),
                    }
                };
                let direct = doc
                    .delete_range_at(start.clone(), end.clone(), RowDelete::Remove)
                    .0;
                let shown = show(&direct);
                let case = format!("{spec} {start:?}..{end:?}: {shown}");
                let now = membership(&shown);
                for (c, controls) in &now {
                    assert_eq!(was.get(c), Some(controls), "{case}");
                }
                let has_table = spec.contains('#');
                if !has_table {
                    let left = [kept(start, false), kept(end, true)].concat();
                    assert_eq!(letters(&shown), left, "{case}");
                }
                if let Ok(t) = doc.try_tracked_delete_range(start.clone(), end.clone(), "A", "d") {
                    let accepted = t.doc.resolve_all_revisions(true);
                    assert!(!accepted.has_revisions(), "{case}");
                    let shown = show(&accepted);
                    let case = format!("accepted {spec} {start:?}..{end:?}: {shown}");
                    for (c, controls) in &membership(&shown) {
                        assert_eq!(was.get(c), Some(controls), "{case}");
                    }
                    assert_eq!(letters(&show(&direct)), letters(&shown), "{case}");
                }
            }
        }
    }
}

/// Issues #865 / #866 — a drop cap and a caption at the edge of a control:
/// the text stays in the controls it was in, and taking the cap away again
/// is the exact way back.
#[test]
fn a_drop_cap_and_a_caption_leave_the_control_whole() {
    let cap = DropCapSettings {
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
    let caption = |above| Caption {
        label: "X".into(),
        text: String::new(),
        format: PageNumFormat::Decimal,
        above,
        without_label: false,
        chapter: None,
    };
    for spec in [
        "ab|A(cd|ef)A|gh",
        "A(ab)A|B(cd)B|ef",
        "A(B(ab)B|cd)A|ef",
        "ab|A(cd|B(ef)B|gh)A|ij",
        "ab|A(cd|#z|gh)A|ij",
        "ab|A(cd|)A|ij",
    ] {
        let doc = tree(spec);
        let was = membership(spec);
        let whole = |out: &DocumentTree, what: &str| {
            let shown = show(out);
            let now = membership(&shown);
            for (c, controls) in &was {
                assert_eq!(now.get(c), Some(controls), "{what} in {spec}: {shown}");
            }
            shown
        };
        for block in 0..doc.blocks.len() as u32 {
            let path = BlockPath::top(block);
            if let Some(site) = doc.drop_cap_site(&path) {
                let capped = doc
                    .try_set_drop_cap(&site, Some(&cap), |_, _| size)
                    .expect("a change");
                whole(&capped, "a drop cap");
                let site = capped.drop_cap_site(&path).expect("the cap");
                let back = capped.without_drop_cap(&site).expect("the way back");
                assert_eq!(show(&back), spec, "taken away again");
            }
            for above in [true, false] {
                let (out, _) = doc
                    .insert_caption(&path, &caption(above), false, None)
                    .expect("a caption");
                let shown = whole(&out, "a caption");
                assert!(shown.contains("X 1"), "{shown}");
            }
        }
    }
}
