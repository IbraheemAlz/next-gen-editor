//! Issue #857 — which text is hidden (`hidden_text.rs`), the offset maps
//! around it, and that no flavour of the document handed to someone else
//! holds a word of it.

use std::borrow::Cow;

use super::*;
use crate::char_styles::CharacterStyle;
use crate::{
    InlineObject, LogicalPos, NoteAnchor, NoteKind, ParagraphStyle, PathStep, StyleRun, TableCell,
    TableRegion, TableRow, TableStylePart, TextBoxStory,
};

const SECRET: &str = "SECRET";

fn off(vanish: bool) -> SpanStyle {
    SpanStyle {
        vanish: Some(vanish),
        ..Default::default()
    }
}

/// A paragraph from `(text, hidden)` runs.
fn runs(parts: &[(&str, bool)]) -> Paragraph {
    let mut p = Paragraph::default();
    for (text, hidden) in parts {
        let start = p.text.len() as u32;
        p.text.push_str(text);
        if *hidden {
            p.spans.push(StyleRun {
                start,
                end: p.text.len() as u32,
                style: off(true),
            });
        }
    }
    p
}

/// `p` with a hidden paragraph mark.
fn mark_hidden(mut p: Paragraph) -> Paragraph {
    p.mark_style = Some(Box::new(off(true)));
    p
}

fn doc(paragraphs: Vec<Paragraph>) -> DocumentTree {
    DocumentTree::from_blocks(paragraphs.into_iter().map(Block::Paragraph))
}

fn style(id: &str, based_on: Option<&str>, run: SpanStyle) -> ParagraphStyle {
    ParagraphStyle {
        id: id.into(),
        name: id.into(),
        based_on: based_on.map(str::to_owned),
        run,
        ..Default::default()
    }
}

fn texts<'b>(blocks: impl IntoIterator<Item = &'b Block>) -> Vec<String> {
    blocks
        .into_iter()
        .map(|b| match b {
            Block::Paragraph(p) => p.text.clone(),
            Block::Table(t) => t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .map(|c| texts(&c.blocks).join("/"))
                .collect::<Vec<_>>()
                .join("|"),
        })
        .collect()
}

#[test]
fn a_paragraph_with_no_hidden_run_maps_offsets_onto_themselves() {
    let d = doc(vec![runs(&[("plain text", false)])]);
    let p = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
    let v = d.hidden_text().visible(p);
    assert!(v.is_whole());
    assert!(matches!(v.text, Cow::Borrowed("plain text")));
    assert_eq!((v.to_visible(4), v.to_stored(4, SeamSide::After)), (4, 4));
    assert!(!d.hidden_text().mark(p) && !d.hidden_text().paragraph(p));
    assert!(matches!(d.without_hidden_text(), Cow::Borrowed(_)));
}

#[test]
fn the_offset_maps_meet_at_the_seam_of_a_hidden_run() {
    // "AB" + 6 hidden bytes + "CD".
    let d = doc(vec![runs(&[("AB", false), (SECRET, true), ("CD", false)])]);
    let p = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
    let v = d.hidden_text().visible(p);
    assert_eq!(v.text, "ABCD");
    assert_eq!(v.hidden(), [(2, 8)]);
    // Every stored offset inside the run is its seam.
    for at in 2..=8 {
        assert_eq!(v.to_visible(at), 2, "offset {at}");
    }
    assert_eq!(
        (v.to_visible(1), v.to_visible(9), v.to_visible(10)),
        (1, 3, 4)
    );
    assert_eq!(v.to_stored(2, SeamSide::Before), 2);
    assert_eq!(v.to_stored(2, SeamSide::After), 8);
    assert_eq!(v.to_stored(3, SeamSide::Before), 9);
    assert_eq!(v.stored_pieces(0, 4), [(0, 2), (8, 10)]);
    assert_eq!(v.stored_pieces(1, 2), [(1, 2)]);
    assert_eq!(v.stored_pieces(2, 3), [(8, 9)]);
    assert_eq!(v.stored_pieces(2, 2), []);
    assert_eq!(v.out_of_hidden(5, SeamSide::Before), 2);
    assert_eq!(v.out_of_hidden(5, SeamSide::After), 8);
    assert_eq!(v.out_of_hidden(8, SeamSide::Before), 8);
}

#[test]
fn hidden_runs_at_both_ends_and_side_by_side_are_one_range_each() {
    let mut p = runs(&[("aa", true), ("bb", true), ("X", false), ("cc", true)]);
    // A run of its own formatting between two hidden ones stays hidden.
    p.spans[1].style.bold = Some(true);
    let d = doc(vec![p]);
    let p = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
    let v = d.hidden_text().visible(p);
    assert_eq!((v.text.as_ref(), v.hidden()), ("X", &[(0, 4), (5, 7)][..]));
    assert_eq!(v.to_stored(0, SeamSide::After), 4);
    assert_eq!(v.to_stored(1, SeamSide::Before), 5);
    assert_eq!(v.to_stored(1, SeamSide::After), 7);
}

#[test]
fn a_style_hides_text_and_a_run_can_show_itself_again() {
    let mut d = doc(vec![runs(&[("one two", false)])]);
    d.styles
        .insert("Notes".into(), style("Notes", None, off(true)));
    d.styles.insert(
        "Child".into(),
        style("Child", Some("Notes"), SpanStyle::default()),
    );
    let mut p = runs(&[("one two", false)]);
    p.style_id = Some("Child".into());
    p.spans.push(StyleRun {
        start: 0,
        end: 3,
        style: off(false),
    });
    d.blocks[0] = Block::Paragraph(p);
    let p = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
    let h = d.hidden_text();
    assert_eq!(h.ranges(p), [(3, 7)], "the style's text, not the run's own");
    assert!(h.mark(p), "the mark follows the style too");
    assert!(!h.paragraph(p));
}

#[test]
fn the_document_defaults_hide_everything_but_what_shows_itself() {
    let mut p = runs(&[("ab cd", false)]);
    p.spans.push(StyleRun {
        start: 3,
        end: 5,
        style: off(false),
    });
    let mut d = doc(vec![p]);
    d.style_run_defaults = off(true);
    let p = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(d.hidden_text().ranges(p), [(0, 3)]);
    assert_eq!(d.to_plain_text(), "cd");
}

#[test]
fn a_paragraph_is_gone_when_its_text_and_its_mark_are_hidden() {
    let d = doc(vec![
        mark_hidden(runs(&[(SECRET, true)])),
        mark_hidden(runs(&[("shown", false)])),
        runs(&[(SECRET, true)]),
        mark_hidden(Paragraph::default()),
        Paragraph::default(),
    ]);
    let h = d.hidden_text();
    let gone: Vec<bool> = (0..5)
        .map(|i| h.paragraph(d.paragraph_at_path(&BlockPath::top(i)).unwrap()))
        .collect();
    assert_eq!(gone, [true, false, false, true, false]);
}

#[test]
fn the_shown_view_hides_nothing() {
    let d = doc(vec![mark_hidden(runs(&[(SECRET, true)]))]);
    let p = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
    let h = d.hidden_text().shown(true);
    assert!(h.ranges(p).is_empty() && !h.mark(p) && !h.paragraph(p));
}

fn cell(blocks: Vec<Block>) -> TableCell {
    TableCell {
        blocks,
        ..Default::default()
    }
}

fn one_row(cells: Vec<TableCell>) -> Table {
    Table {
        grid: vec![2000; cells.len()],
        rows: vec![TableRow {
            cells,
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    }
}

#[test]
fn a_table_style_hides_its_cells_text() {
    let mut d = doc(vec![runs(&[("body", false)])]);
    let mut table = one_row(vec![
        cell(vec![Block::Paragraph(runs(&[("first", false)]))]),
        cell(vec![Block::Paragraph(runs(&[("second", false)]))]),
    ]);
    table.props.table_style_id = Some("T".into());
    d.blocks.push_back(Block::Table(table));
    let mut parts = std::collections::BTreeMap::new();
    parts.insert(
        TableRegion::WholeTable,
        TableStylePart {
            run: off(true),
            ..Default::default()
        },
    );
    d.table_styles.insert(
        "T".into(),
        TableStyle {
            id: "T".into(),
            parts,
            ..Default::default()
        },
    );
    let path = BlockPath::top(1)
        .push(PathStep::Cell { row: 0, col: 0 })
        .push(PathStep::Block(0));
    let p = d.paragraph_at_path(&path).unwrap();
    let h = d.hidden_text();
    assert!(h.visible_at(&d, &path, p).text.is_empty());
    assert!(h.paragraph_at(&d, &path, p));
    assert!(!h.paragraph(p), "outside the cell the text shows");
    let out = d.without_hidden_text();
    assert_eq!(texts(&out.blocks), ["body", "|"]);
}

fn object(at: u32, kind: InlineKind) -> InlineObject {
    InlineObject {
        at,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }
}

/// A document with `SECRET` hidden in every story it has: body, a table
/// cell, a text box, a header, a footnote.
fn secret_everywhere() -> DocumentTree {
    let hides = || runs(&[("seen ", false), (SECRET, true), ("shown", false)]);
    let mut boxed = hides();
    let at = boxed.text.len() as u32;
    boxed.text.push('\u{FFFC}');
    let kind = InlineKind::TextBox {
        width_emu: 914_400,
        height_emu: 914_400,
        story: Box::new(TextBoxStory {
            body: vec![Block::Paragraph(hides())],
            ..Default::default()
        }),
    };
    boxed.inline_objects.push(object(at, kind));
    let mut d = doc(vec![
        boxed,
        mark_hidden(runs(&[(SECRET, true)])),
        runs(&[("tail", false)]),
    ]);
    d.blocks.push_back(Block::Table(one_row(vec![cell(vec![
        Block::Paragraph(hides()),
        Block::Paragraph(mark_hidden(runs(&[(SECRET, true)]))),
    ])])));
    d.headers
        .insert("rId9".into(), vec![Block::Paragraph(hides())]);
    d
}

#[test]
fn a_reader_of_the_document_never_sees_a_hidden_word() {
    let d = secret_everywhere();
    let out = d.without_hidden_text();
    assert_eq!(
        texts(&out.blocks),
        ["seen shown\u{FFFC}", "tail", "seen shown"],
        "the wholly hidden paragraphs are gone, the cell keeps its own"
    );
    let Block::Paragraph(first) = &out.blocks[0] else {
        panic!("a paragraph");
    };
    let InlineKind::TextBox { story, .. } = &first.inline_objects[0].kind else {
        panic!("a text box");
    };
    assert_eq!(texts(&story.body), ["seen shown"]);
    assert_eq!(texts(&out.headers["rId9"]), ["seen shown"]);
    assert!(!format!("{out:?}").contains(SECRET), "nowhere at all");
    // The model itself keeps every word.
    assert!(format!("{d:?}").contains(SECRET));
}

#[test]
fn a_container_whose_every_paragraph_is_hidden_keeps_one_empty_one() {
    let gone = || Block::Paragraph(mark_hidden(runs(&[(SECRET, true)])));
    let mut d = DocumentTree::from_blocks(vec![gone(), gone()]);
    d.blocks
        .push_back(Block::Table(one_row(vec![cell(vec![gone(), gone()])])));
    let out = d.without_hidden_text();
    assert_eq!(texts(&out.blocks), [""]);
    let Block::Table(t) = &out.blocks[0] else {
        panic!("the table stays");
    };
    assert_eq!(t.rows[0].cells[0].blocks.len(), 1);
}

#[test]
fn a_copy_leaves_hidden_text_behind() {
    let d = doc(vec![
        runs(&[("one ", false), (SECRET, true), ("two", false)]),
        mark_hidden(runs(&[(SECRET, true)])),
        runs(&[("three", false)]),
    ]);
    let all = |a: (u32, u32), b: (u32, u32)| {
        let pos = |(i, offset)| LogicalPos::new(BlockPath::top(i), offset);
        d.range_targets(&pos(a), &pos(b))
    };
    let whole = all((0, 0), (2, 5));
    assert_eq!(d.targets_plain_text(&whole), "one two\nthree");
    assert_eq!(texts(&d.slice_targets(&whole)), ["one two", "three"]);
    // From inside the hidden run, and up to inside it.
    assert_eq!(d.targets_plain_text(&all((0, 6), (0, 13))), "two");
    assert_eq!(d.targets_plain_text(&all((0, 1), (0, 6))), "ne ");
    assert_eq!(texts(&d.slice_targets(&all((0, 1), (0, 6)))), ["ne "]);
    // Nothing but hidden text: an empty copy.
    assert_eq!(d.targets_plain_text(&all((0, 4), (0, 10))), "");
    // The text a caller reads for the model's sake keeps it.
    let end = LogicalPos::new(BlockPath::top(0), 13);
    assert!(
        d.text_range(LogicalPos::new(BlockPath::top(0), 0), end)
            .contains(SECRET)
    );
}

/// Word for the web counts them (measured, issue #788: `text_count`).
#[test]
fn hidden_words_are_counted() {
    let d = doc(vec![
        runs(&[("one two ", false), ("three four", true)]),
        mark_hidden(runs(&[("five", true)])),
    ]);
    let shown = doc(vec![
        runs(&[("one two three four", false)]),
        runs(&[("five", false)]),
    ]);
    assert_eq!(d.word_count(), 5);
    assert_eq!(d.character_count(), shown.character_count());
}

#[test]
fn hiding_a_note_reference_takes_its_note_out_of_the_document_a_reader_sees() {
    // The reference sentinel is hidden with its run: its note is neither
    // shown nor numbered, until the view shows hidden text.
    let mut p = runs(&[("a", false), ("\u{FFFC}", true)]);
    let kind = InlineKind::FootnoteRef {
        id: 7,
        custom_mark_follows: false,
    };
    p.inline_objects.push(object(1, kind));
    let d = doc(vec![p]);
    let anchor = NoteAnchor {
        kind: NoteKind::Footnote,
        id: 7,
    };
    let refers = |on: bool| {
        d.note_references_under(d.hidden_text().shown(on))
            .iter()
            .any(|r| r.anchor == anchor)
    };
    assert!(refers(true) && !refers(false));
    assert!(d.note_references().is_empty());
    assert!(d.without_hidden_text().note_references().is_empty());
}

#[test]
fn a_hidden_note_reference_does_not_count_in_the_numbering() {
    let refs = |hidden: bool| {
        let mut p = runs(&[
            ("a", false),
            ("\u{FFFC}", hidden),
            ("b", false),
            ("\u{FFFC}", false),
        ]);
        for (at, id) in [(1, 7), (5, 9)] {
            let kind = InlineKind::FootnoteRef {
                id,
                custom_mark_follows: false,
            };
            p.inline_objects.push(object(at, kind));
        }
        let d = doc(vec![p]);
        let mark = |id| {
            let kind = NoteKind::Footnote;
            d.note_markers().get(&NoteAnchor { kind, id }).cloned()
        };
        (mark(7), mark(9))
    };
    assert_eq!(refs(false), (Some("1".into()), Some("2".into())));
    assert_eq!(refs(true), (None, Some("1".into())));
}

/// Whether each paragraph of `d` (by top-level index) takes a line.
fn lines(d: &DocumentTree) -> Vec<bool> {
    let h = d.hidden_text();
    (0..d.blocks.len() as u32)
        .map(BlockPath::top)
        .map(|at| h.takes_a_line(d, &at, d.paragraph_at_path(&at).unwrap()))
        .collect()
}

#[test]
fn a_hidden_paragraph_takes_a_line_only_where_its_container_shows_nothing_else() {
    let gone = || mark_hidden(runs(&[(SECRET, true)]));
    let seen = || runs(&[("seen", false)]);
    assert_eq!(
        lines(&doc(vec![gone(), seen(), gone()])),
        [false, true, false]
    );
    assert_eq!(lines(&doc(vec![gone(), gone()])), [false, true]);
    // The first section shows nothing: it keeps its last paragraph.
    let mut ends = gone();
    ends.section_end = Some(Box::default());
    let d = doc(vec![gone(), ends, gone(), seen()]);
    assert_eq!(lines(&d), [false, true, false, true]);
    // The same rule in a table cell.
    let block = Block::Paragraph;
    let mut d = doc(vec![seen()]);
    let cells = vec![
        cell(vec![block(gone()), block(gone())]),
        cell(vec![block(gone()), block(seen())]),
    ];
    d.blocks.push_back(Block::Table(one_row(cells)));
    let h = d.hidden_text();
    let takes = |col: u32, at: u32| {
        let path = BlockPath::top(1)
            .push(PathStep::Cell { row: 0, col })
            .push(PathStep::Block(at));
        h.takes_a_line(&d, &path, d.paragraph_at_path(&path).unwrap())
    };
    assert_eq!([takes(0, 0), takes(0, 1)], [false, true]);
    assert_eq!([takes(1, 0), takes(1, 1)], [false, true]);
    // What the layout collapses is exactly what takes no line.
    let Some(Block::Table(t)) = d.blocks.get(1) else {
        panic!("the table");
    };
    assert_eq!(h.collapsed(&t.rows[0].cells[0].blocks), [true, false]);
}

/// Issue #915 — a table of one column per letter of a row: `h` a hidden
/// cell, `s` one that shows, `m` a shown one that starts a merged cell, `n`
/// a hidden one that does, `c` the rest of it, `t` a cell with a table of
/// hidden rows.
fn table_of(rows: &[&str]) -> Table {
    let secret = || Block::Paragraph(mark_hidden(runs(&[(SECRET, true)])));
    let seen = || Block::Paragraph(runs(&[("seen", false)]));
    let merged = |role: VMergeRole, block: Block| {
        let mut c = cell(vec![block]);
        c.props.v_merge = role;
        c
    };
    let of = |what: char| match what {
        'h' => cell(vec![secret(), secret()]),
        'm' => merged(VMergeRole::Restart, seen()),
        'n' => merged(VMergeRole::Restart, secret()),
        'c' => merged(VMergeRole::Continue, seen()),
        't' => cell(vec![
            Block::Table(one_row(vec![cell(vec![secret()])])),
            secret(),
        ]),
        _ => cell(vec![seen()]),
    };
    Table {
        grid: vec![1000; rows[0].len()],
        rows: rows
            .iter()
            .map(|row| TableRow {
                cells: row.chars().map(of).collect(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn a_row_nothing_of_which_shows_takes_no_room() {
    let d = doc(vec![runs(&[("body", false)])]);
    let gone = |rows: &[&str]| -> String {
        let h = d.hidden_text();
        let t = table_of(rows);
        let gone = h.collapsed_rows(&t);
        for r in 0..t.rows.len() {
            assert_eq!(h.row_collapses(&t, r), gone.get(r) == Some(&true), "{r}");
        }
        gone.iter().map(|&g| if g { 'x' } else { '.' }).collect()
    };
    assert_eq!(gone(&["ss", "ss"]), "", "an ordinary table");
    assert_eq!(gone(&["ss", "hh", "ss"]), ".x.");
    assert_eq!(gone(&["hh", "ss", "hh"]), "x.x");
    assert_eq!(gone(&["ss", "hs", "ss"]), "", "one cell of the row shows");
    assert_eq!(gone(&["hh", "hh"]), "x.", "the caret keeps a place");
    assert_eq!(gone(&["ss", "th", "ss"]), ".x.", "a hidden table in it");
    // A merged cell that goes through the row, begins in it, or lies in
    // hidden rows only.
    assert_eq!(gone(&["ms", "ch", "cs"]), ".x.");
    assert_eq!(
        gone(&["ss", "nh", "cs"]),
        "",
        "the merged cell stands there"
    );
    assert_eq!(gone(&["ss", "nh", "ch", "ss"]), ".xx.");
    assert_eq!(
        gone(&["ss", "nhh", "cnh", "scs"]),
        "",
        "one keeps the other"
    );
    // The table without them, and which rows are left.
    let h = d.hidden_text();
    let (shown, rows) = h.shown_table(&table_of(&["ms", "ch", "cs"])).unwrap();
    assert_eq!((shown.rows.len(), rows), (2, vec![0, 2]));
    assert!(h.shown_table(&table_of(&["ss", "ss"])).is_none());
}

#[test]
fn the_caret_rests_in_no_row_that_takes_no_room() {
    let mut d = doc(vec![runs(&[("body", false)])]);
    let mut t = table_of(&["ss", "th", "hs"]);
    let mut outer = one_row(vec![cell(vec![Block::Table(table_of(&["hh", "ss"]))])]);
    outer.rows.push(table_of(&["t"]).rows.remove(0));
    d.blocks.push_back(Block::Table(std::mem::take(&mut t)));
    d.blocks.push_back(Block::Table(outer));
    let h = d.hidden_text();
    let takes = |steps: &[(u32, u32, u32)], top: u32| {
        let mut path = BlockPath::top(top);
        for &(row, col, at) in steps {
            path = path
                .push(PathStep::Cell { row, col })
                .push(PathStep::Block(at));
        }
        h.takes_a_line(&d, &path, d.paragraph_at_path(&path).unwrap())
    };
    assert!(takes(&[(0, 0, 0)], 1));
    assert!(!takes(&[(1, 1, 1)], 1), "the last paragraph of its cell");
    assert!(!takes(&[(1, 0, 1)], 1));
    assert!(!takes(&[(1, 0, 0), (0, 0, 0)], 1), "a table in the row");
    assert!(
        takes(&[(2, 0, 1)], 1),
        "the row shows, so its cell has a line"
    );
    // A nested table's own row, and a nested table all of whose rows hide
    // in a row that goes.
    assert!(!takes(&[(0, 0, 0), (0, 1, 1)], 2));
    assert!(takes(&[(0, 0, 0), (1, 1, 0)], 2));
    assert!(!takes(&[(1, 0, 0), (0, 0, 0)], 2));
    // Who gets the text gets the table without the row.
    let out = d.without_hidden_text();
    let rows = |at: usize| out.blocks.get(at).unwrap().as_table().unwrap().rows.len();
    assert_eq!([rows(1), rows(2)], [2, 1]);
}

#[test]
fn text_typed_beside_hidden_text_shows_in_the_formatting_of_the_visible_text() {
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let secret = SpanStyle {
        italic: Some(true),
        ..off(true)
    };
    let mut p = runs(&[("AB", false), (SECRET, true), ("CD", false)]);
    p.spans = vec![
        StyleRun {
            start: 0,
            end: 2,
            style: bold.clone(),
        },
        StyleRun {
            start: 2,
            end: 8,
            style: secret.clone(),
        },
    ];
    let mut d = doc(vec![p]);
    let typed = |d: &DocumentTree, at: u32| {
        let p = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
        d.hidden_text().typing_style(p, at, &d.char_styles)
    };
    // Both ends of the hidden run are the place after the bold `B`.
    assert_eq!((typed(&d, 2), typed(&d, 8)), (bold.clone(), bold.clone()));
    assert_eq!(typed(&d, 10), SpanStyle::default());
    // At the visible start, the formatting of the first visible character.
    let lead = StyleRun {
        start: 0,
        end: 6,
        style: secret.clone(),
    };
    let first = StyleRun {
        start: 6,
        end: 8,
        style: bold.clone(),
    };
    let mut p = runs(&[(SECRET, false), ("AB", false)]);
    p.spans = vec![lead, first];
    d.blocks[0] = Block::Paragraph(p);
    assert_eq!((typed(&d, 0), typed(&d, 6)), (bold.clone(), bold));
    // Nothing shows: the mark's formatting, shown.
    let mut p = mark_hidden(runs(&[(SECRET, true)]));
    p.mark_style = Some(Box::new(secret));
    d.blocks[0] = Block::Paragraph(p);
    let italic = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    assert_eq!(typed(&d, 3), italic);
}

#[test]
fn text_typed_under_a_style_that_hides_says_that_it_shows() {
    let mut d = doc(vec![runs(&[(SECRET, false)])]);
    d.styles
        .insert("Notes".into(), style("Notes", None, off(true)));
    let mut p = runs(&[(SECRET, false)]);
    p.style_id = Some("Notes".into());
    assert_eq!(
        d.hidden_text().typing_style(&p, 6, &d.char_styles),
        off(false)
    );
    // In a character style that hides, too: the text stays in it.
    let hush = CharacterStyle {
        id: "Hush".into(),
        run: off(true),
        ..Default::default()
    };
    d.char_styles.insert("Hush".into(), hush);
    let named = |vanish| SpanStyle {
        char_style: Some("Hush".into()),
        bold: Some(true),
        vanish,
        ..Default::default()
    };
    let mut p = runs(&[(SECRET, true)]);
    p.spans[0].style = named(None);
    p.mark_style = Some(Box::new(named(None)));
    assert_eq!(d.hidden_text().ranges(&p), [(0, 6)]);
    assert_eq!(
        d.hidden_text().typing_style(&p, 6, &d.char_styles),
        named(Some(false))
    );
    // Hidden twice is shown (ECMA-376 §17.7.3): the style's `vanish`
    // toggles the paragraph style's.
    p.style_id = Some("Notes".into());
    assert_eq!(d.hidden_text().ranges(&p), []);
}

#[test]
fn a_new_paragraph_s_mark_is_shown() {
    let top = BlockPath::top(0);
    let mark = |d: &DocumentTree| {
        let p = d.paragraph_at_path(&top).unwrap();
        (d.hidden_text().mark(p), p.mark_style.as_deref().cloned())
    };
    let d = doc(vec![mark_hidden(Paragraph::default())]);
    assert_eq!(mark(&d.with_shown_mark(&top)), (false, None));
    // The style hides it: the mark says otherwise.
    let p = Paragraph {
        style_id: Some("Notes".into()),
        ..Default::default()
    };
    let mut d = doc(vec![p]);
    d.styles
        .insert("Notes".into(), style("Notes", None, off(true)));
    assert!(mark(&d).0);
    assert_eq!(mark(&d.with_shown_mark(&top)), (false, Some(off(false))));
}

#[test]
fn hidden_text_typed_into_an_empty_paragraph_leaves_its_mark_shown() {
    let top = BlockPath::top(0);
    let mut secret = runs(&[(SECRET, true)]);
    secret.spans[0].style.bold = Some(true);
    let d = doc(vec![secret]).mark_follows_text(&top, None);
    let p = d.paragraph_at_path(&top).unwrap();
    let mark = p.mark_style.as_deref().unwrap();
    assert_eq!((mark.bold, mark.vanish), (Some(true), None));
    assert!(d.hidden_text().takes_a_line(&d, &top, p));
}

#[test]
fn a_toc_entry_and_an_outline_title_show_the_visible_heading() {
    let mut p = runs(&[("Chapter ", false), (SECRET, true), ("One", false)]);
    p.direct_overrides.outline_level = Some(0);
    let mut hidden = mark_hidden(runs(&[(SECRET, true)]));
    hidden.direct_overrides.outline_level = Some(0);
    let d = doc(vec![p.clone(), hidden]);
    assert_eq!(crate::toc::entry_text(&p, &d.hidden_text()), "Chapter One");
    let headings: Vec<String> = d
        .toc_headings(&crate::TocSwitches::default())
        .into_iter()
        .map(|h| h.text)
        .collect();
    assert_eq!(headings, ["Chapter One"]);
}
