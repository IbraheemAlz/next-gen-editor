//! Issue #864 — the columns of a table that states widths: what fills its
//! line is no content, and a bordered cell has room for its longest word.

use crate::story_tab_tests::engine_with;
use crate::*;
use format_docx::test_fixtures::formulas as omml;

const RULE: &str = "<w:r><w:pict xmlns:v=\"urn:schemas-microsoft-com:vml\" \
     xmlns:o=\"urn:schemas-microsoft-com:office:office\"><v:rect style=\"width:0;height:1.5pt\" \
     o:hralign=\"center\" o:hrstd=\"t\" o:hr=\"t\" fillcolor=\"#a0a0a0\" stroked=\"f\"/></w:pict></w:r>";

fn text(t: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
}

/// `tcW` of a cell: twips, or `auto` / nothing at all.
#[derive(Clone, Copy)]
enum Width {
    Twips(i32),
    Auto,
    Unstated,
}

/// A one-row table; each cell its width and its paragraphs' runs (or whole
/// blocks, when they are a table).
fn table(properties: &str, cells: &[(Width, &[&str])]) -> String {
    let mut x = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/>{properties}</w:tblPr><w:tblGrid>{}\
         </w:tblGrid><w:tr>",
        "<w:gridCol w:w=\"500\"/>".repeat(cells.len())
    );
    for (width, blocks) in cells {
        let width = match width {
            Width::Twips(w) => format!("<w:tcW w:w=\"{w}\" w:type=\"dxa\"/>"),
            Width::Auto => "<w:tcW w:w=\"0\" w:type=\"auto\"/>".to_owned(),
            Width::Unstated => String::new(),
        };
        x.push_str(&format!("<w:tc><w:tcPr>{width}</w:tcPr>"));
        for b in *blocks {
            if b.starts_with("<w:tbl>") {
                x.push_str(b);
                x.push_str("<w:p/>");
            } else {
                x.push_str(&format!("<w:p>{b}</w:p>"));
            }
        }
        x.push_str("</w:tc>");
    }
    x.push_str("</w:tr></w:tbl><w:p/>");
    x
}

/// Lines of `sz` eighths of a point all round, cell margins of nothing.
fn tight_borders(sz: u32) -> String {
    let edges: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
        .iter()
        .map(|e| format!("<w:{e} w:val=\"single\" w:sz=\"{sz}\" w:space=\"0\" w:color=\"auto\"/>"))
        .collect();
    format!(
        "<w:tblBorders>{edges}</w:tblBorders><w:tblCellMar><w:left w:w=\"0\" w:type=\"dxa\"/>\
         <w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar>"
    )
}

fn lay_out(body: &str) -> TableBox {
    let mut e = engine_with(DocumentTree::from_text(""));
    let evt = e.load_docx_bytes(&omml::docx_with_formulas(body), "OpenDocument", None);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    let pages = e.build_pages(1.0, false, None).expect("lays out").0;
    pages[0]
        .blocks
        .iter()
        .find_map(LayoutBlock::as_table)
        .expect("a table")
        .clone()
}

fn lines(cell: &TableCellBox) -> usize {
    cell.content[0].as_paragraph().expect("text").lines.len()
}

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.05, "{what}: got {got}, want {want}");
}

/// A horizontal line, a display formula and a tab to the right margin are as
/// wide as the line they get: they asked for a column 176 inches wide.
#[test]
fn what_fills_its_line_asks_for_no_width() {
    let formula = omml::display("", &omml::run("x"));
    let tab = "<w:r><w:t>a</w:t><w:ptab w:relativeTo=\"margin\" w:alignment=\"right\" \
               w:leader=\"none\"/><w:t>b</w:t></w:r>";
    let word = text("word");
    for (what, filler) in [("line", RULE), ("formula", &formula), ("tab", tab)] {
        let stated = lay_out(&table(
            "",
            &[
                (Width::Twips(4500), &[filler]),
                (Width::Twips(4500), &[&word]),
            ],
        ));
        near(stated.columns[0], 225.0, what);
        near(stated.columns[1], 225.0, what);
        /* A column as wide as its content, and the solve of a table that
        states nothing. */
        for width in [Width::Auto, Width::Unstated] {
            let t = lay_out(&table(
                "",
                &[(width, &[filler, &word]), (width, &[&word, &word])],
            ));
            near(t.columns[0], t.columns[1], what);
        }
    }
}

/// The text stands beside a thick line, so the column needs the word AND the
/// line: the last letter went on a line of its own.
#[test]
fn a_bordered_column_has_room_for_its_longest_word() {
    let word = text("unbreakable");
    let borders = tight_borders(48);
    for width in [Width::Auto, Width::Twips(20)] {
        let t = lay_out(&table(&borders, &[(width, &[&word]), (width, &[&word])]));
        for cell in &t.rows[0].cells {
            assert_eq!(lines(cell), 1, "{:?}", t.columns);
        }
    }
    /* A bordered table inside a content-sized cell. */
    let inner = table(
        &borders,
        &[(Width::Auto, &[&word]), (Width::Auto, &[&word])],
    );
    let inner = inner.trim_end_matches("<w:p/>");
    let outer = lay_out(&table(
        "",
        &[(Width::Auto, &[inner]), (Width::Auto, &[&word])],
    ));
    let nested = outer.rows[0].cells[0].content[0]
        .as_table()
        .expect("a table");
    for cell in &nested.rows[0].cells {
        assert_eq!(lines(cell), 1, "{:?}", nested.columns);
    }
}

/// A column made exactly as wide as its longest word holds it: "Quantity" in
/// a column of 900 twips lost its y to the rounding of single-precision sums.
#[test]
fn a_column_as_wide_as_a_word_never_cuts_it() {
    let words = "Quantity Description Amount Unit price Order Terms Shipped person Subtotal \
                 Weekend surcharge Documents seals Inspection customs including storage bonded \
                 Repacking corner boards labels languages Transport Unloading containers covered";
    let mut cut = Vec::new();
    for half_points in 15..=48 {
        let size = format!("<w:r><w:rPr><w:sz w:val=\"{half_points}\"/></w:rPr><w:t>");
        for some in words.split_whitespace().collect::<Vec<_>>().chunks(8) {
            let runs: Vec<String> = some
                .iter()
                .map(|w| format!("{size}{w}</w:t></w:r>"))
                .collect();
            let cells: Vec<[&str; 1]> = runs.iter().map(|r| [r.as_str()]).collect();
            let cells: Vec<(Width, &[&str])> =
                cells.iter().map(|c| (Width::Twips(20), &c[..])).collect();
            let t = lay_out(&table("", &cells));
            let narrow = t.rows[0].cells.iter().zip(some);
            cut.extend(
                narrow
                    .filter(|(cell, _)| lines(cell) > 1)
                    .map(|(_, word)| (half_points, *word)),
            );
        }
    }
    assert!(cut.is_empty(), "{} words were cut: {cut:?}", cut.len());
}

/// The number of a note counts to its word: a line never ends between them, so
/// the column has room for both.
#[test]
fn a_column_has_room_for_a_word_and_the_number_of_its_note() {
    let note = "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr>\
                <w:footnoteReference w:id=\"2\"/></w:r>";
    let (plain, noted) = (text("supporters"), format!("{}{note}", text("supporters")));
    let t = lay_out(&table(
        "",
        &[(Width::Twips(20), &[&plain]), (Width::Twips(20), &[&noted])],
    ));
    let [plain, noted] = &t.rows[0].cells[..] else {
        panic!("two cells")
    };
    assert_eq!((lines(plain), lines(noted)), (1, 1));
    assert!(
        noted.size.width > plain.size.width + 3.0,
        "{:?}",
        noted.size
    );
}

/// A blank inside hidden text parts no word of what shows.
#[test]
fn hidden_text_breaks_no_word() {
    let runs = format!(
        "{}<w:r><w:rPr><w:vanish/></w:rPr><w:t xml:space=\"preserve\"> hidden </w:t></w:r>{}",
        text("alpha"),
        text("beta")
    );
    let t = lay_out(&table("", &[(Width::Twips(20), &[&runs])]));
    assert_eq!(lines(&t.rows[0].cells[0]), 1, "{:?}", t.columns);
}

/// A no-break space holds a number and its unit together; the column had room
/// for the letters alone.
#[test]
fn a_column_has_room_for_the_space_no_line_ends_at() {
    let words = ["10\u{A0}km", "a\u{A0}b\u{A0}c\u{A0}d"].map(text);
    let cells: Vec<[&str; 1]> = words.iter().map(|w| [&w[..]]).collect();
    let cells: Vec<(Width, &[&str])> = cells.iter().map(|c| (Width::Twips(20), &c[..])).collect();
    let t = lay_out(&table("", &cells));
    for cell in &t.rows[0].cells {
        assert_eq!(lines(cell), 1, "{:?}", t.columns);
    }
}

/// A file can ask for a column per cell and more: half of these are at their
/// floor, and the round that finds them out compared every column with every
/// one of them (minutes for this many).
#[test]
fn very_many_columns_are_narrowed_at_once() {
    let n = 1_000_000;
    let mut widths = vec![4.0; n];
    let floor: Vec<f32> = (0..n).map(|i| if i % 2 == 0 { 3.0 } else { 0.5 }).collect();
    table_widths::shrink(&mut widths, &floor, 2.0 * n as f32, |_| true);
    assert_eq!(widths[..4], [3.0, 1.0, 3.0, 1.0]);
}
