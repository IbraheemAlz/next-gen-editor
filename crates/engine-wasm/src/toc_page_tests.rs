//! Issues #154 / #147 — the page a table of contents names for a heading is
//! the one it is on, as its number shows there: behind balanced columns, in a
//! section numbered in Roman numerals or letters, in a table cell, in the
//! part of a paragraph that a page break moved on.

use super::review_record_tests::{parts, save};
use super::shared_page_tests::{CONTINUOUS, INCH, LETTER, apply, at_scale_1, sect};
use super::*;
use format_docx::test_fixtures::settings_docx;

fn words(n: usize) -> String {
    let word = |i: usize| format!("word{i:03}");
    (0..n).map(word).collect::<Vec<_>>().join(" ")
}

fn paragraph(style: &str, text: &str, sect: &str) -> String {
    let style = match style {
        "" => String::new(),
        s => format!("<w:pStyle w:val=\"{s}\"/>"),
    };
    format!("<w:p><w:pPr>{style}{sect}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn heading(text: &str) -> String {
    paragraph("Heading1", text, "")
}

/// `body` opened with a table of contents in front.
fn open(body: &str, last: &str) -> Engine {
    let mut e = at_scale_1(DocumentTree::from_text(""));
    let open = Command::OpenDocument {
        bytes: settings_docx(body, last, "", ""),
        format: DocFormat::Docx,
        name: Some("contents.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    apply(&mut e, open);
    let insert = Command::InsertToc {
        at: Some(bridge::LogicalPos {
            path: bridge::BlockPath::top(0),
            offset: 0,
        }),
        switches: bridge::TocSwitches::default(),
    };
    apply(&mut e, insert);
    e
}

fn entries(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let r = &doc.toc_regions()[0];
    (r.first..=r.last)
        .filter_map(|b| Some(doc.nth_paragraph(b)?.text.clone()))
        .collect()
}

/// The page (counted from 1) the paragraph `text` is on.
fn page_of(e: &Engine, text: &str) -> usize {
    let doc = e.undo.current();
    let (_, _, paths, _) = e.build_pages(1.0, false, None).expect("layout");
    let is_it =
        |path: &EngineBlockPath| doc.paragraph_at_path(path).is_some_and(|p| p.text == text);
    let on = |paths: &Vec<EngineBlockPath>| paths.iter().any(is_it);
    paths.iter().position(on).expect("on a page") + 1
}

const COLUMNS: &str = "<w:cols w:num=\"2\" w:space=\"720\"/>";

#[test]
fn behind_balanced_columns_and_in_the_numbers_of_the_section() {
    let ends = |front: &str, back: &str| sect(front, LETTER, INCH, back);
    let numbered = |format: &str, start: u32| {
        let front = "<w:type w:val=\"nextPage\"/>";
        ends(
            front,
            &format!("<w:pgNumType w:fmt=\"{format}\" w:start=\"{start}\"/>"),
        )
    };
    let body = [
        heading("First"),
        paragraph("", &words(30), &ends("", "")),
        heading("Left"),
        paragraph("", &words(500), ""),
        heading("Right"),
        paragraph("", &words(60), &ends(CONTINUOUS, COLUMNS)),
        heading("After"),
        paragraph("", &words(500), ""),
        heading("Late"),
        paragraph("", "text", &ends(CONTINUOUS, "")),
        heading("Preface"),
        paragraph("", &words(700), ""),
        heading("More"),
        paragraph("", "text", &numbered("lowerRoman", 1)),
        heading("Index"),
    ]
    .concat();
    let mut e = open(&body, &numbered("upperLetter", 3));
    let pages = [
        "First", "Left", "Right", "After", "Late", "Preface", "More", "Index",
    ]
    .map(|text| page_of(&e, text));
    assert_eq!(pages, [1, 1, 2, 2, 3, 4, 5, 6]);
    let want = [
        "First\t1",
        "Left\t1",
        "Right\t2",
        "After\t2",
        "Late\t3",
        "Preface\ti",
        "More\tii",
        "Index\tC",
    ];
    assert_eq!(entries(&e), want);

    /* What a `PAGEREF` in the text says is the same, and an update with
    nothing to update is no step. */
    let steps = e.undo.depth();
    apply(&mut e, Command::UpdateFields);
    assert_eq!(
        (entries(&e), e.undo.depth()),
        (want.map(str::to_owned).to_vec(), steps)
    );
}

#[test]
fn a_heading_in_a_table_cell_and_behind_the_break_of_a_table() {
    let cell = |content: &str| {
        format!("<w:tc><w:tcPr><w:tcW w:w=\"4680\" w:type=\"dxa\"/></w:tcPr>{content}</w:tc>")
    };
    let row = |a: &str, b: &str| format!("<w:tr>{}{}</w:tr>", cell(a), cell(b));
    let text = |n: usize| paragraph("", &words(n), "");
    let rows = [
        row(&heading("In a cell"), &text(4)),
        row(&text(150), &text(4)),
        /* This row goes over the page break: the heading below the text of
        its cell is on the next page, the one beside it is not. */
        row(
            &[text(100), heading("Moved on")].concat(),
            &heading("Beside it"),
        ),
    ]
    .concat();
    let table = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"9360\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"4680\"/><w:gridCol w:w=\"4680\"/></w:tblGrid>{rows}</w:tbl>"
    );
    let body = [heading("Before"), table, heading("After")].concat();
    let e = open(&body, &sect("", LETTER, INCH, ""));
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    assert_eq!(pages.len(), 2, "the table goes over a page break");
    assert_eq!(
        entries(&e),
        [
            "Before\t1",
            "In a cell\t1",
            "Moved on\t2",
            "Beside it\t1",
            "After\t2"
        ]
    );
}

/// Issue #1111 — a page turned after the contents were inserted: the next
/// update takes the numbers to the edge of the text, in one step.
#[test]
fn an_update_takes_the_numbers_to_the_edge_of_a_turned_page() {
    let body = [heading("One"), heading("Two")].concat();
    let mut e = open(&body, &sect("", LETTER, INCH, ""));
    let stops = |e: &Engine| {
        let doc = e.undo.current();
        let r = &doc.toc_regions()[0];
        let stop = |b| doc.nth_paragraph(b).expect("an entry").props.tab_stops[0].position_pt;
        (r.first..=r.first + 1).map(stop).collect::<Vec<_>>()
    };
    assert_eq!(stops(&e), [468.0; 2]);
    for (orientation, edge) in [
        (BridgePageOrientation::Landscape, 648.0),
        (BridgePageOrientation::Portrait, 468.0),
    ] {
        let at = None;
        apply(&mut e, Command::SetPageOrientation { at, orientation });
        let steps = e.undo.depth();
        for _ in 0..2 {
            apply(&mut e, Command::UpdateFields);
            assert_eq!(stops(&e), [edge; 2]);
            assert_eq!(e.undo.depth(), steps + 1);
        }
    }
}

/// Issue #1035, part 5 — a reference to text in a table cell that has no
/// field itself.
#[test]
fn a_reference_to_text_in_a_table_cell_shows_its_page() {
    let marked = "<w:p><w:bookmarkStart w:id=\"7\" w:name=\"inCell\"/><w:r><w:t>here</w:t></w:r>\
                  <w:bookmarkEnd w:id=\"7\"/></w:p>";
    let table = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"9360\" w:type=\"dxa\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"9360\"/>\
         </w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"9360\" w:type=\"dxa\"/></w:tcPr>{marked}</w:tc></w:tr></w:tbl>"
    );
    let reference = "<w:p><w:r><w:t>See</w:t></w:r><w:fldSimple w:instr=\" PAGEREF inCell \">\
                     <w:r><w:t>9</w:t></w:r></w:fldSimple></w:p>";
    let body = [reference.to_owned(), paragraph("", &words(700), ""), table].concat();
    let mut e = open(&body, &sect("", LETTER, INCH, ""));
    apply(&mut e, Command::UpdateFields);
    let mut texts = e
        .undo
        .current()
        .blocks
        .iter()
        .filter_map(|b| b.as_paragraph());
    assert!(texts.any(|p| p.text == "See2"));
}

/// Issue #146 — a document made here brings no styles: the save defines the
/// one every paragraph of its lists names, as Word does.
#[test]
fn a_document_made_here_defines_the_styles_of_its_lists() {
    let mut e = at_scale_1(DocumentTree::from_text("One"));
    let list = Command::InsertTableOfFigures {
        label: "Figure".into(),
        with_number: true,
    };
    let caption = Command::InsertCaption {
        label: "Figure".into(),
        text: "a chart".into(),
        number: bridge::CaptionNumber::Arabic,
        above: false,
        without_label: false,
        picture: None,
        chapter: None,
    };
    let contents = Command::InsertToc {
        at: Some(bpos_top(0, 0)),
        switches: bridge::TocSwitches::default(),
    };
    let heading = Command::ApplyStyle {
        range: None,
        style_id: Some("Heading1".into()),
    };
    for command in [heading, caption, list, contents, Command::UpdateFields] {
        apply(&mut e, command);
    }
    let saved = parts(&save(&mut e));
    let (text, styles) = (&saved["word/document.xml"], &saved["word/styles.xml"]);
    let named = text.split("<w:pStyle w:val=\"").skip(1);
    let named: std::collections::BTreeSet<&str> =
        named.filter_map(|s| s.split('"').next()).collect();
    for id in &named {
        assert!(
            styles.contains(&format!("w:styleId=\"{id}\"")),
            "{id}: {styles}"
        );
    }
    assert_eq!(
        named,
        ["Caption", "Heading1", "TOC1", "TableofFigures"].into()
    );
}
