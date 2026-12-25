//! Issue #1396 - a chart and its copies in one document. Two charts may show
//! the numbers of one workbook; whichever of them is changed, the saved file
//! has a workbook with the right numbers for each, in Word's words: "Edit
//! Data" finds what the chart shows.

use super::chart_commands_tests::{copied, entry, get, opc_entries, opened, pictures, set, sheet};
use super::picture_command_tests::{apply, text_doc};
use super::picture_wrap_tests::saved;
use super::text_box_object_tests::select;
use super::*;
use bridge::{ChartData, ChartKind, ChartLegendPlace, ChartSeriesData};
use format_docx::test_fixtures as fx;
use std::collections::BTreeSet;

/// Put a chart whose first number is `n` in at the caret.
fn insert(n: f64) -> Command {
    Command::InsertChart {
        data: ChartData {
            kind: Some(ChartKind::Column),
            title: None,
            legend: Some(ChartLegendPlace::Bottom),
            labels: false,
            categories: vec!["North".into(), "East".into()],
            series: vec![ChartSeriesData {
                name: "Goal".into(),
                values: vec![Some(n), Some(2.5)],
                source: None,
            }],
        },
    }
}

/// The first number of every chart, in the order of the page.
fn told(e: &mut Engine) -> Vec<f64> {
    let mut out = Vec::new();
    for im in pictures(e) {
        let (data, locked) = get(e, &im);
        assert!(!locked, "its numbers can be changed");
        let data = data.expect("a chart");
        out.push(data.series[0].values[0].expect("a number"));
    }
    out
}

/// The chart `n` of the page says `value` in the place of its first number.
fn change(e: &mut Engine, n: usize, value: f64) {
    let im = pictures(e).swap_remove(n);
    let mut data = get(e, &im).0.expect("a chart");
    data.series[0].values[0] = Some(value);
    apply(e, set(&im, data));
}

/// `html` behind all there is.
fn paste_behind(e: &mut Engine, html: String) {
    let end = Command::MoveCaret {
        direction: bridge::MoveDirection::DocEnd,
        extend: false,
    };
    apply(e, end);
    apply(
        e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
}

/// A document whose only chart stands in it twice.
fn twice() -> Engine {
    let mut e = opened(fx::chart_data_docx());
    let html = copied(&mut e);
    paste_behind(&mut e, html);
    assert_eq!(told(&mut e), [4.3, 4.3]);
    e
}

/// The value of the attribute `name` in the tag that begins `at`.
fn value<'a>(at: &'a str, name: &str) -> Option<&'a str> {
    let tag = &at[..at.find('>')?];
    let (_, rest) = tag.split_once(&format!(" {name}=\""))?;
    rest.split('"').next()
}

/// The first number of every chart of the file, sorted. The package is one
/// Word takes: every file is there once, has one content type and one only,
/// and no relationship leads nowhere. Every chart leads to a workbook, and
/// that says the chart's number.
fn in_the_file(docx: &[u8]) -> Vec<f64> {
    let files = opc_entries(docx);
    let names: BTreeSet<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names.len(), files.len(), "every file once");
    let text = |name: &str| String::from_utf8(entry(&files, name).to_vec()).expect("text");

    let types = text("[Content_Types].xml");
    let said = |what: &str, by: &str| -> Vec<String> {
        let rows = types.split(what).skip(1);
        let name = |r| value(r, by).expect("a name").trim_start_matches('/');
        rows.map(|r| name(r).to_ascii_lowercase()).collect()
    };
    let (parts, extensions) = (said("<Override", "PartName"), said("<Default", "Extension"));
    for list in [&parts, &extensions] {
        let once: BTreeSet<&String> = list.iter().collect();
        assert_eq!(once.len(), list.len(), "one type each: {list:?}");
    }

    let mut books: Vec<(String, String)> = Vec::new();
    for rels in names.iter().filter(|n| n.ends_with(".rels")) {
        let (folder, part) = rels.split_once("_rels/").expect("a folder");
        for row in text(rels).split("<Relationship ").skip(1) {
            let row = format!(" {row}");
            if value(&row, "TargetMode") == Some("External") {
                continue;
            }
            let target = value(&row, "Target").expect("a target");
            let mut path: Vec<&str> = match target.starts_with('/') {
                true => Vec::new(),
                false => folder.split('/').filter(|s| !s.is_empty()).collect(),
            };
            for step in target.split('/').filter(|s| !s.is_empty()) {
                match step {
                    ".." => drop(path.pop()),
                    step => path.push(step),
                }
            }
            let led = path.join("/");
            assert!(names.contains(led.as_str()), "{rels} leads to {led}");
            if led.ends_with(".xlsx") {
                let typed = parts.contains(&led.to_ascii_lowercase());
                assert!(typed || extensions.contains(&"xlsx".to_string()));
                books.push((format!("{folder}{}", part.trim_end_matches(".rels")), led));
            }
        }
    }

    let charts = names
        .iter()
        .filter(|n| n.starts_with("word/charts/") && n.ends_with(".xml"));
    let mut out: Vec<f64> = Vec::new();
    for chart in charts {
        let xml = text(chart);
        let values = &xml[xml.find("<c:val>").expect("numbers")..];
        let number = |src: &str, open: &str| -> f64 {
            let (_, rest) = src.split_once(open).expect("a number");
            rest.split('<')
                .next()
                .expect("text")
                .parse()
                .expect("a number")
        };
        let shown = number(values, "<c:v>");
        let (_, book) = books
            .iter()
            .find(|(c, _)| c == chart)
            .unwrap_or_else(|| panic!("{chart} has no workbook"));
        let sheet = sheet(docx, book);
        let cell = &sheet[sheet.find("r=\"B2\"").expect("its cell")..];
        assert_eq!(number(cell, "<v>"), shown, "{chart} and {book}");
        out.push(shown);
    }
    out.sort_by(f64::total_cmp);
    out
}

/// The original or the copy, whichever is changed: each has its workbook, and
/// a second change stays with the chart it was made to.
#[test]
fn either_of_two_charts_over_one_workbook_is_changed() {
    for n in [0, 1] {
        let mut e = twice();
        assert_eq!(in_the_file(&saved(&mut e)), [4.3, 4.3]);
        change(&mut e, n, 99.0);
        let mut want = [4.3, 4.3];
        want[n] = 99.0;
        assert_eq!(told(&mut e), want);
        let new = saved(&mut e);
        assert_eq!(in_the_file(&new), [4.3, 99.0], "chart {n}");

        let mut again = opened(new);
        assert_eq!(told(&mut again), want);
        change(&mut again, 1 - n, 7.0);
        want[1 - n] = 7.0;
        let newer = saved(&mut again);
        assert_eq!(in_the_file(&newer), [7.0, 99.0], "chart {n}");
        assert_eq!(told(&mut opened(newer)), want);

        apply(&mut e, Command::Undo);
        assert_eq!(told(&mut e), [4.3, 4.3]);
        assert_eq!(in_the_file(&saved(&mut e)), [4.3, 4.3], "and back");
    }
}

/// Both came with the file and share its workbook: no object names a part by
/// its name.
#[test]
fn a_file_with_two_charts_over_one_workbook() {
    let file = saved(&mut twice());
    for n in [0, 1] {
        let mut e = opened(file.clone());
        change(&mut e, n, 99.0);
        let new = saved(&mut e);
        assert_eq!(in_the_file(&new), [4.3, 99.0], "chart {n}");
        let mut want = [4.3, 4.3];
        want[n] = 99.0;
        assert_eq!(told(&mut opened(new)), want);
    }
}

/// The copy is deleted before the chart is changed.
#[test]
fn a_chart_whose_copy_is_gone_is_changed() {
    let mut e = twice();
    let copy = pictures(&mut e).swap_remove(1);
    apply(&mut e, select(&copy));
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert_eq!(told(&mut e), [4.3]);
    change(&mut e, 0, 99.0);
    let new = saved(&mut e);
    assert_eq!(in_the_file(&new), [99.0]);
    assert_eq!(told(&mut opened(new)), [99.0]);
}

/// A chart put in here is in no package: its copy finds its workbook in the
/// document.
#[test]
fn a_new_chart_is_copied_beside_itself() {
    let mut e = tests::test_engine_with_doc(text_doc());
    apply(&mut e, insert(3.0));
    let html = copied(&mut e);
    paste_behind(&mut e, html);
    assert_eq!(told(&mut e), [3.0, 3.0]);
    let new = saved(&mut e);
    assert_eq!(in_the_file(&new), [3.0, 3.0]);
    assert_eq!(told(&mut opened(new)), [3.0, 3.0]);

    change(&mut e, 1, 8.0);
    let new = saved(&mut e);
    assert_eq!(in_the_file(&new), [3.0, 8.0]);
    assert_eq!(told(&mut opened(new)), [3.0, 8.0]);
}

/// The chart `n` of the page as the clipboard holds it for this page.
fn copy_of(e: &mut Engine, n: usize) -> String {
    let im = pictures(e).swap_remove(n);
    apply(e, select(&im));
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    match apply(e, copy) {
        Event::ClipboardPayload { html, own_html, .. } => own_html.unwrap_or(html),
        other => panic!("{other:?}"),
    }
}

/// The copy of a changed chart says what the chart says now, in a workbook
/// with the same numbers, and not what the document was opened with.
#[test]
fn a_changed_chart_is_copied_as_it_is_now() {
    let mut e = twice();
    change(&mut e, 0, 99.0);
    let html = copy_of(&mut e, 0);
    paste_behind(&mut e, html);
    assert_eq!(told(&mut e), [99.0, 4.3, 99.0]);
    assert_eq!(in_the_file(&saved(&mut e)), [4.3, 99.0, 99.0]);

    change(&mut e, 2, 5.0);
    let new = saved(&mut e);
    assert_eq!(in_the_file(&new), [4.3, 5.0, 99.0]);
    assert_eq!(told(&mut opened(new)), [99.0, 4.3, 5.0]);
}

/// Cut and put in elsewhere it is the same chart.
#[test]
fn a_changed_chart_is_moved_as_it_is_now() {
    let mut e = twice();
    change(&mut e, 0, 99.0);
    let html = copy_of(&mut e, 0);
    let delete = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    apply(&mut e, delete);
    assert_eq!(told(&mut e), [4.3]);
    paste_behind(&mut e, html);
    assert_eq!(told(&mut e), [4.3, 99.0]);
    let new = saved(&mut e);
    assert_eq!(in_the_file(&new), [4.3, 99.0]);
    assert_eq!(told(&mut opened(new)), [4.3, 99.0]);
}

/// Another program gets a file with the copied chart: the numbers of now are
/// in its workbook too, and a chart that was put in here brings one.
#[test]
fn another_program_gets_a_copied_chart_with_its_workbook() {
    let mut changed = twice();
    change(&mut changed, 0, 99.0);
    let mut alone = opened(fx::chart_data_docx());
    change(&mut alone, 0, 7.0);
    let mut new = tests::test_engine_with_doc(text_doc());
    apply(&mut new, insert(3.0));
    for (e, n) in [(&mut changed, 99.0), (&mut alone, 7.0), (&mut new, 3.0)] {
        let im = pictures(e).swap_remove(0);
        apply(e, select(&im));
        let copy = Command::GetSelectionAsClipboard {
            include_docx: Some(true),
        };
        let Event::ClipboardPayload { docx_fragment, .. } = apply(e, copy) else {
            panic!("a clipboard");
        };
        assert_eq!(in_the_file(&docx_fragment), [n]);
        assert_eq!(told(&mut opened(docx_fragment)), [n]);
    }
}
