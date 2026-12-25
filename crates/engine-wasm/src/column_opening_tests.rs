//! Issue #1275 — the space above a paragraph that opens a further column.
//! Measured in Word's PDF: on top of a page nothing is left of it; in columns
//! that begin below other text it stands as far below the space of the
//! paragraph in front of it as under that paragraph.

use super::shared_page_tests::{apply, at_scale_1, build};
use super::*;
use format_docx::test_fixtures::settings_docx;

const PAGE: &str = "<w:pgSz w:w=\"6000\" w:h=\"4000\"/><w:pgMar w:top=\"400\" w:right=\"400\" \
     w:bottom=\"400\" w:left=\"400\" w:header=\"100\" w:footer=\"100\" w:gutter=\"0\"/>";

/// Columns below a title of 20 pt, or on top of the page.
struct Case {
    after: u32,
    before: u32,
    title: bool,
    columns: u32,
    /// The paragraph begins with a column break.
    breaks: bool,
    /// Text in one column follows on the same page.
    levelled: bool,
}

const CASE: Case = Case {
    after: 0,
    before: 8,
    title: true,
    columns: 2,
    breaks: false,
    levelled: false,
};

fn spacing(before: u32, after: u32) -> String {
    let (before, after) = (before * 20, after * 20);
    format!(
        "<w:spacing w:before=\"{before}\" w:after=\"{after}\" w:line=\"240\" w:lineRule=\"exact\"/>"
    )
}

fn section(kind: &str, columns: u32) -> String {
    format!(
        "<w:sectPr><w:type w:val=\"{kind}\"/>{PAGE}<w:cols w:num=\"{columns}\" w:space=\"400\"/>\
         </w:sectPr>"
    )
}

fn paragraph(text: &str, props: &str) -> String {
    format!("<w:p><w:pPr>{props}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// How far below the first line of the first column that of every further one
/// stands.
fn opens(case: Case) -> Vec<f32> {
    let Case {
        after,
        before,
        title,
        columns,
        breaks,
        levelled,
    } = case;
    let mut body = String::new();
    if title {
        let props = "<w:spacing w:line=\"400\" w:lineRule=\"exact\"/>".to_owned();
        body += &paragraph("title", &(props + &section("nextPage", 1)));
    }
    let lines = match (title, breaks || levelled) {
        (_, true) => 4,
        (true, false) => 11,
        (false, false) => 13,
    };
    for column in 1..columns {
        for line in 1..=lines {
            let above = if column > 1 && line == 1 { before } else { 0 };
            let below = if line == lines { after } else { 0 };
            body += &paragraph("line", &spacing(above, below));
        }
    }
    let opening = paragraph("opens", &spacing(before, 0));
    body += &match breaks {
        true => opening.replacen("<w:r>", "<w:r><w:br w:type=\"column\"/></w:r><w:r>", 1),
        false => opening,
    };
    let kind = if title { "continuous" } else { "nextPage" };
    let mut last = section(kind, columns);
    if levelled {
        for _ in 0..2 {
            body += &paragraph("line", &spacing(0, 0));
        }
        body += &paragraph("line", &(spacing(0, 0) + &section(kind, columns)));
        last = section("continuous", 1);
    }
    body += &paragraph("end", &spacing(0, 0));

    let mut e = at_scale_1(DocumentTree::from_text(""));
    let open = Command::OpenDocument {
        bytes: settings_docx(&body, &last, "", ""),
        format: DocFormat::Docx,
        name: Some("columns.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    apply(&mut e, open);
    let pages = build(&e);
    assert_eq!(pages.len(), 1, "all of it on one page");
    let placed = pages[0].blocks.iter().skip(usize::from(title));
    /* The first line of each column with text in it. */
    let mut tops: Vec<(f32, f32)> = Vec::new();
    for block in placed {
        let Some(p) = block.as_paragraph() else {
            continue;
        };
        let shows = p
            .lines
            .iter()
            .any(|l| l.runs.iter().any(|r| !r.glyphs.is_empty()));
        let at = block.origin();
        if shows && !tops.iter().any(|(x, _)| (x - at.x).abs() < 1.0) {
            tops.push((at.x, at.y));
        }
    }
    tops[1..].iter().map(|(_, y)| y - tops[0].1).collect()
}

fn assert_opens(case: Case, expected: &[f32]) {
    let found = opens(case);
    let same = |(a, b): (&f32, &f32)| (a - b).abs() < 0.05;
    assert!(
        found.len() == expected.len() && found.iter().zip(expected).all(same),
        "{found:?}, Word: {expected:?}"
    );
}

#[test]
fn a_column_below_other_text_keeps_the_space_between_two_paragraphs() {
    let spaces = |after, before| Case {
        after,
        before,
        ..CASE
    };
    assert_opens(spaces(6, 8), &[2.0]);
    assert_opens(spaces(0, 8), &[8.0]);
    assert_opens(spaces(12, 8), &[0.0]);
    assert_opens(Case { columns: 3, ..CASE }, &[8.0, 8.0]);
}

#[test]
fn on_top_of_a_page_nothing_is_left_of_it() {
    for (after, before) in [(6, 8), (0, 8)] {
        let title = false;
        assert_opens(
            Case {
                after,
                before,
                title,
                ..CASE
            },
            &[0.0],
        );
    }
}

#[test]
fn so_it_is_behind_a_column_break() {
    for (title, space) in [(true, 2.0), (false, 0.0)] {
        assert_opens(
            Case {
                after: 6,
                title,
                breaks: true,
                ..CASE
            },
            &[space],
        );
    }
}

/// Columns that are made even stand below the text like others.
#[test]
fn a_levelled_column_keeps_it_too() {
    let levelled = Case {
        after: 6,
        levelled: true,
        ..CASE
    };
    assert_opens(levelled, &[2.0]);
}
