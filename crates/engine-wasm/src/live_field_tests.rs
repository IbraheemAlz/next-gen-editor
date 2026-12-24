//! Issues #1055 / #140 — page numbers in body text where showing them is
//! more than a swap: in a paragraph over a page break, where the value takes
//! another line than the stored one, beside a float.

use super::shared_page_tests::{INCH, LETTER, apply, at_scale_1, sect};
use super::*;
use format_docx::test_fixtures::settings_docx;

fn words(n: usize) -> String {
    let word = |i: usize| format!("word{i:03}");
    (0..n).map(word).collect::<Vec<_>>().join(" ")
}

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// A field of `code` that stores `stored`.
fn field(code: &str, stored: &str) -> String {
    format!(
        "<w:fldSimple w:instr=\"{code}\">{}</w:fldSimple>",
        run(stored)
    )
}

fn paragraph(content: &[String]) -> String {
    format!("<w:p>{}</w:p>", content.concat())
}

fn open(body: &str) -> Engine {
    let mut e = at_scale_1(DocumentTree::from_text(""));
    apply(
        &mut e,
        Command::OpenDocument {
            bytes: settings_docx(body, &sect("", LETTER, INCH, ""), "", ""),
            format: DocFormat::Docx,
            name: Some("live.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    e
}

/// What `pb` paints, line by line.
pub(super) fn painted_lines(pb: &ParagraphBox, source: &engine::Paragraph) -> Vec<String> {
    let of_run = |run: &layout::VisualRun| match &run.reads_as {
        Some(layout::ReadsAs::Live(live)) => live.text.clone(),
        _ => source.text[run.source_range.start as usize..run.source_range.end as usize].to_owned(),
    };
    pb.lines
        .iter()
        .map(|line| line.runs.iter().map(of_run).collect())
        .collect()
}

/// What every page of the screen paints of the body's paragraphs.
pub(super) fn painted(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let (pages, _, paths, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let page = |(page, paths): (&PageBox, &Vec<EngineBlockPath>)| {
        let mut out = String::new();
        for (block, path) in page.blocks.iter().zip(paths) {
            if let (LayoutBlock::Paragraph(pb), Some(sp)) = (block, doc.paragraph_at_path(path)) {
                out += &painted_lines(pb, sp).concat();
                out.push('\n');
            }
        }
        out
    };
    pages.iter().zip(&paths).map(page).collect()
}

/// Every `[`…`]` in what a page paints.
fn marked(pages: &[String]) -> Vec<Vec<&str>> {
    let of = |page: &'_ str| -> Vec<(usize, usize)> {
        let starts = page.match_indices('[').map(|m| m.0 + 1);
        let ends = page.match_indices(']').map(|m| m.0);
        starts.zip(ends).collect()
    };
    pages
        .iter()
        .map(|page| of(page).into_iter().map(|(a, b)| &page[a..b]).collect())
        .collect()
}

fn page_field(stored: &str) -> String {
    [run("["), field("PAGE", stored), run("]")].concat()
}

#[test]
fn every_part_of_a_paragraph_shows_the_number_of_its_page() {
    let of = field("NUMPAGES", "7");
    let long = paragraph(&[
        run(&words(80)),
        page_field("5"),
        run(&words(500)),
        page_field("5"),
        run(&words(700)),
        page_field("5"),
        run(" ["),
        of,
        run("]"),
    ]);
    let mut e = open(&[paragraph(&[run(&words(200))]), long].concat());
    let pages = painted(&e);
    assert_eq!(pages.len(), 3);
    assert_eq!(marked(&pages), [vec!["1"], vec!["2"], vec!["3", "3"]]);

    /* The text of the document is what it was, and so is every place in it:
    what stands behind a number is found where the page shows it. */
    let stored = e.undo.current().nth_paragraph(1).expect("it").text.clone();
    assert_eq!(stored.matches("[5]").count(), 3);
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let part = pages[2].blocks[0].as_paragraph().expect("the last part");
    let last = part.lines.last().expect("a line");
    let end = last.runs.iter().map(|r| r.source_range.end).max();
    assert_eq!(end, Some(stored.len() as u32));

    /* An update stores what the pages show. */
    apply(&mut e, Command::UpdateFields);
    let stored = &e.undo.current().nth_paragraph(1).expect("it").text;
    let numbers = ["[1]", "[2]", "[3] [3]"].map(|n| stored.matches(n).count());
    assert_eq!(numbers, [1, 1, 1], "{stored}");
}

/// The stored number is short; the number of the page needs more room. The
/// lines are those of a file that says the number in plain text.
#[test]
fn a_longer_value_takes_the_line_it_needs() {
    let front = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>".repeat(11);
    /* The lines of the paragraph, and where the next one stands. */
    let laid = |narrow: usize, number: String| -> (Vec<String>, f32) {
        let text = [run(&"i".repeat(narrow)), run(" "), run(&words(9)), number].concat();
        let after = paragraph(&[run("after")]);
        let e = open(&[front.clone(), paragraph(&[text]), after].concat());
        let (pages, _, paths, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(info.degradations.is_empty(), "{:?}", info.degradations);
        let (page, on) = (pages.last().expect("a page"), paths.last().expect("one"));
        let at = EngineBlockPath::top(11);
        let place = on.iter().position(|path| *path == at).expect("on it");
        let text = |b: &LayoutBlock| b.as_paragraph().expect("text").clone();
        let source = e.undo.current().paragraph_at_path(&at).expect("it");
        let lines = painted_lines(&text(&page.blocks[place]), source);
        (lines, text(&page.blocks[place + 1]).origin.y)
    };
    let mut moved = 0;
    for narrow in 4..40 {
        let live = laid(narrow, field("PAGE", "1"));
        assert_eq!(live, laid(narrow, run("12")), "{narrow}");
        moved += usize::from(live.0.len() != laid(narrow, run("1")).0.len());
    }
    assert!(
        moved > 0,
        "one of them wraps where the stored number did not"
    );
}

/// Typing in a document that is laid out with live values: the layout made
/// from the last one is the one made in full.
#[test]
fn typing_keeps_the_values_of_the_pages() {
    let long = |n| {
        paragraph(&[
            run(&words(n)),
            page_field("9"),
            run(&words(600)),
            page_field("9"),
        ])
    };
    let body = [
        paragraph(&[run("first")]),
        long(300),
        long(500),
        paragraph(&[run("last")]),
    ]
    .concat();
    let mut e = open(&body);
    let at = |block: u32, offset: u32| bridge::LogicalPos {
        path: bridge::BlockPath::top(block),
        offset,
    };
    for (n, (block, offset)) in [(0, 5), (1, 0), (3, 2), (2, 40), (0, 0)]
        .into_iter()
        .enumerate()
    {
        for text in ["x", " some more words that move the lines"] {
            apply(
                &mut e,
                Command::InsertText {
                    at: Some(at(block, offset)),
                    text: text.into(),
                },
            );
            e.ensure_layout_snapshot(1.0, true, None).expect("layout");
            let screen: Vec<PageBox> = {
                let snapshot = e.layout_snapshot.borrow();
                snapshot.as_ref().expect("a snapshot").pages.clone()
            };
            let fresh = at_scale_1(e.undo.current().clone());
            let (full, ..) = fresh.build_pages(1.0, false, None).expect("in full");
            assert_eq!(screen.len(), full.len(), "edit {n}");
            for (i, (a, b)) in screen.iter().zip(&full).enumerate() {
                assert!(incremental_layout::same_page(a, b), "edit {n}, page {i}");
            }
        }
    }
    let pages = painted(&e);
    for (i, numbers) in marked(&pages).into_iter().enumerate() {
        assert!(
            numbers.iter().all(|n| *n == (i + 1).to_string()),
            "page {i}: {numbers:?}"
        );
    }
}

/// Issue #140 — the lines beside a floating picture. `number` is the text of
/// the field, or plain text where `code` says none.
fn beside_a_picture(number: &str, code: Option<&str>) -> DocumentTree {
    let front = "Text flows on both sides of the picture ";
    let text = format!(
        "\u{FFFC}{front}{number} {}",
        "and goes on behind it ".repeat(20)
    );
    let start = (3 + front.len()) as u32;
    let mut doc = DocumentTree::from_text(&"\u{000C}".repeat(11));
    let field = |code: &str| engine::Field {
        start,
        end: start + number.len() as u32,
        instruction: code.into(),
        span: None,
        source: None,
    };
    let picture = engine::InlineObject {
        at: 0,
        kind: engine::InlineKind::Image {
            rel_id: "nge_float_1".to_string(),
            width_emu: 914_400,
            height_emu: 457_200,
            media_key: None,
            framing: Default::default(),
        },
        anchor: Some(Box::new(engine::FloatAnchor {
            position_h: engine::HPosition {
                relative_from: engine::HRelativeFrom::Column,
                offset: engine::FloatOffset::Emu(1_371_600),
            },
            wrap: engine::WrapKind::Square,
            ..engine::FloatAnchor::default()
        })),
        source_xml: None,
        drawing: None,
        look: None,
    };
    doc.blocks
        .push_back(engine::Block::Paragraph(engine::Paragraph {
            text,
            fields: code.map(field).into_iter().collect(),
            inline_objects: vec![picture],
            ..Default::default()
        }));
    doc
}

#[test]
fn a_value_beside_a_float_flows_around_it() {
    let laid = |doc: DocumentTree| {
        let e = at_scale_1(doc);
        let (pages, _, paths, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(info.degradations.is_empty(), "{:?}", info.degradations);
        let (page, on) = (pages.last().expect("a page"), paths.last().expect("one"));
        let pb = page.blocks.last().expect("a block").as_paragraph();
        let pb = pb.expect("text").clone();
        let source = e.undo.current().paragraph_at_path(on.last().expect("one"));
        let float = page.floats.first().map(|f| (f.at, f.origin));
        (painted_lines(&pb, source.expect("it")), pb, float)
    };
    let (live, pb, float) = laid(beside_a_picture("1", Some("PAGE")));
    let (said, plain, beside) = laid(beside_a_picture("12", None));
    assert!(pb.lines.iter().any(|l| !l.segments.is_empty()), "beside it");
    assert!(live.concat().contains("picture 12 and"), "{live:?}");
    assert_eq!(live, said);
    let places =
        |pb: &ParagraphBox| -> Vec<_> { pb.lines.iter().map(|l| (l.origin, l.width)).collect() };
    assert_eq!(places(&pb), places(&plain));
    assert_eq!(float, beside);
}

/// The cells of a row over a page break: every part shows its own page.
#[test]
fn a_cell_over_a_page_break_shows_the_number_of_each_page() {
    let cell = |content: &str| format!("<w:tc><w:tcPr/>{content}</w:tc>");
    let long = paragraph(&[
        run(&words(80)),
        page_field("5"),
        run(&words(250)),
        page_field("5"),
    ]);
    let table = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4680\"/><w:gridCol w:w=\"4680\"/>\
         </w:tblGrid><w:tr>{}{}</w:tr></w:tbl>",
        cell(&long),
        cell(&paragraph(&[page_field("7")])),
    );
    let mut e = open(&[table, paragraph(&[run("after")])].concat());
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    assert_eq!(pages.len(), 2, "the row stands on two pages");
    apply(&mut e, Command::UpdateFields);
    let engine::Block::Table(t) = &e.undo.current().blocks[0] else {
        panic!("a table");
    };
    let text = |c: usize| {
        let paragraph = t.rows[0].cells[c].blocks[0].as_paragraph();
        paragraph.expect("text").text.clone()
    };
    assert!(
        text(0).contains("[1]") && text(0).ends_with("[2]"),
        "{}",
        text(0)
    );
    assert_eq!(text(1), "[1]");
}

/// A number that moves to the next page when it says this one, and back when
/// it says the next: the rounds end, and the layout says so.
#[test]
fn a_number_that_settles_nowhere_ends_with_a_note() {
    let roman = "<w:pgNumType w:fmt=\"upperRoman\"/>";
    let front = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>".repeat(7);
    let laid = |content: &[String]| {
        let body = [front.clone(), paragraph(content)].concat();
        let mut e = at_scale_1(DocumentTree::from_text(""));
        apply(
            &mut e,
            Command::OpenDocument {
                bytes: settings_docx(&body, &sect("", LETTER, INCH, roman), "", ""),
                format: DocFormat::Docx,
                name: Some("roman.docx".into()),
                defaults: None,
                limits: None,
                password: None,
            },
        );
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        (e, pages, info.degradations)
    };
    /* The words the eighth page has room for. */
    let (_, pages, _) = laid(&[run(&words(900))]);
    let eighth = pages[7].blocks.last().expect("text").as_paragraph();
    let line = eighth.expect("text").lines.last().expect("a line").clone();
    let end = line.runs.iter().map(|r| r.source_range.end).max();
    let all = words(900);
    let (before, behind) = all.split_at(end.expect("text") as usize);
    let before = before.trim_end().rsplit_once(' ').expect("words").0;

    let mut unsettled = 0;
    for narrow in 1..24 {
        let fill = format!("{before} {}", "i".repeat(narrow));
        let content = [run(&fill), field("PAGE", "I"), run(" "), run(behind)];
        let (_, pages, notes) = laid(&content);
        assert_eq!(pages.len(), 9, "{narrow}");
        let capped = |n: &LayoutDegraded| n.reason == LayoutDegradeReason::PageRefCap;
        assert!(notes.iter().all(capped), "{notes:?}");
        assert!(notes.len() <= 1, "said once: {notes:?}");
        unsettled += notes.len();
    }
    assert!(unsettled > 0, "one of them has no page to stay on");
}

/// A table with a live value in every row, some of which need a line more:
/// an update stores the page each row stands on.
#[test]
fn every_row_of_a_table_shows_the_page_it_stands_on() {
    let front = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>".repeat(9);
    let words = "a number that stands at the end ".repeat(3);
    let row = |n: usize| {
        let text = paragraph(&[run(&"i".repeat(n % 30)), run(&words), page_field("1")]);
        format!("<w:tr><w:tc><w:tcPr/>{text}</w:tc></w:tr>")
    };
    let rows: String = (0..60).map(row).collect();
    let table =
        format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2400\"/></w:tblGrid>{rows}</w:tbl>");
    let mut e = open(&[front, table, paragraph(&[run("after")])].concat());
    let (_, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    apply(&mut e, Command::UpdateFields);
    let doc = e.undo.current();
    let engine::Block::Table(t) = &doc.blocks[doc.blocks.len() - 2] else {
        panic!("a table");
    };
    let number = |row: &engine::TableRow| -> u32 {
        let text = &row.cells[0].blocks[0].as_paragraph().expect("text").text;
        let from = text.rfind('[').expect("a number") + 1;
        text[from..text.len() - 1].parse().expect("a number")
    };
    let numbers: Vec<u32> = t.rows.iter().map(number).collect();
    assert_eq!(numbers[0], 10);
    assert!(numbers.is_sorted() && numbers[59] > 10, "{numbers:?}");
}

/// The caret stays behind the text it stood behind when an update makes the
/// numbers in front of it longer or shorter, in the body and in a story.
#[test]
fn an_update_leaves_the_caret_behind_the_same_text() {
    let field = |start, end, code: &str| engine::Field {
        start,
        end,
        instruction: code.into(),
        span: None,
        source: None,
    };
    let mut p = engine::Paragraph {
        text: "1000 of 1 pages".into(),
        ..Default::default()
    };
    p.fields = vec![field(0, 4, "PAGE"), field(8, 9, "NUMPAGES")];
    let mut doc = DocumentTree::from_text(&"\u{000C}".repeat(10));
    doc.blocks.push_front(engine::Block::Paragraph(p.clone()));
    let after = [(4, 1), (8, 5), (9, 7), (12, 10), (15, 13)];
    for (at, now) in after {
        let mut e = tests::test_engine_with_doc(doc.clone());
        e.selection = Some(SelectionState {
            anchor: bpos_top(0, 0),
            caret: bpos_top(0, at),
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
        apply(&mut e, Command::UpdateFields);
        let text = &e.undo.current().nth_paragraph(0).expect("text").text;
        assert_eq!(text, "1 of 10 pages");
        let sel = e.selection.as_ref().expect("a selection");
        assert_eq!((sel.anchor.offset, sel.caret.offset), (0, now), "from {at}");
    }
}
