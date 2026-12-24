//! Issue #1061 — turned text, text that may not wrap and text that fills its
//! cell, laid out through the real reader.

use super::*;
use engine::TextTurn;

/// A text area of 450 pt.
const PAGE: &str = r#"<w:sectPr><w:pgSz w:w="11880" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#;
/// No margins in the cells and no borders: what is measured is the text.
const PLAIN: &str = r#"<w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar>"#;

pub(crate) fn open(body: &str) -> Engine {
    let docx = format_docx::test_fixtures::docx_with_body(&format!("{body}{PAGE}"));
    crate::tests::test_engine_with_doc(format_docx::read_docx(&docx).expect("read").document)
}

pub(super) fn laid(tbl_pr: &str, grid: &[u32], rows: &str) -> TableBox {
    let columns: String = grid
        .iter()
        .map(|w| format!(r#"<w:gridCol w:w="{w}"/>"#))
        .collect();
    let e = open(&format!(
        "<w:tbl><w:tblPr>{tbl_pr}{PLAIN}</w:tblPr><w:tblGrid>{columns}</w:tblGrid>{rows}</w:tbl><w:p/>"
    ));
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let mut tables = pages[0].blocks.iter().filter_map(LayoutBlock::as_table);
    tables.next_back().expect("a table").clone()
}

fn cell(tc_pr: &str, text: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr>{tc_pr}</w:tcPr><w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p></w:tc>"#
    )
}

fn row(tr_pr: &str, cells: &str) -> String {
    format!("<w:tr><w:trPr>{tr_pr}</w:trPr>{cells}</w:tr>")
}

fn lines(cell: &TableCellBox) -> usize {
    let paragraphs = cell.content.iter().filter_map(LayoutBlock::as_paragraph);
    paragraphs.map(|p| p.lines.len()).sum()
}

fn width_of(cell: &TableCellBox) -> f32 {
    let paragraphs = cell.content.iter().filter_map(LayoutBlock::as_paragraph);
    let widths = paragraphs.flat_map(|p| p.lines.iter().map(|l| l.width));
    widths.fold(0.0, f32::max)
}

const FIXED: &str = r#"<w:tblLayout w:type="fixed"/>"#;
const FILLER: &str = "<w:p><w:r><w:t>line</w:t></w:r></w:p>";

/// How many of [`FILLER`] leave about `room` points of a page's 698.
fn lines_before(room: f32) -> usize {
    let e = open(&FILLER.repeat(3));
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let step = pages[0].blocks[1].origin().y - pages[0].blocks[0].origin().y;
    ((698.0 - room) / step).floor() as usize
}

/// A row grows until the lines of its turned text stand side by side in the
/// column: a wide one takes several, a narrow one the whole text in one.
#[test]
fn a_row_is_as_high_as_its_turned_text_needs() {
    let up = r#"<w:textDirection w:val="btLr"/>"#;
    let text = "Quarterly results of the northern region";
    let at = |width: u32| {
        let t = laid(
            FIXED,
            &[width, 2000],
            &row("", &format!("{}{}", cell(up, text), cell("", "x"))),
        );
        let row = &t.rows[0];
        let c = &row.cells[0];
        assert_eq!(c.turn.map(|t| t.way), Some(TextTurn::Up));
        assert!(
            (c.content_height() - row.size.height).abs() < 0.6,
            "it fills the row"
        );
        assert!(
            layout::stacked_height(&c.content) <= c.inner_width() + 0.1 || lines(c) == 1,
            "its lines stand side by side in the column"
        );
        (row.size.height, lines(c))
    };
    let (narrow, one) = at(300);
    let (wide, many) = at(1600);
    assert_eq!(one, 1, "a narrow column has room for one line");
    assert!(
        many >= 3 && wide < narrow / 2.0,
        "{many} lines, {wide} against {narrow}"
    );
}

/// An exact height is the length of the lines; a higher neighbour gives them
/// its height; a merged cell has the height of all its rows.
#[test]
fn turned_text_uses_the_height_its_row_has() {
    let down = r#"<w:textDirection w:val="tbRl"/>"#;
    let exact = r#"<w:trHeight w:val="1200" w:hRule="exact"/>"#;
    let t = laid(
        FIXED,
        &[1000],
        &row(exact, &cell(down, "one two three four five six")),
    );
    let c = &t.rows[0].cells[0];
    assert_eq!(c.turn.map(|t| t.way), Some(TextTurn::Down));
    assert!(
        (c.content_height() - 60.0).abs() < 0.1,
        "{}",
        c.content_height()
    );
    assert!(lines(c) > 1 && width_of(c) <= 60.0);

    let least = r#"<w:trHeight w:val="3000" w:hRule="atLeast"/>"#;
    let t = laid(
        FIXED,
        &[1000],
        &row(least, &cell(down, "one two three four five six")),
    );
    assert_eq!(lines(&t.rows[0].cells[0]), 1, "150 pt hold it in one line");

    let merged = |v: &str, text: &str| cell(&format!(r#"<w:vMerge w:val="{v}"/>{down}"#), text);
    let rows: String = (0..3)
        .map(|i| {
            let (v, text) = if i == 0 {
                ("restart", "one two three")
            } else {
                ("continue", "")
            };
            row(least, &format!("{}{}", merged(v, text), cell("", "x")))
        })
        .collect();
    let t = laid(FIXED, &[1000, 1000], &rows);
    let c = &t.rows[0].cells[0];
    assert!(
        (c.content_height() - 450.0).abs() < 1.0,
        "{}",
        c.content_height()
    );
    assert_eq!(
        t.rows[1].cells[0].turn, None,
        "the cell the merge goes on through shows nothing"
    );
}

/// `<w:vAlign>` moves turned lines across the cell.
#[test]
fn turned_lines_are_aligned_across_the_cell() {
    let at = |v: &str| {
        let pr = format!(r#"<w:textDirection w:val="btLr"/><w:vAlign w:val="{v}"/>"#);
        let t = laid(FIXED, &[2000], &row("", &cell(&pr, "word")));
        t.rows[0].cells[0].content[0].origin().y
    };
    let line = at("center") * 2.0;
    assert_eq!(at("top"), 0.0);
    assert!(at("center") > 20.0 && (at("bottom") - line).abs() < 0.1);
}

/// A column that follows its content asks for the thickness of turned lines,
/// not for the length of their words.
#[test]
fn a_turned_head_does_not_widen_its_column() {
    let turned = cell(r#"<w:textDirection w:val="btLr"/>"#, "Internationalisation");
    let upright = cell("", "Internationalisation");
    let first = |c: &str| {
        let rows = row(
            "",
            &format!("{c}{}", cell("", "a longer text that takes what is left")),
        );
        laid("", &[600, 8400], &rows).columns[0]
    };
    let (up, across) = (first(&turned), first(&upright));
    assert!(up < 40.0 && across > 90.0, "{up} against {across}");
}

/// `<w:noWrap/>`: the column grows with the line while the table has the
/// room, and lets it wrap when it has not. A stated width stands until the
/// others have given what they can. A fixed table knows nothing of it.
#[test]
fn text_that_may_not_wrap_widens_its_column() {
    let auto = r#"<w:tcW w:w="0" w:type="auto"/>"#;
    let long = "a longer text that takes everything that is left in the row ";
    let first = |tc_pr: &str, text: &str, tbl_pr: &str| {
        let own = format!(r#"<w:tcW w:w="1000" w:type="dxa"/>{tc_pr}"#);
        let own = if tc_pr.starts_with("<w:tcW") {
            tc_pr.to_string()
        } else {
            own
        };
        let rest = cell(auto, &long.repeat(6));
        let t = laid(
            tbl_pr,
            &[1000, 8000],
            &row("", &format!("{}{rest}", cell(&own, text))),
        );
        let c = &t.rows[0].cells[0];
        (t.columns[0], lines(c), t.size.width)
    };
    let free = first(auto, "one two three four five six seven", "");
    let kept = first(
        &format!("{auto}<w:noWrap/>"),
        "one two three four five six seven",
        "",
    );
    assert!(free.1 > 1, "{free:?}");
    assert_eq!(kept.1, 1, "{kept:?}");
    assert!(kept.2 <= 450.5, "the table stays between the margins");
    let endless = first(&format!("{auto}<w:noWrap/>"), &long.repeat(8), "");
    assert!(
        endless.1 > 1 && endless.2 <= 450.5,
        "no room for it: {endless:?}"
    );
    let fixed = first("<w:noWrap/>", "one two three four five six seven", FIXED);
    assert!((fixed.0 - 50.0).abs() < 0.1 && fixed.1 > 1, "{fixed:?}");

    /* Two columns of 300 pt in a table of 450. */
    let pair = |tc_pr: &str| {
        let own = format!(r#"<w:tcW w:w="6000" w:type="dxa"/>{tc_pr}"#);
        let other = cell(r#"<w:tcW w:w="6000" w:type="dxa"/>"#, "x");
        let width = r#"<w:tblW w:w="9000" w:type="dxa"/>"#;
        laid(
            width,
            &[6000, 6000],
            &row("", &format!("{}{other}", cell(&own, "y"))),
        )
        .columns
    };
    assert!((pair("")[0] - 225.0).abs() < 0.5, "{:?}", pair(""));
    assert!(
        (pair("<w:noWrap/>")[0] - 300.0).abs() < 0.5,
        "{:?}",
        pair("<w:noWrap/>")
    );
}

/// `<w:tcFitText/>`: one line, as wide as the cell, whether the text was
/// longer or shorter.
#[test]
fn fitted_text_is_as_wide_as_its_cell() {
    for text in ["ab", "a text that is much too long for so narrow a cell"] {
        let t = laid(FIXED, &[1600], &row("", &cell("<w:tcFitText/>", text)));
        let c = &t.rows[0].cells[0];
        let LayoutBlock::Paragraph(p) = &c.content[0] else {
            panic!("a paragraph");
        };
        assert_eq!(p.lines.len(), 1, "{text}");
        let glyphs = p.lines[0].runs.iter().flat_map(|r| &r.glyphs);
        let sum: f32 = glyphs.map(|g| g.x_advance).sum();
        assert!(
            (sum - 80.0).abs() < 0.05 && p.lines[0].origin.x == 0.0,
            "{text}: {sum}"
        );
        let narrower = p.lines[0].runs.iter().any(|r| r.attrs.fx.x_scale < 1.0);
        assert_eq!(narrower, text.len() > 2, "only a longer text is condensed");
    }
}

/// A row goes over a page break with its turned text whole on the first page,
/// and does not start there when that text has no room.
#[test]
fn turned_text_is_not_cut_by_a_page_break() {
    let up = r#"<w:textDirection w:val="btLr"/>"#;
    let long = "words of an upright cell that go on for many lines ".repeat(12);
    /* The pieces of the row: its page, its height, its turned cell. */
    let pieces = |turned: &str, before: usize| {
        let row = row("", &format!("{}{}", cell(up, turned), cell("", &long)));
        let e = open(&format!(
            r#"{}<w:tbl><w:tblPr>{FIXED}{PLAIN}</w:tblPr><w:tblGrid><w:gridCol w:w="400"/><w:gridCol w:w="2000"/></w:tblGrid>{row}</w:tbl><w:p/>"#,
            FILLER.repeat(before)
        ));
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let rows = pages.iter().enumerate().flat_map(|(i, page)| {
            let tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
            tables.flat_map(move |t| t.rows.iter().map(move |r| (i, r.clone())))
        });
        rows.collect::<Vec<_>>()
    };
    let whole = pieces("Turned", 0);
    assert_eq!(whole.len(), 1, "it fits on the first page");
    let height = whole[0].1.size.height;

    let cut = pieces("Turned", lines_before(height / 2.0));
    assert_eq!(
        cut.iter().map(|(page, _)| *page).collect::<Vec<_>>(),
        [0, 1]
    );
    assert_eq!(lines(&cut[0].1.cells[0]), 1, "the turned text is above");
    assert_eq!(lines(&cut[1].1.cells[0]), 0);
    let above = &cut[0].1;
    assert!((above.cells[0].content_height() - above.size.height).abs() < 0.6);
    assert!(lines(&above.cells[1]) > 0 && lines(&cut[1].1.cells[1]) > 0);

    let sentence = "Turned text that is longer than the room left under the lines above it";
    let moved = pieces(sentence, lines_before(height / 2.0));
    assert_eq!(moved.iter().map(|(page, _)| *page).collect::<Vec<_>>(), [1]);
    assert_eq!(lines(&moved[0].1.cells[0]), 1);
}

/// A footnote referred to from turned text stands on the page of that text,
/// and the lines of the cell beside it make room for it.
#[test]
fn a_note_of_turned_text_stands_on_its_page() {
    use super::cell_note_tests::{caret_at, in_cell, insert};
    let up = r#"<w:textDirection w:val="btLr"/>"#;
    let long = "words of an upright cell that go on for many lines ".repeat(12);
    let row = row("", &format!("{}{}", cell(up, "Turned"), cell("", &long)));
    let before = lines_before(150.0);
    let mut e = open(&format!(
        r#"{}<w:tbl><w:tblPr>{FIXED}{PLAIN}</w:tblPr><w:tblGrid><w:gridCol w:w="400"/><w:gridCol w:w="2000"/></w:tblGrid>{row}</w:tbl><w:p/>"#,
        FILLER.repeat(before)
    ));
    /* The upright lines on each page, and the page of the turned cell. */
    let parts = |e: &Engine| {
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(info.degradations.is_empty(), "{:?}", info.degradations);
        let of_page = |p: &PageBox| {
            let rows = p.blocks.iter().filter_map(LayoutBlock::as_table);
            let row = rows.flat_map(|t| &t.rows).next()?;
            let notes = p.footnotes.entries.len();
            Some((lines(&row.cells[0]), lines(&row.cells[1]), notes))
        };
        pages.iter().map(of_page).collect::<Vec<_>>()
    };
    let plain = parts(&e);
    let (turned, upright, notes) = plain[0].expect("the row begins on the first page");
    assert_eq!((turned, notes), (1, 0), "{plain:?}");
    let block = before as u32;
    caret_at(&mut e, &in_cell(&[(block, 0, 0)], 3));
    insert(&mut e, engine::NoteKind::Footnote, "What it says.");
    let noted = parts(&e);
    let (turned, fewer, notes) = noted[0].expect("the row still begins there");
    assert_eq!((turned, notes), (1, 1), "{noted:?}");
    assert!(
        fewer < upright,
        "{fewer} of {upright} lines beside the note"
    );
    let (_, rest, notes) = noted[1].expect("the row goes on");
    assert_eq!((fewer + rest, notes), (lines_of(&plain), 0));
}

fn lines_of(parts: &[Option<(usize, usize, usize)>]) -> usize {
    parts.iter().flatten().map(|part| part.1).sum()
}

/// The text of a PDF reads whichever way its lines run.
#[test]
fn a_pdf_reads_turned_and_fitted_text() {
    let docx = format_docx::test_fixtures::cell_text_docx();
    let doc = format_docx::read_docx(&docx).expect("read").document;
    let e = crate::tests::test_engine_with_doc(doc);
    for profile in [format_pdf::PdfProfile::Plain, format_pdf::PdfProfile::A2u] {
        let bytes = crate::pdf_semantics_tests::export(&e, profile);
        let text = format_pdf::test_support::extracted_text(&bytes).concat();
        let words: Vec<&str> = text.split_whitespace().collect();
        let text = words.join(" ");
        for line in [
            "Regions of the year",
            "Second quarter",
            "Down the cell",
            "In the middle",
            "This line keeps together, however long",
            "Much more text than there is room",
        ] {
            assert!(text.contains(line), "{profile:?}: {line:?} in {text:?}");
        }
    }
}
