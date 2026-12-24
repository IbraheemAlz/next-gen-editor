//! Issue #1053 — a cell merged over several rows (`<w:vMerge>`): the rows
//! are as high as their own cells ask, the last one takes what the merged
//! text needs beyond them, and a page break parts the cell without losing a
//! line of it. Lines are 12 pt high, so every number says what it measures.

use crate::table_geometry_tests::{open, pages_at, tables};
use crate::*;
use format_docx::test_fixtures::*;

const FIXED: &str = "<w:tblLayout w:type=\"fixed\"/>";
const DOWN: &str = "<w:vMerge/>";

/// A cell with `n` paragraphs of one line, `<name>1` to `<name><n>`.
fn tall_cell(tc_pr: &str, name: &str, n: usize) -> String {
    let paras: String = (1..=n).map(|i| look_para(&format!("{name}{i}"))).collect();
    format!("<w:tc><w:tcPr>{tc_pr}</w:tcPr>{paras}</w:tc>")
}

/// Three rows whose first column is one cell of `n` lines (`tc_pr` its
/// further properties), one line beside each of them; `last` are the
/// properties of the last row.
fn merged(tc_pr: &str, n: usize, last: &str) -> String {
    let start = tall_cell(&format!("<w:vMerge w:val=\"restart\"/>{tc_pr}"), "m", n);
    let rows = [
        look_row("", &[start, look_cell("", "a1")]),
        look_row("", &[look_cell(DOWN, ""), look_cell("", "a2")]),
        look_row(last, &[look_cell(DOWN, ""), look_cell("", "a3")]),
    ];
    look_table(FIXED, &[2000, 3000], &rows)
}

fn pages(body: &str) -> Vec<PageBox> {
    pages_at(&open(&table_look_docx(body, "", 15)), 1.0)
}

fn heights(t: &TableBox) -> Vec<f32> {
    t.rows.iter().map(|r| r.size.height).collect()
}

/// Where the text of the first row's first cell begins and what the cell's
/// height is.
fn first_cell(t: &TableBox) -> (f32, f32) {
    let c = &t.rows[0].cells[0];
    let p = c.content[0].as_paragraph().expect("a paragraph");
    (c.padding_top + p.origin.y, c.size.height)
}

#[test]
fn the_last_row_makes_room_for_a_merged_cell() {
    let laid = |n: usize, last: &str| tables(&pages(&merged("", n, last)))[0].clone();
    let height =
        |twips: i32, rule: &str| format!("<w:trHeight w:val=\"{twips}\" w:hRule=\"{rule}\"/>");
    assert_eq!(heights(&laid(1, "")), [12.0; 3]);
    assert_eq!(heights(&laid(3, "")), [12.0; 3]);
    assert_eq!(heights(&laid(5, "")), [12.0, 12.0, 36.0]);
    /* At least 24 pt: the text needs more. At least 48 pt: it does not. */
    assert_eq!(
        heights(&laid(5, &height(480, "atLeast"))),
        [12.0, 12.0, 36.0]
    );
    assert_eq!(
        heights(&laid(5, &height(960, "atLeast"))),
        [12.0, 12.0, 48.0]
    );
    /* An exact height is what it says; the text is cut at the cell's end. */
    let exact = laid(5, &height(240, "exact"));
    assert_eq!(heights(&exact), [12.0; 3]);
    let row = &exact.rows[0];
    assert_eq!(
        (row.clips(&row.cells[0]), row.clips(&row.cells[1])),
        (true, false)
    );
    assert!(!laid(5, "").rows[0].clips(&laid(5, "").rows[0].cells[0]));
}

/// The text of a merged cell stands in all the rows it covers.
#[test]
fn a_merged_cell_is_aligned_over_all_its_rows() {
    let at = |align: &str, n: usize| {
        let tc_pr = format!("<w:vAlign w:val=\"{align}\"/>");
        first_cell(tables(&pages(&merged(&tc_pr, n, "")))[0])
    };
    assert_eq!(at("top", 1), (0.0, 36.0));
    assert_eq!(at("center", 1), (12.0, 36.0));
    assert_eq!(at("bottom", 1), (24.0, 36.0));
    assert_eq!(at("bottom", 5), (0.0, 60.0), "it fills the cell");
}

/// Merges that overlap: each asks the last of its own rows, the upper ones
/// first.
#[test]
fn overlapping_merges_ask_their_own_last_row() {
    let restart = "<w:vMerge w:val=\"restart\"/>";
    let rows = [
        look_row("", &[tall_cell(restart, "m", 4), look_cell("", "a")]),
        look_row("", &[look_cell(DOWN, ""), tall_cell(restart, "n", 6)]),
        look_row("", &[look_cell("", "b"), look_cell(DOWN, "")]),
    ];
    let body = look_table(FIXED, &[2000, 3000], &rows);
    let t = tables(&pages(&body))[0].clone();
    /* 4 lines over rows 1-2: 12 + 36. 6 over rows 2-3: 36 + 36. */
    assert_eq!(heights(&t), [12.0, 36.0, 36.0]);
}

/// The names of the lines each page shows of the merged cell, and the rows
/// its table has there.
fn parts(pages: &[PageBox]) -> Vec<(Vec<String>, usize)> {
    let part = |t: &&TableBox| {
        let merged = t.rows.iter().map(|r| &r.cells[0]).filter(|c| shows(c));
        let names = merged.flat_map(|c| {
            let lines = c.content_offset..c.content_offset + c.content.len() as u32;
            lines.map(|i| format!("m{}", i + 1))
        });
        (names.collect(), t.rows.len())
    };
    tables(pages).iter().map(part).collect()
}

/// Whether the box shows what it holds: the cells a merge covers do not.
fn shows(cell: &TableCellBox) -> bool {
    cell.v_merge != engine::VMergeRole::Continue
}

/// A merged cell longer than a page goes on over the next ones, whatever the
/// rows beside it say, and every part of it is the model's one cell.
#[test]
fn a_page_break_loses_no_line_of_a_merged_cell() {
    let height = |rule: &str| format!("<w:trHeight w:val=\"480\" w:hRule=\"{rule}\"/>");
    for last in ["", "<w:cantSplit/>", &height("atLeast")] {
        let mut e = open(&table_look_docx(&merged("", 150, last), "", 15));
        let pages = pages_at(&e, 1.0);
        let parts = parts(&pages);
        /* 697.9 pt are 58 lines. */
        assert_eq!(
            parts
                .iter()
                .map(|(m, rows)| (m.len(), *rows))
                .collect::<Vec<_>>(),
            [(58, 3), (58, 1), (34, 1)],
            "{last}"
        );
        let shown: Vec<String> = parts.into_iter().flat_map(|(m, _)| m).collect();
        let all: Vec<String> = (1..=150).map(|i| format!("m{i}")).collect();
        assert_eq!(shown, all, "{last}");
        /* The table ends with its last line, and what follows is behind it. */
        let last_page = pages.last().unwrap();
        let t = last_page.blocks[0].as_table().unwrap();
        assert_eq!(t.size.height, 34.0 * 12.0, "{last}");

        /* A click in a later part is a click in the one cell. */
        e.layout_cfg.as_mut().unwrap().scale = 1.0;
        let geom = e.document_geometry().expect("lines");
        let cell = |l: &&LineGeom| l.path.steps.len() == 3 && l.hit_left < 100.0;
        let mapped: Vec<_> = geom
            .iter()
            .filter(cell)
            .map(|l| (l.path.steps[1], l.path.steps[2]))
            .collect();
        let want: Vec<_> = (0..150)
            .map(|idx| {
                (
                    BridgePathStep::Cell { row: 0, col: 0 },
                    BridgePathStep::Block { idx },
                )
            })
            .collect();
        assert_eq!(mapped, want, "{last}");
    }
}

/// The same with one paragraph of 150 lines, whose parts share the model's
/// block; with rows on both sides of the break; and in a PDF.
#[test]
fn a_merged_paragraph_goes_on_beside_later_rows() {
    let words = (1..=150)
        .map(|i| format!("m{i}."))
        .collect::<Vec<_>>()
        .join("</w:t><w:br/><w:t>");
    let start = look_cell("<w:vMerge w:val=\"restart\"/>", &words);
    let mut rows = vec![look_row("", &[start, tall_cell("", "a", 40)])];
    rows.extend((0..2).map(|_| look_row("", &[look_cell(DOWN, ""), tall_cell("", "b", 40)])));
    let body = look_table(FIXED, &[2000, 3000], &rows);
    let e = open(&table_look_docx(&body, "", 15));
    let laid = pages_at(&e, 1.0);
    let lines = |cell: &TableCellBox| -> usize {
        let shown = cell.content.iter().filter(|_| shows(cell));
        let paras = shown.filter_map(LayoutBlock::as_paragraph);
        paras.map(|p| p.lines.len()).sum()
    };
    let counts: Vec<Vec<[usize; 2]>> = tables(&laid)
        .iter()
        .map(|t| {
            let rows = t.rows.iter();
            rows.map(|r| [lines(&r.cells[0]), lines(&r.cells[1])])
                .collect()
        })
        .collect();
    assert_eq!(
        counts,
        [
            vec![[58, 40], [0, 18]],
            vec![[58, 22], [0, 36]],
            vec![[34, 4]],
        ]
    );
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("exports");
    };
    let text = format_pdf::test_support::extracted_text(&bytes).concat();
    for i in 1..=150 {
        assert_eq!(text.matches(&format!("m{i}.")).count(), 1, "m{i}");
    }
}

/// A group that fits a page still goes to the next one whole, and a text
/// that fits above the break leaves an empty part below it.
#[test]
fn a_short_merged_cell_stays_above_the_break() {
    let start = look_cell(
        "<w:vMerge w:val=\"restart\"/><w:vAlign w:val=\"center\"/>",
        "m",
    );
    let mut rows = vec![look_row("", &[start, tall_cell("", "a", 30)])];
    rows.extend((0..2).map(|_| look_row("", &[look_cell(DOWN, ""), tall_cell("", "b", 30)])));
    let body = look_table(FIXED, &[2000, 3000], &rows);
    let laid = pages(&body);
    let t = tables(&laid);
    assert_eq!(t.len(), 2);
    assert_eq!(
        first_cell(t[0]),
        (0.0, 58.0 * 12.0),
        "at the top of its part"
    );
    let below = &t[1].rows[0].cells[0];
    assert!(below.content.is_empty());
    assert_eq!(below.size.height, t[1].size.height);
}

/// Whatever takes room in the cell (lines, margins of its own, cells that
/// stand apart), each part of it holds its lines inside its box, and the
/// parts have them all.
#[test]
fn every_part_of_a_merged_cell_holds_its_lines() {
    let margins = "<w:tcMar><w:top w:w=\"200\" w:type=\"dxa\"/>\
         <w:bottom w:w=\"100\" w:type=\"dxa\"/></w:tcMar>";
    let borders = look_borders(24, 8);
    let spaced = format!("<w:tblCellSpacing w:w=\"40\" w:type=\"dxa\"/>{borders}");
    for look in [String::new(), borders, spaced] {
        for (tc_pr, last, header) in [
            ("", "", ""),
            (margins, "", ""),
            (margins, "<w:cantSplit/>", ""),
            ("<w:vAlign w:val=\"bottom\"/>", "", "<w:tblHeader/>"),
        ] {
            let mut body = merged(tc_pr, 150, last).replacen(FIXED, &format!("{FIXED}{look}"), 1);
            if !header.is_empty() {
                let cells = [look_cell("", "h1"), look_cell("", "h2")];
                let row = look_row(header, &cells);
                body = body.replacen("<w:tr>", &format!("{row}<w:tr>"), 1);
            }
            let laid = pages(&body);
            let label = format!("{look} {tc_pr} {last} {header}");
            assert!((3..=4).contains(&laid.len()), "{} {label}", laid.len());
            let mut lines = 0;
            for (n, t) in tables(&laid).into_iter().enumerate() {
                assert!(t.size.height <= 697.95, "{} {label}", t.size.height);
                if !header.is_empty() {
                    assert!(t.rows[0].header, "{label}");
                }
                for row in &t.rows {
                    let c = &row.cells[0];
                    let room = c.size.height - c.padding_top - c.padding_bottom;
                    let used = layout::stacked_height(&c.content);
                    assert!(
                        !shows(c) || used <= room + 0.02,
                        "{n}: {used} > {room} {label}"
                    );
                    lines += if shows(c) && !row.header {
                        c.content.len()
                    } else {
                        0
                    };
                }
            }
            assert_eq!(lines, 150, "{label}");
        }
    }
}

fn footnote(id: i32, body: Vec<engine::Block>) -> engine::NoteStory {
    engine::NoteStory {
        id,
        kind: engine::NoteKind::Footnote,
        note_type: engine::NoteType::Normal,
        body,
        source_xml: None,
        dirty: false,
    }
}

/// Put a reference to footnote `id` behind the text of `p`.
fn refer(p: &mut engine::Paragraph, id: u32) {
    let at = p.text.len() as u32;
    p.splice_text(at, 0, "\u{FFFC}");
    p.inline_objects.push(engine::InlineObject {
        at,
        kind: engine::InlineKind::FootnoteRef {
            id,
            custom_mark_follows: false,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
    });
}

/// A table in a footnote that goes on over the page: every part says in the
/// PDF what it shows.
#[test]
fn a_table_in_a_note_reads_right_in_a_pdf_on_every_page() {
    let restart = "<w:vMerge w:val=\"restart\"/>";
    for merge in [true, false] {
        let rows: Vec<String> = (1..=90)
            .map(|i| {
                let first = match (merge, i) {
                    (true, 1) => tall_cell(restart, "m.", 90),
                    (true, _) => look_cell(DOWN, ""),
                    _ => look_cell("", &format!("m.{i}")),
                };
                look_row("", &[first, look_cell("", &format!("a.{i}"))])
            })
            .collect();
        let bytes = table_look_docx(&look_table(FIXED, &[2000, 3000], &rows), "", 15);
        let mut e = open(&bytes);
        let mut doc = e.undo.current().clone();
        let table = doc.blocks[0].clone();
        let mut text = engine::Paragraph::default();
        text.splice_text(0, 0, "body");
        refer(&mut text, 1);
        doc.blocks[0] = engine::Block::Paragraph(text);
        doc.footnote_stories.insert(1, footnote(1, vec![table]));
        e.undo.push(doc);
        let pages = pages_at(&e, 1.0);
        assert!(pages.len() >= 2 && !pages[1].footnotes.entries.is_empty());
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A1b) else {
            panic!("exports");
        };
        let text = format_pdf::test_support::extracted_text(&bytes).concat();
        for name in ["m.", "a."] {
            let mut read: Vec<u32> = text
                .split(name)
                .skip(1)
                .map(|rest| rest.split(|c: char| !c.is_ascii_digit()).next().unwrap())
                .map(|digits| digits.parse().expect("a number"))
                .collect();
            read.sort_unstable();
            assert_eq!(read, (1..=90).collect::<Vec<_>>(), "{name} {merge}");
        }
    }
}

/// The notes of a merged cell stand on the pages of their references.
#[test]
fn notes_follow_the_text_of_a_merged_cell() {
    let mut e = open(&table_look_docx(&merged("", 150, ""), "", 15));
    let mut doc = e.undo.current().clone();
    let engine::Block::Table(t) = doc.blocks.get_mut(0).unwrap() else {
        panic!("a table");
    };
    for (id, line) in [(1u32, 10usize), (2, 100)] {
        let engine::Block::Paragraph(p) = &mut t.rows[0].cells[0].blocks[line] else {
            panic!("a paragraph");
        };
        refer(p, id);
        let mut note = engine::Paragraph::default();
        note.splice_text(0, 0, &format!("note {id}"));
        let body = vec![engine::Block::Paragraph(note)];
        doc.footnote_stories
            .insert(id as i32, footnote(id as i32, body));
    }
    e.undo.push(doc);
    let laid = pages_at(&e, 1.0);
    let notes: Vec<Vec<u32>> = laid
        .iter()
        .map(|p| p.footnotes.entries.iter().map(|n| n.id).collect())
        .collect();
    assert_eq!(notes, [vec![1], vec![2], vec![]]);
    let shown: Vec<String> = parts(&laid).into_iter().flat_map(|(m, _)| m).collect();
    assert_eq!(
        shown,
        (1..=150).map(|i| format!("m{i}")).collect::<Vec<_>>()
    );
}
