//! Issue #947 — `Command::GetChart` / `Command::SetChart`: a chart says other
//! numbers wherever it stands, the workbook in the file says them too, and
//! undo, recovery, copies and a save know what it said when.

use super::picture_command_tests::{apply, send, text_doc, undo_depth};
use super::picture_wrap_tests::saved;
use super::*;
use bridge::{ChartData, ChartKind, ChartLegendPlace, ImageRect};
use format_docx::test_fixtures as fx;
use std::io::Read;

/// The files of a package, in its order.
pub(super) fn opc_entries(package: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("a package");
    (0..zip.len())
        .map(|i| {
            let mut file = zip.by_index(i).expect("a file");
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).expect("its bytes");
            (file.name().to_string(), bytes)
        })
        .collect()
}

fn open(bytes: Vec<u8>) -> Command {
    Command::OpenDocument {
        bytes,
        format: bridge::DocFormat::Docx,
        name: Some("report.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    }
}

pub(super) fn opened(bytes: Vec<u8>) -> Engine {
    let mut e = tests::test_engine_with_doc(text_doc());
    apply(&mut e, open(bytes));
    e
}

pub(super) fn pictures(e: &mut Engine) -> Vec<ImageRect> {
    match apply(e, Command::GetImageRects) {
        Event::ImageRects { images } => images,
        other => panic!("{other:?}"),
    }
}

pub(super) fn get(e: &mut Engine, im: &ImageRect) -> (Option<ChartData>, bool) {
    let cmd = Command::GetChart {
        path: im.path.clone(),
        at: im.at,
        story: im.story.clone(),
    };
    match apply(e, cmd) {
        Event::ChartData { data, locked } => (data, locked),
        other => panic!("{other:?}"),
    }
}

pub(super) fn set(im: &ImageRect, data: ChartData) -> Command {
    Command::SetChart {
        path: im.path.clone(),
        at: im.at,
        data,
        story: im.story.clone(),
    }
}

/// The first number of the chart `n` as the page draws it.
fn first(e: &Engine, n: usize) -> f64 {
    let doc = e.undo.current();
    let mut parts = std::collections::BTreeSet::new();
    doc.chart_parts(&mut parts);
    let part = parts.into_iter().nth(n).expect("a chart");
    let spec = &doc.charts.as_ref().expect("charts")[&part];
    spec.series().next().expect("a series").values[0].expect("a number")
}

pub(super) fn entry<'a>(entries: &'a [(String, Vec<u8>)], name: &str) -> &'a [u8] {
    let found = entries.iter().find(|(n, _)| n == name);
    &found.unwrap_or_else(|| panic!("{name}")).1
}

/// The sheet of the workbook `name` in the file `docx`.
pub(super) fn sheet(docx: &[u8], name: &str) -> String {
    let files = opc_entries(docx);
    let book = opc_entries(entry(&files, name));
    String::from_utf8(entry(&book, "xl/worksheets/sheet1.xml").to_vec()).expect("text")
}

#[test]
fn a_number_is_changed_saved_and_taken_back() {
    let source = fx::chart_data_docx();
    let mut e = opened(source.clone());
    let im = pictures(&mut e).remove(0);
    let (data, locked) = get(&mut e, &im);
    let mut data = data.expect("a chart");
    assert!(!locked);
    assert_eq!(data.kind, Some(ChartKind::Column));
    assert_eq!(data.legend, Some(ChartLegendPlace::Bottom));
    assert_eq!(data.series[0].values[0], Some(4.3));
    let depth = undo_depth(&e);
    e.pending_announcements.clear();
    apply(&mut e, set(&im, data.clone()));
    assert_eq!(undo_depth(&e), depth, "no step for what it says already");
    assert!(e.pending_announcements.is_empty());

    data.series[0].values[0] = Some(8.5);
    data.title = Some("المبيعات".into());
    apply(&mut e, set(&im, data.clone()));
    assert_eq!(undo_depth(&e), depth + 1, "one step");
    let said: Vec<&str> = (e.pending_announcements.iter())
        .map(|(_, words)| words.as_str())
        .collect();
    assert_eq!(said, ["Chart data changed"]);
    assert_eq!(get(&mut e, &im).0.as_ref(), Some(&data));
    assert_eq!(first(&e, 0), 8.5);
    let node = format!("{:?}", e.build_a11y_nodes());
    assert!(node.contains("Column chart: المبيعات"), "{node}");

    /* The file: the part, the workbook, and nothing else is new. */
    let new = saved(&mut e);
    let (old, now) = (opc_entries(&source), opc_entries(&new));
    let names = |all: &[(String, Vec<u8>)]| -> Vec<String> {
        let mut names: Vec<String> = all.iter().map(|(n, _)| n.clone()).collect();
        names.sort();
        names
    };
    assert_eq!(names(&old), names(&now));
    for (name, bytes) in &old {
        let changed = name == "word/charts/chart1.xml" || name == fx::CHART_WORKBOOK_ENTRY;
        assert_eq!(entry(&now, name) != bytes, changed, "{name}");
    }
    assert!(sheet(&new, fx::CHART_WORKBOOK_ENTRY).contains("<v>8.5</v>"));
    let mut again = opened(new);
    let im2 = pictures(&mut again).remove(0);
    assert_eq!(get(&mut again, &im2), (Some(data.clone()), false));

    apply(&mut e, Command::Undo);
    assert_eq!(first(&e, 0), 4.3);
    let back = opc_entries(&saved(&mut e));
    for (name, bytes) in &old {
        assert!(entry(&back, name) == bytes, "{name}: as it was opened");
    }
    apply(&mut e, Command::Redo);
    assert_eq!(first(&e, 0), 8.5);
}

/// Every step of the history shows what the chart said then, after a crash
/// too; the journal's own command does the same again.
#[test]
fn a_recovery_knows_what_it_said_when() {
    let mut e = opened(fx::chart_data_docx());
    let im = pictures(&mut e).remove(0);
    let mut data = get(&mut e, &im).0.expect("a chart");
    for v in [5.0, 6.0] {
        data.series[0].values[0] = Some(v);
        apply(&mut e, set(&im, data.clone()));
    }
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    data.series[0].values[0] = Some(7.0);
    let mut cold = tests::test_engine_with_doc(text_doc());
    let recover = Command::Recover {
        snapshot,
        log_tail: vec![set(&im, data)],
        renderer_downgrade: None,
        package: None,
    };
    apply(&mut cold, recover);
    /* The shell loads the fonts again. */
    let mut fresh = tests::test_engine_with_doc(text_doc());
    std::mem::swap(&mut cold.fonts, &mut fresh.fonts);
    for v in [7.0, 6.0, 5.0] {
        assert_eq!(first(&cold, 0), v);
        apply(&mut cold, Command::Undo);
    }
    assert_eq!(first(&cold, 0), 4.3);
    apply(&mut cold, Command::Redo);
    assert_eq!(first(&cold, 0), 5.0);
    assert!(sheet(&saved(&mut cold), fx::CHART_WORKBOOK_ENTRY).contains("<v>5</v>"));
}

/// The whole document as our own clipboard holds it.
pub(super) fn copied(e: &mut Engine) -> String {
    apply(e, Command::SelectAll);
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    let Event::ClipboardPayload { html, own_html, .. } = apply(e, copy) else {
        panic!("a clipboard");
    };
    own_html.unwrap_or(html)
}

/// Pasted into another document the chart has its numbers in itself; in a
/// header it is changed while the header is edited.
#[test]
fn a_chart_in_a_header_is_changed_there() {
    let html = copied(&mut opened(fx::chart_data_docx()));
    let mut e = tests::test_engine_with_doc(text_doc());
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    apply(&mut e, enter);
    apply(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let im = pictures(&mut e).remove(0);
    assert_eq!(im.band, Some(bridge::HeaderFooterArea::Header));
    assert!(im.chart);
    let (Some(mut data), false) = get(&mut e, &im) else {
        panic!("its numbers can be changed");
    };
    data.series[1].values[3] = None;
    data.series[0].values[0] = Some(42.0);
    apply(&mut e, set(&im, data.clone()));
    assert_eq!(get(&mut e, &im).0, Some(data));
    assert_eq!(first(&e, 0), 42.0);
    apply(&mut e, Command::Undo);
    assert_eq!(first(&e, 0), 4.3);
    apply(&mut e, Command::Redo);
    apply(&mut e, Command::ExitHeaderFooter);
    assert_eq!(first(&opened(saved(&mut e)), 0), 42.0);
}

/// A copy has the numbers of its original and goes its own way after an edit:
/// a workbook of its own, and the other chart keeps both.
#[test]
fn a_copy_gets_a_workbook_of_its_own() {
    let mut e = opened(fx::chart_data_docx());
    let html = copied(&mut e);
    let end = Command::MoveCaret {
        direction: bridge::MoveDirection::DocEnd,
        extend: false,
    };
    apply(&mut e, end);
    apply(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let all = pictures(&mut e);
    assert_eq!(all.len(), 2);
    let mut data = get(&mut e, &all[1]).0.expect("a chart");
    data.series[0].values[0] = Some(99.0);
    apply(&mut e, set(&all[1], data));
    let told = |e: &mut Engine, im: &ImageRect| get(e, im).0.unwrap().series[0].values[0];
    assert_eq!(told(&mut e, &all[0]), Some(4.3));
    assert_eq!(told(&mut e, &all[1]), Some(99.0));
    let new = saved(&mut e);
    assert!(sheet(&new, fx::CHART_WORKBOOK_ENTRY).contains("<v>4.3</v>"));
    assert!(sheet(&new, "word/embeddings/nge_sheet_1.xlsx").contains("<v>99</v>"));
    let mut again = opened(new);
    let all = pictures(&mut again);
    assert_eq!(told(&mut again, &all[0]), Some(4.3));
    assert_eq!(told(&mut again, &all[1]), Some(99.0));
    assert!(!get(&mut again, &all[1]).1, "and can be changed again");
}

/// What cannot be done is refused in words, and nothing changes.
#[test]
fn refusals_leave_the_document_alone() {
    let mut e = opened(fx::charts_docx());
    let all = pictures(&mut e);
    let depth = undo_depth(&e);
    /* Points with x values of their own, and a kind that is not drawn. */
    for im in [&all[7], &all[9]] {
        assert_eq!(get(&mut e, im), (None, false));
    }
    let good = get(&mut e, &all[0]).0.expect("a chart");
    let mut endless = good.clone();
    endless.series[0].values[0] = Some(f64::INFINITY);
    let mut empty = good.clone();
    empty.series.clear();
    let mut beside = all[0].clone();
    beside.at += 1;
    let cases = [
        (
            set(&all[7], good.clone()),
            bridge::ErrorKind::UnsupportedHere,
        ),
        (set(&all[0], endless), bridge::ErrorKind::InvalidArgument),
        (set(&all[0], empty), bridge::ErrorKind::OutOfRange),
        (set(&beside, good), bridge::ErrorKind::NoSuchTarget),
    ];
    for (cmd, want) in cases {
        let evt = send(&mut e, cmd);
        assert!(
            matches!(&evt, Event::Error { kind: Some(kind), .. } if *kind == want),
            "{evt:?}"
        );
        assert_eq!(undo_depth(&e), depth);
    }
}

/// Every chart of the file takes another row, says it on the page and in the
/// file.
#[test]
fn every_kind_of_the_file_is_changed_and_drawn() {
    let mut e = opened(fx::charts_docx());
    let all = pictures(&mut e);
    for (i, im) in all.iter().enumerate() {
        let (Some(mut data), _) = get(&mut e, im) else {
            assert!(i == 7 || i == 9, "chart {i}");
            continue;
        };
        data.categories.push("More".into());
        for s in &mut data.series {
            s.values.push(Some(12.0));
        }
        data.labels = true;
        apply(&mut e, set(im, data.clone()));
        assert_eq!(get(&mut e, im).0, Some(data), "chart {i}");
    }
    let mut again = opened(saved(&mut e));
    for (i, im) in all.iter().enumerate() {
        assert_eq!(get(&mut again, im), get(&mut e, im), "chart {i}");
    }
}
