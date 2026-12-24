//! Small layout facts measured in Word's own page rendering (24 December
//! 2026), end to end from a `.docx`: what justification stretches and what a
//! soft break does to its line (issue #603), the empty sheet a two-sided
//! document leaves in front of a restarted page number (issue #876), and a
//! page break inside a table cell (issue #256).

use super::*;
use format_docx::test_fixtures::settings_docx;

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

/// The document `bytes` opened in a native engine at scale 1 (one layout
/// unit is one point).
fn open(bytes: Vec<u8>) -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.scale = 1.0;
        cfg.base_scale = 1.0;
        cfg.zoom = 1.0;
    }
    apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("word.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    e
}

/// Every part of a package, by name.
fn parts(package: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("zip");
    (0..zip.len())
        .map(|i| {
            let mut entry = zip.by_index(i).expect("entry");
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).expect("read");
            (entry.name().to_string(), bytes)
        })
        .collect()
}

/// Saving `e` without an edit gives every part of `source` back, byte for
/// byte.
fn assert_saves_unchanged(e: &mut Engine, source: &[u8]) {
    let evt = apply(
        e,
        Command::SaveDocument {
            format: DocFormat::Docx,
        },
    );
    let Event::DocumentSaved { bytes, .. } = evt else {
        panic!("save: {evt:?}");
    };
    assert!(parts(&bytes) == parts(source), "a save without an edit");
}

fn build(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// An A4 `<w:sectPr>` with 1-inch margins, `front` children before the page
/// size and `back` children behind the margins.
fn sect_pr_with(front: &str, back: &str) -> String {
    format!(
        "<w:sectPr>{front}<w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>{back}</w:sectPr>"
    )
}

fn sect_pr() -> String {
    sect_pr_with("", "")
}

const TEXT_WIDTH: f32 = (11906 - 2 * 1440) as f32 / 20.0;

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.05, "{what}: got {got}, want {want}");
}

/* ---------------- issue #603: justified lines ---------------- */

/// A justified paragraph whose first line Shift+Enter ends.
const SOFT_BROKEN: &str = "<w:p><w:pPr><w:jc w:val=\"both\"/></w:pPr>\
<w:r><w:t>one two three</w:t><w:br/><w:t>four five</w:t></w:r></w:p>";

fn first_line_width(e: &Engine) -> f32 {
    let pages = build(e);
    let p = pages[0].blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.lines.len(), 2);
    p.lines[0].width
}

/// Word fills the line; `<w:doNotExpandShiftReturn/>` keeps it as typed. The
/// switch is read, never written: a save without an edit gives the file back.
#[test]
fn a_soft_break_fills_a_justified_line_unless_the_document_says_no() {
    let word = settings_docx(SOFT_BROKEN, &sect_pr(), "", "");
    let mut e = open(word.clone());
    near(first_line_width(&e), TEXT_WIDTH, "filled");
    assert_saves_unchanged(&mut e, &word);

    let compat = settings_docx(SOFT_BROKEN, &sect_pr(), "", "<w:doNotExpandShiftReturn/>");
    let mut e = open(compat.clone());
    assert!(e.undo.current().settings.do_not_expand_shift_return);
    assert!(first_line_width(&e) < TEXT_WIDTH / 2.0, "as typed");
    assert_saves_unchanged(&mut e, &compat);
}

/// The switch is a layout input: the same paragraph under both settings
/// never shares a cached box.
#[test]
fn the_shift_return_switch_is_in_the_paragraph_key() {
    let e = open(settings_docx(SOFT_BROKEN, &sect_pr(), "", ""));
    let cfg = e.layout_cfg.clone().expect("cfg");
    let doc = e.undo.current();
    let mut other = doc.clone();
    other.settings.do_not_expand_shift_return = true;
    let key = |sctx: StyleContext<'_>| {
        let engine::Block::Paragraph(p) = &doc.blocks[0] else {
            panic!("a paragraph");
        };
        paragraph_cache_key::paragraph_layout_key(p, &cfg, 1.0, 300.0, sctx)
    };
    let word = key(StyleContext::of(doc));
    assert_ne!(word, key(StyleContext::of(&other)));
    assert_ne!(
        word,
        key(StyleContext::of(doc).measuring()),
        "a width probe"
    );
}

/// Shift+Enter in a justified cell says nothing about the width its column
/// asks for: the columns are those of the same table aligned left, both where
/// a cell states a width (`w:tcW`) and where none does.
#[test]
fn a_soft_break_in_a_justified_cell_does_not_widen_its_column() {
    let columns = |jc: &str, grid: [i32; 2], width: &str| {
        let cell = |jc: &str, run: &str| {
            format!(
                "<w:tc><w:tcPr>{width}</w:tcPr><w:p><w:pPr><w:jc w:val=\"{jc}\"/></w:pPr>\
                 <w:r>{run}</w:r></w:p></w:tc>"
            )
        };
        let body = format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
             <w:gridCol w:w=\"{}\"/><w:gridCol w:w=\"{}\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl><w:p/>",
            grid[0],
            grid[1],
            cell(jc, "<w:t>No. 5</w:t><w:br/><w:t>of 10</w:t>"),
            cell(
                "left",
                "<w:t>The quick brown fox jumps over the lazy dog and then on through \
                 the open gate to the far end of the field.</w:t>"
            ),
        );
        let e = open(settings_docx(&body, &sect_pr(), "", ""));
        let pages = build(&e);
        pages[0].blocks[0]
            .as_table()
            .expect("a table")
            .columns
            .clone()
    };
    for (grid, width) in [
        ([0, 0], "<w:tcW w:w=\"0\" w:type=\"auto\"/>"),
        ([0, 0], ""),
        ([1000, 5000], ""),
    ] {
        let left = columns("left", grid, width);
        assert_eq!(columns("both", grid, width), left, "{grid:?} {width}");
        assert!(left[0] < left[1] / 2.0, "{left:?}");
    }
}

/* ---------------- issue #876: blank sheets ---------------- */

/// One section: the page its paragraph `text` is on, `kind` (`w:type`) and
/// the number it restarts at.
struct Section(&'static str, &'static str, Option<u32>);

/// A document of one-page sections, each with a page border, under the
/// settings `toggles`. The last paragraph shows the page count.
fn sections_docx(toggles: &str, sections: &[Section]) -> Vec<u8> {
    let border = "<w:pgBorders><w:top w:val=\"single\" w:sz=\"8\" w:space=\"4\" \
                  w:color=\"000000\"/></w:pgBorders>";
    let sect = |s: &Section| {
        let start =
            s.2.map_or(String::new(), |n| format!("<w:pgNumType w:start=\"{n}\"/>"));
        let kind = format!("<w:type w:val=\"{}\"/>", s.1);
        sect_pr_with(&kind, &format!("{border}{start}"))
    };
    let (last, before) = sections.split_last().expect("a section");
    let mut body: String = before
        .iter()
        .map(|s| {
            format!(
                "<w:p><w:pPr>{}</w:pPr><w:r><w:t>{}</w:t></w:r></w:p>",
                sect(s),
                s.0
            )
        })
        .collect();
    body.push_str(&format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">{} </w:t></w:r>\
         <w:fldSimple w:instr=\" NUMPAGES \"><w:r><w:t>0</w:t></w:r></w:fldSimple></w:p>",
        last.0
    ));
    settings_docx(&body, &sect(last), toggles, "")
}

/// The pages of `e` as `(number, blank)`.
fn sheets(e: &Engine) -> Vec<(u32, bool)> {
    build(e)
        .iter()
        .map(|p| (p.page_number, p.blocks.is_empty()))
        .collect()
}

const NEXT: &str = "nextPage";
const TWO_SIDED: [&str; 2] = ["<w:mirrorMargins/>", "<w:evenAndOddHeaders/>"];

/// Word's rows: page 1 and a restart at 1 leave one empty sheet between them
/// in a two-sided document and none in any other; a restart at 4 needs none.
#[test]
fn a_restart_on_the_same_side_leaves_a_blank_sheet_in_a_two_sided_document() {
    let at_one = [Section("one", NEXT, None), Section("again", NEXT, Some(1))];
    let at_four = [Section("one", NEXT, None), Section("four", NEXT, Some(4))];
    for toggle in TWO_SIDED {
        let e = open(sections_docx(toggle, &at_one));
        assert_eq!(sheets(&e), [(1, false), (2, true), (1, false)], "{toggle}");
        let e = open(sections_docx(toggle, &at_four));
        assert_eq!(sheets(&e), [(1, false), (4, false)], "{toggle}");
    }
    let e = open(sections_docx("", &at_one));
    assert_eq!(sheets(&e), [(1, false), (1, false)], "one-sided");
}

/// The rows behind the restarts: page 4 and an `evenPage` section leave the
/// sheet 5 empty, page 6 and an `oddPage` section nothing. The section
/// numbers go on from the page in front, also where the restarts moved them
/// away from the sheet count.
#[test]
fn even_and_odd_sections_count_on_from_the_page_in_front() {
    let all = [
        Section("one", NEXT, None),
        Section("again", NEXT, Some(1)),
        Section("four", NEXT, Some(4)),
        Section("six", "evenPage", None),
        Section("seven", "oddPage", None),
        Section("eight", NEXT, None),
    ];
    let tail = [(4, false), (5, true), (6, false), (7, false), (8, false)];
    let e = open(sections_docx("<w:evenAndOddHeaders/>", &all));
    let mut want = vec![(1, false), (2, true), (1, false)];
    want.extend(tail);
    assert_eq!(sheets(&e), want, "two-sided");
    let e = open(sections_docx("", &all));
    let mut want = vec![(1, false), (1, false)];
    want.extend(tail);
    assert_eq!(sheets(&e), want, "one-sided");
}

/// Issue #927 — a continuous section goes on with the page numbers of the
/// page it starts on (§17.6.12), not with the count of the sheets.
#[test]
fn a_continuous_section_keeps_counting() {
    let e = open(sections_docx(
        "",
        &[
            Section("one", NEXT, None),
            Section(
                "ten</w:t><w:br w:type=\"page\"/><w:t>eleven",
                NEXT,
                Some(10),
            ),
            Section(
                "also eleven</w:t><w:br w:type=\"page\"/><w:t>twelve",
                "continuous",
                None,
            ),
            Section("thirteen", NEXT, None),
        ],
    ));
    let numbers: Vec<u32> = build(&e).iter().map(|p| p.page_number).collect();
    assert_eq!(numbers, [1, 10, 11, 12, 13]);
}

/// Issue #927 — a continuous section that restarts: the page it starts on
/// keeps the number of the section in front and counts as its first one, for
/// the pages behind it and for the next section (the standard's text; Word was
/// not measured).
#[test]
fn a_continuous_restart_counts_from_the_page_it_starts_on() {
    let numbers = |restarted: &'static str| -> Vec<u32> {
        let e = open(sections_docx(
            "",
            &[
                Section("five", NEXT, Some(5)),
                Section(restarted, "continuous", Some(20)),
                Section("next", NEXT, None),
            ],
        ));
        build(&e).iter().map(|p| p.page_number).collect()
    };
    assert_eq!(numbers("a</w:t><w:br w:type=\"page\"/><w:t>b"), [5, 21, 22]);
    assert_eq!(numbers("a"), [5, 21]);

    /* No room for the section on the page in front: it starts on the next. */
    let body = format!(
        "<w:p><w:pPr><w:spacing w:after=\"13900\"/>{}</w:pPr><w:r><w:t>five</w:t></w:r></w:p>\
         <w:p><w:r><w:t>twenty</w:t></w:r></w:p>",
        sect_pr_with("", "<w:pgNumType w:start=\"5\"/>"),
    );
    let sect = sect_pr_with(
        "<w:type w:val=\"continuous\"/>",
        "<w:pgNumType w:start=\"20\"/>",
    );
    let e = open(settings_docx(&body, &sect, "", ""));
    assert_eq!(sheets(&e), [(5, false), (20, false)]);
}

/// The page number stays at the top of its range (issue #732), also in the
/// sections behind the one that reached it, and a restart leaves it.
#[test]
fn page_numbers_stop_at_the_top_of_the_range() {
    let top = u32::MAX;
    let e = open(sections_docx(
        "",
        &[
            Section("top</w:t><w:br w:type=\"page\"/><w:t>top", NEXT, Some(top)),
            Section("still", NEXT, None),
            Section("still", "continuous", None),
            Section("five", NEXT, Some(5)),
        ],
    ));
    let numbers: Vec<u32> = build(&e).iter().map(|p| p.page_number).collect();
    assert_eq!(numbers, [top, top, top, 5]);
}

/// The sheet is really empty (no page border either), the page count counts
/// it, and the PDF prints it.
#[test]
fn the_blank_sheet_is_empty_counted_and_printed() {
    let e = open(sections_docx(
        "<w:mirrorMargins/>",
        &[Section("one", NEXT, None), Section("again", NEXT, Some(1))],
    ));
    let pages = build(&e);
    let blank = &pages[1];
    assert!(blank.header.is_none() && blank.footer.is_none() && blank.floats.is_empty());
    assert!(blank.decor.borders.is_none(), "no page border");
    assert!(pages[0].decor.borders.is_some() && pages[2].decor.borders.is_some());
    let last = pages[2].blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(last.fields[0].evaluated_text.as_deref(), Some("3"));

    let mut e = e;
    let conformance = bridge::PdfConformance::A1b;
    match apply(
        &mut e,
        Command::ExportPdf {
            conformance,
            page_background: None,
        },
    ) {
        Event::PdfExported { pages, .. } => assert_eq!(pages, 3, "printed sheets"),
        other => panic!("export: {other:?}"),
    }
}

/* ---------------- issue #256: a page break in a cell ---------------- */

const PAGE_BREAK: &str = "<w:br w:type=\"page\"/>";

/// `before`, `between`, `after` in one run of the first cell of a table that
/// sizes its columns to their content; a paragraph follows.
fn cell_docx(between: &str) -> Vec<u8> {
    let cell = |content: &str| format!("<w:tc><w:tcPr/><w:p><w:r>{content}</w:r></w:p></w:tc>");
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"0\"/><w:gridCol w:w=\"0\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>\
         <w:p><w:r><w:t>below</w:t></w:r></w:p>",
        cell(&format!("<w:t>before</w:t>{between}<w:t>after</w:t>")),
        cell("<w:t>beside</w:t>"),
    );
    settings_docx(&body, &sect_pr(), "", "")
}

/// The one line of the first cell and the table's column widths.
fn cell_line(e: &Engine) -> (LineBox, Vec<f32>) {
    let pages = build(e);
    assert_eq!(pages.len(), 1, "no new page");
    let table = pages[0].blocks[0].as_table().expect("a table");
    let text = table.rows[0].cells[0].content[0]
        .as_paragraph()
        .expect("text");
    assert_eq!(text.lines.len(), 1, "no new line");
    (text.lines[0].clone(), table.columns.clone())
}

/// `before`, a page break and `after` look exactly like `beforeafter`; the
/// caret stops on both sides of the break at one place; the break is still
/// in the text and saves back.
#[test]
fn a_page_break_in_a_table_cell_does_nothing() {
    let source = cell_docx(PAGE_BREAK);
    let mut e = open(source.clone());
    let (broken, columns) = cell_line(&e);
    let (plain, plain_columns) = cell_line(&open(cell_docx("")));
    let ink = |line: &LineBox| -> Vec<(u16, f32)> {
        let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
        glyphs
            .filter(|g| g.id != 0)
            .map(|g| (g.id, g.x_advance))
            .collect()
    };
    assert_eq!(ink(&broken), ink(&plain));
    assert_eq!(ink(&plain).len(), "beforeafter".len());
    near(broken.width, plain.width, "line width");
    near(broken.height, plain.height, "line height");
    assert_eq!(columns, plain_columns);

    let geom = e.document_geometry().expect("geometry");
    let stop = |byte: u32| {
        let slot = geom[0].slots.iter().find(|s| s.byte == byte);
        slot.unwrap_or_else(|| panic!("no stop at {byte}")).x
    };
    near(stop(7), stop(6), "both sides of the break");
    assert!(stop(5) < stop(6) && stop(7) < stop(8));
    assert_saves_unchanged(&mut e, &source);
}

/// What a screen reader and a PDF reader get is `beforeafter` too.
#[test]
fn a_page_break_in_a_table_cell_is_not_read() {
    let mut e = open(cell_docx(PAGE_BREAK));
    let tree = format!("{:?}", apply(&mut e, Command::RequestAccessibilityDelta));
    assert!(tree.contains("beforeafter"), "{tree}");
    let conformance = bridge::PdfConformance::Ua1;
    let Event::PdfExported { bytes, .. } = apply(
        &mut e,
        Command::ExportPdf {
            conformance,
            page_background: None,
        },
    ) else {
        panic!("export");
    };
    let text = format_pdf::test_support::extracted_text(&bytes).concat();
    assert!(text.contains("beforeafter"), "{text:?}");
}

/// Issue #871 — a column break is one character of its own: an edit of its
/// paragraph saves it as the column break it was, not as a line break. In a
/// table cell it only ends its line.
#[test]
fn an_edited_paragraph_keeps_its_column_break() {
    let column = "<w:br w:type=\"column\"/>";
    let run = format!("<w:r><w:t>left side</w:t>{column}<w:t>right side</w:t></w:r>");
    let sect = sect_pr_with("", "<w:cols w:num=\"2\" w:space=\"720\"/>");
    let source = settings_docx(&format!("<w:p>{run}</w:p>"), &sect, "", "");
    let mut e = open(source.clone());
    assert_saves_unchanged(&mut e, &source);
    /* Type right behind the break. */
    let at = bpos_top(0, "left side".len() as u32 + 1);
    let (start, end) = (at.clone(), at.clone());
    let range = BridgeLogicalRange { start, end };
    apply(&mut e, Command::SetSelection { range, caret: at });
    let text = "!".to_string();
    apply(&mut e, Command::InsertText { at: None, text });
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("saved");
    };
    let saved = parts(&bytes);
    let xml = String::from_utf8_lossy(&saved["word/document.xml"]).into_owned();
    let (before, after) = xml.split_once(column).expect("the column break");
    assert!(
        before.contains("left side") && !before.contains('!'),
        "{xml}"
    );
    assert!(after.contains('!') && after.contains("right side"), "{xml}");
    assert!(!after.contains("<w:br"), "{xml}");

    let pages = build(&open(cell_docx(column)));
    let table = pages[0].blocks[0].as_table().expect("a table");
    let text = table.rows[0].cells[0].content[0].as_paragraph();
    assert_eq!(text.expect("text").lines.len(), 2);
}

/// Issue #871 — the text behind a column break goes on at the top of the next
/// column, from the last or only column on the next page. With nothing behind
/// it the paragraph's mark takes a line there, so the paragraph below keeps
/// its space-before (Word's page). A continuous section behind it does not
/// balance the columns, and opens below the deepest.
#[test]
fn a_column_break_moves_on_to_the_next_column() {
    let column = "<w:br w:type=\"column\"/>";
    let two = "<w:cols w:num=\"2\" w:space=\"720\"/>";
    /* Every block as (page, x, y). */
    let blocks = |body: &str, sect: &str| -> Vec<(usize, f32, f32)> {
        let pages = build(&open(settings_docx(body, sect, "", "")));
        let at = |(i, p): (usize, &PageBox)| -> Vec<(usize, f32, f32)> {
            let origins = p.blocks.iter().map(|b| b.origin());
            origins.map(|o| (i, o.x, o.y)).collect()
        };
        pages.iter().enumerate().flat_map(at).collect()
    };
    let second = (TEXT_WIDTH + 36.0) / 2.0;
    let split = format!("<w:p><w:r><w:t>left</w:t>{column}<w:t>right</w:t></w:r></w:p>");

    let got = blocks(&split, &sect_pr_with("", two));
    assert_eq!(got.len(), 2);
    assert_eq!((got[0], got[1].0, got[1].2), ((0, 0.0, 0.0), 0, 0.0));
    near(got[1].1, second, "the second column");
    let got = blocks(&split, &sect_pr());
    assert_eq!(got, [(0, 0.0, 0.0), (1, 0.0, 0.0)], "one column");
    let twice =
        format!("<w:p><w:r><w:t>a</w:t>{column}<w:t>b</w:t>{column}<w:t>c</w:t></w:r></w:p>");
    let got = blocks(&twice, &sect_pr_with("", two));
    assert_eq!(got.iter().map(|b| b.0).collect::<Vec<_>>(), [0, 0, 1]);

    let mark = format!(
        "<w:p><w:r><w:t>left</w:t>{column}</w:r></w:p>\
         <w:p><w:pPr><w:spacing w:before=\"240\"/></w:pPr><w:r><w:t>right</w:t></w:r></w:p>"
    );
    let got = blocks(&mark, &sect_pr_with("", two));
    assert_eq!(got.len(), 3);
    assert_eq!(got[1].2, 0.0);
    near(got[2].1, second, "below the mark");
    let line = got[2].2 - 12.0;
    assert!(line > 10.0, "a line for the mark, then the space: {got:?}");

    /* Five lines and one: balanced they would be three and three. */
    let tall = format!(
        "<w:p><w:r><w:t>1</w:t>{}</w:r></w:p><w:p><w:pPr>{}</w:pPr><w:r><w:t>5</w:t>{column}\
         <w:t>right</w:t></w:r></w:p><w:p><w:r><w:t>below</w:t></w:r></w:p>",
        "<w:br/><w:t>more</w:t>".repeat(3),
        sect_pr_with("", two),
    );
    let got = blocks(&tall, &sect_pr_with("<w:type w:val=\"continuous\"/>", ""));
    assert_eq!(got.len(), 4);
    near(got[1].1, 0.0, "the last line stays in its column");
    near(got[2].1, second, "the text behind the break");
    assert_eq!(got[2].2, 0.0);
    assert_eq!((got[3].0, got[3].1), (0, 0.0));
    near(got[3].2, 5.0 * line, "below the deepest column");
}

/// Outside a table the same run opens a new page, as before.
#[test]
fn a_page_break_in_the_body_still_opens_a_page() {
    let body = format!("<w:p><w:r><w:t>before</w:t>{PAGE_BREAK}<w:t>after</w:t></w:r></w:p>");
    let e = open(settings_docx(&body, &sect_pr(), "", ""));
    assert_eq!(build(&e).len(), 2);
}

/// Issue #992 — a drop cap and the text beside it open a page together,
/// whichever of the two asks for the page.
#[test]
fn a_drop_cap_opens_the_page_with_its_text() {
    let flag = |on: bool| if on { "<w:pageBreakBefore/>" } else { "" };
    for (cap, text) in [(false, true), (true, false), (true, true)] {
        let body = format!(
            "<w:p><w:r><w:t>one</w:t></w:r></w:p>\
             <w:p><w:pPr>{}<w:framePr w:dropCap=\"drop\" w:lines=\"2\" w:wrap=\"around\" \
             w:vAnchor=\"text\" w:hAnchor=\"text\"/></w:pPr><w:r><w:t>T</w:t></w:r></w:p>\
             <w:p><w:pPr>{}</w:pPr><w:r><w:t>wo</w:t></w:r></w:p>",
            flag(cap),
            flag(text),
        );
        let pages = build(&open(settings_docx(&body, &sect_pr(), "", "")));
        let blocks: Vec<usize> = pages.iter().map(|p| p.blocks.len()).collect();
        assert_eq!(blocks, [1, 2], "cap {cap}, text {text}");
    }
}

/// Issue #879 — `w:compatSetting compatibilityMode` decides whether a
/// `<w:pageBreakBefore/>` paragraph keeps its space-before on top of the page:
/// Word's own page has it in the modes 14 and 12 (the mode of a document that
/// names none) and not in 15. The settings part is saved as it was read.
#[test]
fn an_older_documents_page_break_before_keeps_its_space() {
    let body = "<w:p><w:r><w:t>one</w:t></w:r></w:p>\
         <w:p><w:pPr><w:pageBreakBefore/><w:spacing w:before=\"600\"/></w:pPr>\
         <w:r><w:t>two</w:t></w:r></w:p>";
    let mode_15 = settings_docx(body, &sect_pr(), "", "");
    let setting = |val: &str| {
        format!(
            "<w:compatSetting w:name=\"compatibilityMode\" \
             w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"{val}\"/>"
        )
    };
    let with_mode = |new: &str| {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in parts(&mode_15) {
            let bytes = if name == "word/settings.xml" {
                let xml = String::from_utf8(bytes).expect("UTF-8");
                assert!(xml.contains(&setting("15")));
                xml.replace(&setting("15"), new).into_bytes()
            } else {
                bytes
            };
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(name, options).expect("entry");
            zip.write_all(&bytes).expect("write");
        }
        zip.finish().expect("zip").into_inner()
    };
    for (source, top) in [
        (mode_15.clone(), 0.0),
        (with_mode(&setting("14")), 30.0),
        (with_mode(""), 30.0),
    ] {
        let mut e = open(source.clone());
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1].blocks[0].origin().y, top);
        let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
            panic!("saved");
        };
        let (was, is) = (parts(&source), parts(&bytes));
        assert_eq!(is["word/settings.xml"], was["word/settings.xml"]);
        assert_eq!(is["word/document.xml"], was["word/document.xml"]);
    }
}
