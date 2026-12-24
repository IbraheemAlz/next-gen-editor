//! Issue #947 — a chart that was not there before: its files, what a save
//! makes of them, and that it can be changed like the chart of a file.

use super::*;
use crate::media_plan::CHART_CONTENT_TYPE;
use crate::opc::limits::{PackageLimits, read_package_entries};
use crate::{read_docx, save_docx, test_fixtures as fx};
use engine::html_object::PastedObject;
use engine::{Block, BlockPath, DocumentTree, InlineKind, InlineObject, LogicalPos};
use std::sync::Arc;

const SIZE: (i64, i64) = (5_400_000, 2_880_000);

const KINDS: [ChartChoice; 6] = [
    ChartChoice::Column,
    ChartChoice::Bar,
    ChartChoice::Line,
    ChartChoice::Area,
    ChartChoice::Pie,
    ChartChoice::Doughnut,
];

const THEME: &str = "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"T\">\
    <a:themeElements><a:clrScheme name=\"T\">\
    <a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1>\
    <a:dk2><a:srgbClr val=\"0E2841\"/></a:dk2><a:lt2><a:srgbClr val=\"E8E8E8\"/></a:lt2>\
    <a:accent1><a:srgbClr val=\"C04000\"/></a:accent1><a:accent2><a:srgbClr val=\"0040C0\"/></a:accent2>\
    <a:accent3><a:srgbClr val=\"196B24\"/></a:accent3><a:accent4><a:srgbClr val=\"0F9ED5\"/></a:accent4>\
    <a:accent5><a:srgbClr val=\"A02B93\"/></a:accent5><a:accent6><a:srgbClr val=\"4EA72E\"/></a:accent6>\
    <a:hlink><a:srgbClr val=\"467886\"/></a:hlink><a:folHlink><a:srgbClr val=\"96607D\"/></a:folHlink>\
    </a:clrScheme></a:themeElements></a:theme>";

fn package(theme: bool) -> Vec<u8> {
    let part = "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:body><w:p><w:r><w:t>some text</w:t></w:r></w:p><w:sectPr/></w:body></w:document>";
    let plain = fx::package_with_document_xml(part, &[]);
    match theme {
        true => fx::with_theme_parts(&plain, THEME, None),
        false => plain,
    }
}

fn opened(bytes: &[u8]) -> DocumentTree {
    read_docx(bytes).expect("it opens").document
}

fn numbers(kind: ChartChoice) -> ChartData {
    let series = |name: &str, values: &[f64]| SeriesData {
        name: name.into(),
        values: values.iter().copied().map(Some).collect(),
        source: None,
    };
    let round = matches!(kind, ChartChoice::Pie | ChartChoice::Doughnut);
    ChartData {
        kind: Some(kind),
        title: Some("Sales & <more>".into()),
        legend: Some(LegendPosition::Bottom),
        labels: false,
        categories: (1..=4).map(|n| format!("Category {n}")).collect(),
        series: match round {
            true => vec![series("Series 1", &[8.2, 3.2, 1.4, 1.2])],
            false => vec![
                series("Series 1", &[4.3, 2.5, 3.5, 4.5]),
                series("Series 2", &[2.4, 4.4, 1.8, 2.8]),
                series("Series 3", &[2.0, 2.0, 3.0, 5.0]),
            ],
        },
    }
}

fn put(doc: &DocumentTree, wanted: &ChartData) -> DocumentTree {
    let new = new_chart(doc, wanted, SIZE, doc.next_drawing_id()).expect("a chart");
    let PastedObject {
        object,
        parts,
        charts,
    } = new;
    let at = LogicalPos::new(BlockPath::top(0), 4);
    let (mut out, _) = doc.insert_object_at(&at, object).expect("a paragraph");
    out.media.extend(parts);
    let mut all = out.charts.as_deref().cloned().unwrap_or_default();
    all.extend(charts);
    out.charts = Some(Arc::new(all));
    out
}

fn object(doc: &DocumentTree) -> &InlineObject {
    let Some(Block::Paragraph(p)) = doc.blocks.get(0) else {
        panic!("a paragraph");
    };
    &p.inline_objects[0]
}

fn extent(io: &InlineObject) -> (i64, i64) {
    match io.kind {
        InlineKind::Image {
            width_emu,
            height_emu,
            ..
        } => (width_emu, height_emu),
        _ => panic!("a chart is an object with a frame"),
    }
}

fn part_of(doc: &DocumentTree) -> String {
    object(doc).kind.chart_part().expect("a chart").to_string()
}

/// `wanted` as the next one to open the chart reads it.
fn read_back(wanted: &ChartData) -> ChartData {
    let mut out = wanted.clone();
    for (i, s) in out.series.iter_mut().enumerate() {
        s.source = Some(i);
    }
    out
}

fn entries(docx: &[u8]) -> Vec<(String, Vec<u8>)> {
    read_package_entries(docx, &PackageLimits::DEFAULT).expect("a package")
}

fn text(all: &[(String, Vec<u8>)], name: &str) -> String {
    let (_, bytes) = all.iter().find(|(n, _)| n == name).expect(name);
    String::from_utf8(bytes.clone()).expect("text")
}

#[test]
fn a_new_chart_reads_the_same_when_the_file_is_opened() {
    for theme in [true, false] {
        for kind in KINDS {
            let wanted = numbers(kind);
            let doc = put(&opened(&package(theme)), &wanted);
            let again = opened(&save_docx(&doc).expect("it saves"));
            let (now, then) = (object(&doc), object(&again));
            assert_eq!(now.drawing, then.drawing, "{kind:?}");
            assert_eq!((extent(now), extent(then)), (SIZE, SIZE), "{kind:?}");
            let spec = |doc: &DocumentTree| {
                let charts = doc.charts.as_ref().expect("charts");
                charts[&part_of(doc)].clone()
            };
            assert_eq!(spec(&doc), spec(&again), "{kind:?} {theme}");
            for doc in [&doc, &again] {
                let now = chart_of(doc, &part_of(doc)).expect("a chart");
                assert!(!now.locked, "{kind:?}");
                assert_eq!(now.data, read_back(&wanted), "{kind:?} {theme}");
            }
        }
    }
}

#[test]
fn the_saved_file_has_the_chart_and_a_workbook_with_its_numbers() {
    let wanted = numbers(ChartChoice::Column);
    let doc = put(&opened(&package(true)), &wanted);
    let saved = save_docx(&doc).expect("it saves");
    let all = entries(&saved);
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    let chart = "word/charts/chart1.xml";
    let book = "word/embeddings/nge_sheet_1.xlsx";
    assert!(names.contains(&chart) && names.contains(&book), "{names:?}");

    let types = text(&all, "[Content_Types].xml");
    let row = format!("PartName=\"/{chart}\" ContentType=\"{CHART_CONTENT_TYPE}\"");
    assert!(types.contains(&row), "{types}");
    let row = format!("Extension=\"xlsx\" ContentType=\"{WORKBOOK_CONTENT_TYPE}\"");
    assert!(types.contains(&row), "{types}");
    let body = text(&all, "word/document.xml");
    assert!(!body.contains("nge_chart"), "a relationship id: {body}");
    let rels = text(&all, "word/_rels/document.xml.rels");
    assert!(rels.contains("Target=\"charts/chart1.xml\""), "{rels}");
    let rels = text(&all, "word/charts/_rels/chart1.xml.rels");
    assert!(rels.contains("relationships/package\""), "{rels}");
    assert!(rels.contains("nge_sheet_1.xlsx\""), "{rels}");

    /* Three series, each in a colour of the theme. */
    let part = text(&all, chart);
    for (n, accent) in ["accent1", "accent2", "accent3"].iter().enumerate() {
        let series = part.split("<c:ser>").nth(n + 1).expect("a series");
        assert!(series.contains(&format!("<a:schemeClr val=\"{accent}\"/>")));
    }
    assert!(
        part.contains("<a:t>Sales &amp; &lt;more&gt;</a:t>"),
        "{part}"
    );

    /* The workbook says the same, and its table is the block of the chart. */
    let (_, book) = all.iter().find(|(n, _)| n == book).unwrap();
    let book = entries(book);
    let sheet = text(&book, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<dimension ref=\"A1:D5\"/>"), "{sheet}");
    for (at, value) in [("B2", "4.3"), ("C3", "4.4"), ("D5", "5")] {
        assert!(sheet.contains(&format!("<c r=\"{at}\"><v>{value}</v></c>")));
    }
    let table = text(&book, "xl/tables/table1.xml");
    assert!(table.contains("ref=\"A1:D5\"") && table.contains("<tableColumns count=\"4\">"));
    for n in 1..=3 {
        assert!(table.contains(&format!("name=\"Series {n}\"")), "{table}");
    }
}

#[test]
fn a_new_chart_is_changed_like_any_other() {
    let doc = put(&opened(&package(true)), &numbers(ChartChoice::Column));
    let mut doc = opened(&save_docx(&doc).unwrap());
    for kind in KINDS.into_iter().rev() {
        let name = part_of(&doc);
        let mut wanted = chart_of(&doc, &name).expect("a chart").data;
        wanted.kind = Some(kind);
        wanted.categories.push("One more".into());
        for s in &mut wanted.series {
            s.values.push(Some(7.5));
        }
        let changed = with_chart(&doc, &name, &wanted).expect("a change");
        let changed = changed.expect("another document");
        doc = opened(&save_docx(&changed).expect("it saves"));
        let now = chart_of(&doc, &part_of(&doc)).expect("a chart");
        assert_eq!((now.locked, now.data), (false, wanted), "{kind:?}");
    }
}

#[test]
fn every_new_chart_has_files_of_its_own() {
    let first = numbers(ChartChoice::Column);
    let second = numbers(ChartChoice::Pie);
    let doc = put(&put(&opened(&package(false)), &first), &second);
    let doc = opened(&save_docx(&doc).expect("it saves"));
    /* The later one was put in at the same place, so it stands in front. */
    let third = numbers(ChartChoice::Line);
    let doc = opened(&save_docx(&put(&doc, &third)).expect("it saves"));
    let Some(Block::Paragraph(p)) = doc.blocks.get(0) else {
        panic!("a paragraph");
    };
    let parts: Vec<&str> = p
        .inline_objects
        .iter()
        .filter_map(|io| io.kind.chart_part())
        .collect();
    assert_eq!(parts.len(), 3);
    for (part, wanted) in parts.iter().zip([third, second, first]) {
        let now = chart_of(&doc, part).expect("a chart");
        assert_eq!((now.locked, now.data), (false, read_back(&wanted)));
    }
}

#[test]
fn a_document_without_a_theme_names_its_colours() {
    let kind = ChartChoice::Column;
    let doc = put(&opened(&package(false)), &numbers(kind));
    let part = |doc: &DocumentTree| {
        let name = part_of(doc);
        let part = String::from_utf8(doc.media[&name].data.to_vec()).unwrap();
        assert!(!part.contains("schemeClr"), "{part}");
        assert!(part.contains("<a:srgbClr val=\"4472C4\">"), "{part}");
        part
    };
    assert!(!part(&doc).contains("<c:dPt>"));
    /* So do the slices it is turned into, and they keep them. */
    let mut doc = doc;
    for kind in [ChartChoice::Pie, ChartChoice::Doughnut] {
        let mut wanted = chart_of(&doc, &part_of(&doc)).unwrap().data;
        wanted.kind = Some(kind);
        doc = with_chart(&doc, &part_of(&doc), &wanted).unwrap().unwrap();
        let part = part(&doc);
        assert_eq!(part.matches("<c:dPt>").count(), 3 * 4, "{part}");
    }
}

#[test]
fn a_chart_that_cannot_be_is_refused() {
    let doc = opened(&package(false));
    let refused = |change: &dyn Fn(&mut ChartData)| {
        let mut wanted = numbers(ChartChoice::Column);
        change(&mut wanted);
        new_chart(&doc, &wanted, SIZE, 1).err()
    };
    assert_eq!(refused(&|_| ()), None);
    let size = Some(ChartEditError::Size);
    assert_eq!(refused(&|d| d.series.clear()), size);
    assert_eq!(refused(&|d| d.categories.clear()), size);
    assert_eq!(refused(&|d| d.series[1].values.truncate(2)), size);
    let long = vec!["x".to_string(); MAX_ROWS + 1];
    assert_eq!(refused(&|d| d.categories = long.clone()), size);
}
