//! Issues #156 / #159 / #168 — where a table breaks at the end of a page: rows
//! that keep with the next one go on together, rows that a merged cell ties
//! together do not have to, and a table in a cell goes on like any other.
//! Lines are 12 pt high and a page has 58 of them.

use crate::story_tab_tests::apply;
use crate::table_geometry_tests::{open, pages_at, tables};
use crate::*;
use format_docx::test_fixtures::*;

const DOWN: &str = "<w:vMerge/>";

/// Rows of one line, the first cell of each saying which one it is; those
/// `keep`ing say "Keep with next" on their first paragraph.
fn rows(n: usize, keep: impl Fn(usize) -> bool) -> Vec<String> {
    (0..n)
        .map(|r| {
            let first = look_cell("", &format!("r{r}"));
            let first = match keep(r) {
                true => first.replacen("<w:p>", "<w:p><w:pPr><w:keepNext/></w:pPr>", 1),
                false => first,
            };
            look_row("", &[first, look_cell("", "b")])
        })
        .collect()
}

/// `lines` paragraphs and then a table of `rows`.
fn body(lines: usize, rows: &[String]) -> String {
    let above: String = (0..lines)
        .map(|i| look_para(&format!("line {i}")))
        .collect();
    let fixed = "<w:tblLayout w:type=\"fixed\"/>";
    format!("{above}{}", look_table(fixed, &[2000, 3000], rows))
}

/// How many glyphs the cell shows.
fn glyphs(cell: &TableCellBox) -> usize {
    let shown = cell.content.iter().filter_map(LayoutBlock::as_paragraph);
    let runs = shown.flat_map(|p| p.lines.iter().flat_map(|l| &l.runs));
    runs.map(|r| r.glyphs.len()).sum()
}

/// The rows of the table on each page, by their number in the model.
fn rows_of_pages(body: &str) -> Vec<Vec<u32>> {
    let laid = pages_at(&open(&table_look_docx(body, "", 15)), 1.0);
    laid.iter()
        .map(|page| {
            let tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
            let rows = tables.flat_map(|t| &t.rows).filter(|r| !r.repeated);
            rows.map(|r| r.source_row).collect()
        })
        .collect()
}

/// The usual way to keep a small table on one page: "Keep with next" on all of
/// its rows but the last.
#[test]
fn a_table_whose_rows_keep_with_the_next_goes_on_whole() {
    let loose = rows_of_pages(&body(56, &rows(4, |_| false)));
    assert_eq!(loose, [vec![0, 1], vec![2, 3]]);
    let kept = rows_of_pages(&body(56, &rows(4, |r| r < 3)));
    assert_eq!(kept, [vec![], vec![0, 1, 2, 3]]);
}

/// The rows in front of the break that keep with the next one go along, the
/// others stay.
#[test]
fn the_last_rows_of_a_page_go_on_with_the_one_they_keep_with() {
    /* Rows 0 to 57 fit the first page. */
    let kept = rows_of_pages(&body(0, &rows(80, |r| (55..60).contains(&r))));
    assert_eq!(kept, [Vec::from_iter(0..55), Vec::from_iter(55..80)]);
    let heading = rows_of_pages(&body(0, &rows(80, |r| r == 57)));
    assert_eq!(heading, [Vec::from_iter(0..57), Vec::from_iter(57..80)]);
    /* The one that ends the page keeps with nobody. */
    let above = rows_of_pages(&body(0, &rows(80, |r| r == 56)));
    assert_eq!(above, [Vec::from_iter(0..58), Vec::from_iter(58..80)]);
}

/// More rows than a page holds cannot stay together: they break like others,
/// also where they wait outside the flow (issue #796).
#[test]
fn more_kept_rows_than_a_page_holds_break_like_others() {
    for n in [70, 200] {
        let loose = rows_of_pages(&body(3, &rows(n, |_| false)));
        assert_eq!(rows_of_pages(&body(3, &rows(n, |_| true))), loose, "{n}");
        assert_eq!(rows_of_pages(&body(3, &rows(n, |r| r > 2))), loose, "{n}");
    }
}

/// `n` rows of one line in groups of `tied`, the first cell of a group merged
/// over all its rows; `look` are its further properties.
fn groups(n: usize, tied: usize, look: &str) -> Vec<String> {
    (0..n)
        .map(|r| {
            let first = match r % tied {
                0 => look_cell(
                    &format!("<w:vMerge w:val=\"restart\"/>{look}"),
                    &format!("group {}", r / tied),
                ),
                _ => look_cell(DOWN, ""),
            };
            look_row("", &[first, look_cell("", &format!("r{r}"))])
        })
        .collect()
}

/// Word breaks between the rows of a merged cell as between any others: the
/// page is filled, the cell goes on on the next one.
#[test]
fn a_page_break_goes_between_the_rows_of_a_merged_cell() {
    let body = body(0, &groups(80, 10, ""));
    assert_eq!(
        rows_of_pages(&body),
        [Vec::from_iter(0..58), Vec::from_iter(58..80)]
    );
    let laid = pages_at(&open(&table_look_docx(&body, "", 15)), 1.0);
    let parts = tables(&laid);
    /* Rows 50 to 57 and 58, 59 of the group: its name stands once, above. */
    let above = &parts[0].rows[50].cells[0];
    let below = &parts[1].rows[0].cells[0];
    assert_eq!((above.size.height, below.size.height), (96.0, 24.0));
    assert!(glyphs(above) > 0);
    assert_eq!(glyphs(below), 0);
    assert_eq!(below.content_of, Some((50, 0)));
}

/// A group whose name has no line above the break goes on whole, and so does
/// one whose rows keep with the next ones.
#[test]
fn a_group_goes_on_whole_where_it_cannot_begin() {
    /* One row of the group of rows 57 to 59 would fit. */
    let name = |high: u32| {
        let mut rows = groups(60, 3, "");
        let line = format!("<w:spacing w:line=\"{high}\" w:lineRule=\"exact\"/>");
        rows[57] = rows[57].replacen("<w:p>", &format!("<w:p><w:pPr>{line}</w:pPr>"), 1);
        rows_of_pages(&body(0, &rows))
    };
    assert_eq!(name(240)[0], Vec::from_iter(0..58));
    assert_eq!(name(480)[0], Vec::from_iter(0..57));
    let mut rows = groups(60, 3, "");
    for row in &mut rows[57..59] {
        *row = row.replace("<w:p>", "<w:p><w:pPr><w:keepNext/></w:pPr>");
    }
    assert_eq!(rows_of_pages(&body(0, &rows))[0], Vec::from_iter(0..57));
}

/// Each line of a table stands on one page, whatever is merged and whatever
/// keeps with the next row.
#[test]
fn no_line_is_lost_or_doubled() {
    for tied in [2, 7, 30, 75] {
        for lines in [0, 20, 57] {
            let mut rows = groups(150, tied, "");
            for (r, row) in rows.iter_mut().enumerate() {
                if r % 5 < 2 {
                    *row = row.replace("<w:p>", "<w:p><w:pPr><w:keepNext/></w:pPr>");
                }
            }
            let pages = rows_of_pages(&body(lines, &rows));
            let all: Vec<u32> = pages.concat();
            assert_eq!(all, Vec::from_iter(0..150), "{tied} {lines}");
        }
    }
}

/// How many glyphs of `t`, which stands at `y`, end above `bottom`.
pub(super) fn glyphs_above(t: &TableBox, y: f32, bottom: f32) -> usize {
    let mut n = 0;
    for row in &t.rows {
        for cell in &row.cells {
            let top = y + row.origin.y + cell.origin.y + cell.padding_top;
            for block in &cell.content {
                let top = top + block.origin().y;
                n += match block {
                    LayoutBlock::Paragraph(p) => {
                        let lines = p.lines.iter();
                        lines
                            .filter(|l| top + l.origin.y + l.height <= bottom + 0.5)
                            .flat_map(|l| &l.runs)
                            .map(|r| r.glyphs.len())
                            .sum()
                    }
                    LayoutBlock::Table(t) => glyphs_above(t, top, bottom),
                };
            }
        }
    }
    n
}

/// A table of `rows` rows, `depth` levels deep: at the innermost one a cell
/// has `lines` paragraphs of one letter. Its letters are counted in `total`.
fn deep_table(depth: usize, rows: usize, lines: usize, total: &mut usize) -> String {
    let rows: Vec<String> = (0..rows)
        .map(|_| {
            let content = match depth {
                0 => {
                    *total += lines;
                    look_para("n").repeat(lines)
                }
                _ => deep_table(depth - 1, 3, lines, total),
            };
            look_row("", &[format!("<w:tc><w:tcPr/>{content}</w:tc>")])
        })
        .collect();
    look_table("", &[4000], &rows)
}

/// Issue #159 — a table inside a cell goes on on the next page like any other
/// one; what had no room on its page was cut off.
#[test]
fn a_table_inside_a_cell_goes_on_on_the_next_page() {
    let inner = look_table("", &[2000, 2000], &rows(100, |_| false));
    let cell = format!("<w:tc><w:tcPr/>{inner}</w:tc>");
    let outer = look_table("", &[9000], &[look_row("", &[cell])]);
    let laid = pages_at(&open(&table_look_docx(&outer, "", 15)), 1.0);
    let parts: Vec<Vec<u32>> = tables(&laid)
        .iter()
        .map(|t| {
            let cell = &t.rows[0].cells[0];
            let nested = cell.content.iter().filter_map(LayoutBlock::as_table);
            nested.flat_map(|t| &t.rows).map(|r| r.source_row).collect()
        })
        .collect();
    assert_eq!(parts, [Vec::from_iter(0..58), Vec::from_iter(58..100)]);
}

/// Every letter of tables in tables stands between the margins of some page,
/// once.
#[test]
fn tables_in_tables_lose_nothing_at_a_page_end() {
    for (depth, rows, lines) in [
        (1, 1, 30),
        (1, 40, 1),
        (1, 7, 25),
        (2, 1, 40),
        (2, 12, 3),
        (3, 2, 20),
    ] {
        let mut letters = 0;
        let table = deep_table(depth, rows, lines, &mut letters);
        for above in [0, 31, 57] {
            let body = format!("{}{table}", look_para("line").repeat(above));
            let laid = pages_at(&open(&table_look_docx(&body, "", 15)), 1.0);
            let shown = laid.iter().map(|page| {
                let tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
                let at = |t: &TableBox| page.margins.top + t.origin.y;
                tables
                    .map(|t| glyphs_above(t, at(t), page.body_bottom()))
                    .sum::<usize>()
            });
            assert_eq!(
                shown.sum::<usize>(),
                letters,
                "{depth} {rows} {lines} {above}"
            );
        }
    }
}

/// `rows` from the top of the page, then `below`, a paragraph. Of each page the
/// rows by their number and the lines of text.
fn rows_and_text(rows: &[String], below: &str) -> Vec<(Vec<u32>, usize)> {
    let table = body(0, rows);
    /* Without the empty paragraph `look_table` puts behind it. */
    let table = table.strip_suffix("<w:p/>").expect("a paragraph");
    let body = format!("{table}{below}");
    let laid = pages_at(&open(&table_look_docx(&body, "", 15)), 1.0);
    laid.iter()
        .map(|page| {
            let tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
            let rows = tables.flat_map(|t| &t.rows).filter(|r| !r.repeated);
            let text = page.blocks.iter().filter_map(LayoutBlock::as_paragraph);
            (
                rows.map(|r| r.source_row).collect(),
                text.map(|p| p.lines.len()).sum(),
            )
        })
        .collect()
}

/// Issue #1310 — "Source: ..." below a table does not go to the next page alone
/// where the last row says "Keep with next": the row, or all that say so, go
/// along.
#[test]
fn the_last_row_goes_on_with_the_text_below_the_table() {
    let source = look_para("Source: the office");
    /* 58 rows fill the page. */
    let page = |kept: usize| rows_and_text(&rows(58, |r| r + kept >= 58), &source);
    assert_eq!(page(0), [(Vec::from_iter(0..58), 0), (vec![], 1)]);
    assert_eq!(page(1), [(Vec::from_iter(0..57), 0), (vec![57], 1)]);
    assert_eq!(
        page(4),
        [(Vec::from_iter(0..54), 0), (vec![54, 55, 56, 57], 1)]
    );
    /* No page holds 58 rows and the line below them: they break like others. */
    assert_eq!(page(58), page(0));
}

/// The heading row stands over the rows that went along.
#[test]
fn the_row_that_goes_on_has_its_heading_row() {
    let mut rows = rows(58, |r| r == 57);
    let heading = [look_cell("", "head"), look_cell("", "b")];
    rows[0] = look_row("<w:tblHeader/>", &heading);
    let body = format!("{}{}", body(0, &rows), look_para("Source: the office"));
    let laid = pages_at(&open(&table_look_docx(&body, "", 15)), 1.0);
    let parts = tables(&laid);
    let rows = |t: &TableBox| t.rows.iter().map(|r| r.source_row).collect::<Vec<_>>();
    assert_eq!(rows(parts[1]), [0, 57]);
    assert!(parts[1].rows[0].repeated);
    let below = laid[1].blocks.last().and_then(LayoutBlock::as_paragraph);
    assert!(below.is_some_and(|p| p.origin.y >= parts[1].size.height - 0.01));
}

/// A cell with a paragraph for each of `paras`: so many lines, a line break at
/// the end of each, and its look.
fn cell_of_paragraphs(paras: &[(usize, &str)]) -> String {
    let para = |&(n, look): &(usize, &str)| {
        let lines = vec!["a"; n].join("</w:t><w:br/><w:t>");
        look_para(&lines).replacen("<w:p>", &format!("<w:p><w:pPr>{look}</w:pPr>"), 1)
    };
    let paras: String = paras.iter().map(para).collect();
    format!("<w:tc><w:tcPr/>{paras}</w:tc>")
}

/// A cell with one paragraph of `n` lines.
fn cell_of_lines(n: usize, look: &str) -> String {
    cell_of_paragraphs(&[(n, look)])
}

/// `above` lines of text, then a row with a cell for each of `cells`, of so many
/// lines. How many lines of each cell stand on each page.
fn lines_of_cells(above: usize, cells: &[usize], look: &str) -> Vec<Vec<usize>> {
    let cells: Vec<String> = cells.iter().map(|&n| cell_of_lines(n, look)).collect();
    lines_on_pages(&open_rows(above, &[look_row("", &cells)]))
}

/// `above` lines of text and then a table of `rows`.
fn open_rows(above: usize, rows: &[String]) -> Engine {
    open(&table_look_docx(&body(above, rows), "", 15))
}

/// How many lines of each cell stand on each page.
fn lines_on_pages(e: &Engine) -> Vec<Vec<usize>> {
    let laid = pages_at(e, 1.0);
    let lines = |c: &TableCellBox| {
        let text = c.content.iter().filter_map(LayoutBlock::as_paragraph);
        text.map(|p| p.lines.len()).sum()
    };
    let on = |page: &PageBox| {
        let tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
        let cells = tables.flat_map(|t| &t.rows).flat_map(|r| &r.cells);
        cells.map(lines).collect()
    };
    laid.iter().map(on).collect()
}

/// Issue #172 — widow and orphan control holds in a cell. The first two are
/// rows of Word's own page: one cell that cannot leave two lines on each side
/// of the break holds the whole row back.
#[test]
fn a_page_leaves_two_lines_of_a_cells_paragraph_on_each_side() {
    let parts = |room: usize, cells: &[usize]| lines_of_cells(58 - room, cells, "");
    assert_eq!(parts(1, &[5, 4]), [vec![], vec![5, 4]]);
    assert_eq!(parts(2, &[4, 3]), [vec![], vec![4, 3]]);
    assert_eq!(parts(2, &[5, 4]), [[2, 2], [3, 2]]);
    /* The last line takes the one above it along. */
    assert_eq!(parts(4, &[5, 5]), [[3, 3], [2, 2]]);
    /* A paragraph that says no is cut at any line. */
    let off = |room: usize, cells: &[usize]| {
        lines_of_cells(58 - room, cells, "<w:widowControl w:val=\"0\"/>")
    };
    assert_eq!(off(1, &[5, 4]), [[1, 1], [4, 3]]);
    assert_eq!(off(4, &[5, 5]), [[4, 4], [1, 1]]);
}

/// Issue #1450 — "Keep lines together" in a cell. The rows are the eight of
/// Word's own page, whose pages have 8 lines: the paragraph goes on whole, what
/// stands above it stays, and a cell that could keep nothing takes the row along.
#[test]
fn a_kept_paragraph_in_a_cell_goes_on_whole() {
    const NO: &str = "<w:widowControl w:val=\"0\"/>";
    const KEPT: &str = "<w:keepLines/><w:widowControl w:val=\"0\"/>";
    let plain = |n: usize| cell_of_paragraphs(&vec![(1, NO); n]);
    let kept = |n: usize| cell_of_paragraphs(&[(n, KEPT)]);
    let parts = |room: usize, rows: &[[String; 2]]| {
        let rows: Vec<String> = rows.iter().map(|cells| look_row("", cells)).collect();
        lines_on_pages(&open_rows(58 - room, &rows))
    };
    assert_eq!(parts(3, &[[kept(6), plain(6)]]), [vec![], vec![6, 6]]);
    assert_eq!(parts(3, &[[kept(6), plain(1)]]), [vec![], vec![6, 1]]);
    let not_kept = cell_of_paragraphs(&[(6, NO)]);
    assert_eq!(parts(3, &[[not_kept, plain(6)]]), [[3, 3], [3, 3]]);
    let below_two = cell_of_paragraphs(&[(1, NO), (1, NO), (6, KEPT)]);
    assert_eq!(parts(4, &[[below_two, plain(8)]]), [[2, 4], [6, 4]]);
    /* Longer than a page: the row begins on a new one. */
    let long = parts(3, &[[kept(70), plain(1)]]);
    assert_eq!(long, [vec![], vec![58, 1], vec![12, 0]]);
    assert_eq!(parts(5, &[[kept(4), kept(6)]]), [vec![], vec![4, 6]]);
    let second = [[plain(1), plain(1)], [kept(6), plain(6)]];
    assert_eq!(parts(4, &second), [[1, 1], [6, 6]]);
    let then_plain = cell_of_paragraphs(&[(2, KEPT), (1, NO), (1, NO), (1, NO), (1, NO)]);
    assert_eq!(parts(3, &[[then_plain, plain(6)]]), [[3, 3], [3, 3]]);
}

/// Issue #1450 — ticked in the Paragraph dialog the setting moves the row at
/// once, and Undo brings it back: no layout of the table from before is taken.
#[test]
fn a_paragraph_kept_later_moves_its_row() {
    use bridge::{ParagraphPropertiesPatch, ParagraphValues};
    let six = || cell_of_lines(6, "<w:widowControl w:val=\"0\"/>");
    let mut e = open_rows(55, &[look_row("", &[six(), six()])]);
    let cut = [[3, 3], [3, 3]];
    assert_eq!(lines_on_pages(&e), cut);
    let steps = vec![
        BridgePathStep::Block { idx: 55 },
        BridgePathStep::Cell { row: 0, col: 1 },
        BridgePathStep::Block { idx: 0 },
    ];
    let at = BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset: 0,
    };
    let keep = Command::SetParagraphProperties {
        range: Some(BridgeLogicalRange {
            start: at.clone(),
            end: at,
        }),
        patch: ParagraphPropertiesPatch {
            set: ParagraphValues {
                keep_lines: Some(true),
                ..Default::default()
            },
            from_style: Vec::new(),
        },
    };
    let answer = apply(&mut e, keep);
    assert!(!matches!(answer, Event::Error { .. }), "{answer:?}");
    assert_eq!(lines_on_pages(&e), [vec![], vec![6, 6]]);
    apply(&mut e, Command::Undo);
    assert_eq!(lines_on_pages(&e), cut);
}

/// Issue #1357 — a row "at least" so high keeps its height where a page break
/// cuts it: the part below has what the one above left of it. Not measured in
/// Word.
#[test]
fn the_rest_of_a_cut_row_keeps_what_is_left_of_its_height() {
    let laid = |look: &str, rows: &[String]| {
        let above: String = (0..48).map(|_| look_para("above")).collect();
        let look = format!("<w:tblLayout w:type=\"fixed\"/>{look}");
        let body = format!("{above}{}", look_table(&look, &[3000], rows));
        pages_at(&open(&table_look_docx(&body, "", 15)), 1.0)
    };
    /* The lines above and below a part come on top of the height it states. */
    let heights = |look: &str, rows: &[String]| -> Vec<f32> {
        let laid = laid(look, rows);
        let rows = tables(&laid).into_iter().flat_map(|t| &t.rows);
        rows.map(|r| r.own_height().round()).collect()
    };
    let row = |height: &str, lines: usize| look_row(height, &[cell_of_lines(lines, "")]);
    let at_least = |points: usize| format!("<w:trHeight w:val=\"{}\"/>", points * 20);
    /* 20 lines, 240 pt; ten of them have room on the first page. */
    assert_eq!(heights("", &[row("", 20)]), [120.0, 120.0]);
    assert_eq!(heights("", &[row(&at_least(300), 20)]), [120.0, 180.0]);
    /* The text asks for more than the row does. */
    assert_eq!(heights("", &[row(&at_least(200), 20)]), [120.0, 120.0]);
    /* Over three pages, and under a copy of the heading row. */
    let over_three = [row(&at_least(1500), 100)];
    assert_eq!(heights("", &over_three), [120.0, 696.0, 684.0]);
    let headed = [row("<w:tblHeader/>", 1), row(&at_least(300), 20)];
    assert_eq!(heights("", &headed), [12.0, 108.0, 12.0, 192.0]);
    /* Lines of 3 pt around it leave room for nine of the ten. */
    let line = |side: &str| format!("<w:{side} w:val=\"single\" w:sz=\"24\"/>");
    let sides = ["top", "left", "bottom", "right"].map(line).concat();
    let framed = format!("<w:tblBorders>{sides}</w:tblBorders>");
    assert_eq!(heights(&framed, &[row(&at_least(300), 20)]), [108.0, 192.0]);
    /* Cells that stand apart have their space around them in every part. */
    let apart = format!("{framed}<w:tblCellSpacing w:w=\"60\" w:type=\"dxa\"/>");
    assert_eq!(heights(&apart, &[row(&at_least(300), 20)]), [96.0, 204.0]);
    /* An exact height is never cut. */
    let exact = "<w:trHeight w:val=\"6000\" w:hRule=\"exact\"/>";
    assert_eq!(heights("", &[row(exact, 20)]), [300.0]);
    /* The text behind the table stands below the whole of it. */
    let laid = laid("", &[row(&at_least(300), 20)]);
    let behind = laid[1].blocks.last().and_then(LayoutBlock::as_paragraph);
    assert_eq!(behind.map(|p| p.origin.y.round()), Some(180.0));
}

/// Issue #1357 — a row whose text ends on the page and whose height does not:
/// it goes on whole, and one that is higher than any page ends with its page.
#[test]
fn a_row_too_high_for_the_page_shows_no_empty_part() {
    let rows_at = |above: usize, points: usize| -> Vec<Vec<f32>> {
        let height = format!("<w:trHeight w:val=\"{}\"/>", points * 20);
        let body = body(above, &[look_row(&height, &[cell_of_lines(4, "")])]);
        let (laid, ..) = open(&table_look_docx(&body, "", 15))
            .build_pages(1.0, false, None)
            .expect("lays out");
        let on = |page: &PageBox| {
            let tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
            let rows = tables.flat_map(|t| &t.rows);
            rows.map(|r| r.size.height.round()).collect()
        };
        laid.iter().map(on).collect()
    };
    assert_eq!(rows_at(48, 300), [vec![], vec![300.0]]);
    let high = rows_at(48, 1500);
    assert!(high[0].is_empty() && high[1].len() == 1, "{high:?}");
    assert!((690.0..=698.0).contains(&high[1][0]), "{high:?}");
    assert!(high[2..].iter().all(Vec::is_empty), "{high:?}");
}
