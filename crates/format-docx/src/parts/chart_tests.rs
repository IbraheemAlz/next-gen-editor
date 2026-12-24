//! Issue #859 — reading chart parts, and what a save does with them.

use super::*;
use crate::test_fixtures as fx;
use crate::{read_docx, write_docx};

fn spec(xml: &str) -> ChartSpec {
    parse_chart_xml(xml.as_bytes(), None)
}

fn entries(docx: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("a zip");
    let mut all: Vec<(String, Vec<u8>)> = (0..zip.len())
        .map(|i| {
            let mut e = zip.by_index(i).expect("entry");
            let mut bytes = Vec::new();
            e.read_to_end(&mut bytes).expect("reads");
            (e.name().to_string(), bytes)
        })
        .collect();
    all.sort();
    all
}

fn only_chart(docx: &[u8]) -> (engine::DocumentTree, ChartSpec) {
    let doc = read_docx(docx).expect("opens").document;
    let mut parts = BTreeSet::new();
    doc.chart_parts(&mut parts);
    assert_eq!(parts.len(), 1);
    let spec = doc.charts.as_ref().expect("a table")[parts.first().unwrap()]
        .as_ref()
        .clone();
    (doc, spec)
}

#[test]
fn a_column_chart_is_read_with_its_data_and_axes() {
    let xml = fx::chart_part_xml(
        Some("By quarter"),
        &fx::bar_plot_xml("col", "clustered"),
        Some("b"),
    );
    let (_, s) = only_chart(&fx::one_chart_docx(&xml));
    assert_eq!(s.kind_label(), "Column chart");
    assert_eq!(s.description(), "Column chart: By quarter");
    assert_eq!(s.title.as_ref().unwrap().font.size_pt, Some(14.0));
    assert_eq!(s.legend.as_ref().unwrap().position, LegendPosition::Bottom);
    assert!(s.rounded, "absent = rounded, as Word draws it");
    let [plot] = s.plots.as_slice() else {
        panic!("one plot")
    };
    assert_eq!(
        plot.kind,
        PlotKind::Bar {
            horizontal: false,
            gap: 150.0,
            overlap: 0.0
        }
    );
    assert_eq!(plot.grouping, ChartGrouping::Standard);
    assert!(!plot.vary_colors);
    let names: Vec<&str> = plot.series.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Sales", "Costs"]);
    assert_eq!(plot.series[0].categories, fx::CHART_CATEGORIES);
    assert_eq!(
        plot.series[1].values,
        fx::CHART_SERIES[1].1.map(Some).to_vec()
    );
    assert!(s.value_axis.gridlines.is_some() && s.category_axis.gridlines.is_none());
    assert_eq!(s.value_axis.ticks, TickMark::Out);
    assert_eq!(s.accents, DEFAULT_ACCENTS);
    assert_eq!(s.font.latin.as_deref(), Some("Calibri"));
}

#[test]
fn bars_lines_and_pies_say_what_they_are() {
    let bar = spec(&fx::chart_part_xml(
        None,
        &fx::bar_plot_xml("bar", "percentStacked"),
        None,
    ));
    assert!(matches!(
        bar.plots[0].kind,
        PlotKind::Bar { horizontal: true, overlap, .. } if overlap == 100.0
    ));
    assert_eq!(bar.plots[0].grouping, ChartGrouping::Percent);
    assert!(bar.auto_title_deleted && bar.legend.is_none());
    let line = spec(&fx::chart_part_xml(None, &fx::line_plot_xml(), Some("tr")));
    assert_eq!(line.plots[0].kind, PlotKind::Line);
    assert!(
        line.series()
            .all(|s| s.smooth && s.marker.symbol == MarkerSymbol::Circle)
    );
    let pie = spec(&fx::chart_part_xml(None, &fx::pie_plot_xml(), None));
    assert_eq!(pie.plots[0].kind, PlotKind::Pie { first_slice: 0.0 });
    assert!(pie.plots[0].vary_colors);
}

#[test]
fn colours_and_fonts_are_decided_through_the_theme() {
    let theme = crate::parts::theme::parse_theme_xml(
        br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="T"><a:themeElements><a:clrScheme name="C"><a:dk1><a:srgbClr val="101010"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:accent1><a:srgbClr val="112233"/></a:accent1><a:accent2><a:srgbClr val="808080"/></a:accent2></a:clrScheme><a:fontScheme name="F"><a:majorFont><a:latin typeface="Cambria"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Georgia"/><a:ea typeface=""/><a:cs typeface=""/><a:font script="Arab" typeface="Arial"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#,
    )
    .expect("theme");
    let series = fx::chart_series_xml(
        0,
        "S",
        &[1.0, 2.0],
        "<c:spPr><a:solidFill><a:schemeClr val=\"accent2\"><a:lumMod val=\"50000\"/></a:schemeClr></a:solidFill>\
         <a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"FF0000\"><a:alpha val=\"50000\"/></a:srgbClr></a:solidFill>\
         <a:prstDash val=\"dash\"/></a:ln></c:spPr>\
         <c:dPt><c:idx val=\"1\"/><c:spPr><a:noFill/></c:spPr></c:dPt>",
    );
    let xml = fx::chart_part_xml(
        None,
        &format!("<c:barChart><c:barDir val=\"col\"/>{series}</c:barChart>"),
        None,
    )
    .replace(
        "</c:chartSpace>",
        "<c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr sz=\"900\" b=\"1\"><a:latin typeface=\"+mj-lt\"/>\
         </a:defRPr></a:pPr></a:p></c:txPr></c:chartSpace>",
    );
    let s = parse_chart_xml(xml.as_bytes(), Some(&theme));
    assert_eq!(s.accents[0], [0x11, 0x22, 0x33]);
    assert_eq!(
        s.accents[3], DEFAULT_ACCENTS[3],
        "a slot the theme leaves out"
    );
    assert_eq!(s.font.latin.as_deref(), Some("Cambria"));
    assert_eq!(s.font.complex.as_deref(), Some("Arial"));
    assert_eq!((s.font.size_pt, s.font.bold), (Some(9.0), Some(true)));
    assert_eq!(s.font.color, Some([0x10, 0x10, 0x10, 255]));
    let ser = s.series().next().unwrap();
    assert_eq!(ser.shape.fill, ChartPaint::Solid([0x40, 0x40, 0x40, 255]));
    assert_eq!(ser.shape.line.paint, ChartPaint::Solid([255, 0, 0, 128]));
    assert_eq!(ser.shape.line.width_pt, Some(2.0));
    assert!(ser.shape.line.dash.is_some());
    assert_eq!(ser.points[0].0, 1);
    assert_eq!(ser.points[0].1.fill, ChartPaint::None);
    /* Another theme is another chart for the layout caches. */
    assert_ne!(s.key, parse_chart_xml(xml.as_bytes(), None).key);
}

#[test]
fn a_chart_that_is_not_drawn_still_says_what_it_is() {
    let s = spec(&fx::chart_part_xml(
        Some("Heights"),
        &fx::surface_plot_xml(),
        None,
    ));
    assert!(!s.is_drawn());
    assert_eq!(s.label(), "Chart: Heights");
    assert_eq!(s.description(), "Surface chart: Heights");
    /* A second pair of axes is a second scale. */
    let two = fx::bar_plot_xml("col", "clustered")
        + &fx::line_plot_xml().replace("<c:axId val=\"2\"/>", "<c:axId val=\"9\"/>");
    let s = spec(&fx::chart_part_xml(Some("Two scales"), &two, None));
    assert!(!s.is_drawn());
    assert_eq!(s.description(), "Combination chart: Two scales");
    /* `cx:` charts (Office 2016). */
    let cx = "<cx:chartSpace xmlns:cx=\"http://schemas.microsoft.com/office/drawing/2014/chartex\" \
              xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><cx:chart><cx:title>\
              <cx:tx><cx:rich><a:p><a:r><a:t>Steps</a:t></a:r></a:p></cx:rich></cx:tx></cx:title>\
              <cx:plotArea><cx:plotAreaRegion><cx:series layoutId=\"waterfall\"/></cx:plotAreaRegion>\
              </cx:plotArea></cx:chart></cx:chartSpace>";
    assert_eq!(spec(cx).description(), "Waterfall chart: Steps");
}

#[test]
fn a_damaged_part_is_a_chart_without_data() {
    let good = fx::chart_part_xml(Some("T"), &fx::line_plot_xml(), None);
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"not xml".to_vec(),
        b"<c:chartSpace/>".to_vec(),
        b"<c:chartSpace><c:chart/></c:chartSpace>".to_vec(),
        good.replace("4.3", "NaN")
            .replace("2.5", "1e999")
            .into_bytes(),
        good.replace("ptCount val=\"4\"", "ptCount val=\"4294967295\"")
            .into_bytes(),
        good.replace("pt idx=\"3\"", "pt idx=\"999999999\"")
            .into_bytes(),
        good.replace("order val=\"1\"", "order val=\"-7\"")
            .into_bytes(),
    ];
    for cut in (1..good.len()).step_by(97) {
        cases.push(good.as_bytes()[..cut].to_vec());
    }
    let deep = format!("{}{}", "<a>".repeat(5_000), "</a>".repeat(5_000));
    cases.push(deep.into_bytes());
    for c in &cases {
        let s = parse_chart_xml(c, None);
        for ser in s.series() {
            assert!(ser.values.len() <= MAX_CHART_POINTS);
            assert!(ser.values.iter().flatten().all(|v| v.is_finite()));
        }
        assert!(!s.label().is_empty());
    }
    /* A chart whose relationship leads nowhere is still a chart. */
    let docx = fx::docx_with_charts(
        &format!("<w:p>{}</w:p>", fx::chart_run_xml(1, 100, 100)),
        &[],
    );
    let doc = read_docx(&docx).unwrap().document;
    let mut parts = BTreeSet::new();
    doc.chart_parts(&mut parts);
    assert_eq!(parts.into_iter().collect::<Vec<_>>(), ["chart:rIdC1"]);
    assert!(doc.charts.is_none());
}

#[test]
fn too_much_of_everything_is_held_to_the_bounds() {
    let many: String = (0..400)
        .map(|i| fx::chart_series_xml(i, "S", &[1.0], ""))
        .collect();
    let s = spec(&fx::chart_part_xml(
        None,
        &format!("<c:lineChart>{many}</c:lineChart>"),
        None,
    ));
    assert_eq!(s.series().count(), MAX_CHART_SERIES);
    let long = vec![1.0; MAX_CHART_POINTS + 500];
    let s = spec(&fx::chart_part_xml(
        Some(&"x".repeat(5_000)),
        &format!(
            "<c:pieChart>{}</c:pieChart>",
            fx::chart_series_xml(0, "S", &long, "")
        ),
        None,
    ));
    assert_eq!(s.series().next().unwrap().values.len(), MAX_CHART_POINTS);
    assert_eq!(
        s.title_text().unwrap().chars().count(),
        MAX_CHART_TEXT_CHARS
    );
}

#[test]
fn charts_in_a_header_and_a_cell_find_their_own_part() {
    let run = fx::chart_run_xml(1, 1_000_000, 1_000_000);
    let body = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid><w:tr><w:tc><w:p>{run}</w:p>\
         </w:tc></w:tr></w:tbl><w:p/>"
    );
    let chart = fx::chart_part_xml(Some("In a cell"), &fx::pie_plot_xml(), None);
    let (doc, s) = only_chart(&fx::docx_with_charts(&body, &[chart]));
    assert_eq!(s.label(), "Chart: In a cell");
    let table = doc.blocks[0].as_table().unwrap();
    assert!(!table.dirty, "naming the part is no edit");
}

/// Both packages hold the same entries with the same bytes, once `strip` has
/// taken an edit out of `word/document.xml`.
fn same_entries(
    saved: &[(String, Vec<u8>)],
    source: &[(String, Vec<u8>)],
    strip: impl Fn(&[u8]) -> Vec<u8>,
) {
    let names = |e: &[(String, Vec<u8>)]| e.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(names(saved), names(source));
    for ((name, a), (_, b)) in saved.iter().zip(source) {
        let a = if name == "word/document.xml" {
            strip(a)
        } else {
            a.clone()
        };
        let at = a.iter().zip(b).position(|(x, y)| x != y);
        let near = |t: &[u8]| {
            let i = at.unwrap_or(t.len().min(a.len()).min(b.len()));
            String::from_utf8_lossy(&t[i.saturating_sub(40)..(i + 80).min(t.len())]).into_owned()
        };
        assert!(a == *b, "{name}: {} / {}", near(&a), near(b));
    }
}

#[test]
fn a_save_keeps_every_byte_of_a_chart() {
    let docx = fx::charts_docx();
    let archive = read_docx(&docx).expect("opens");
    let before = entries(&docx);
    let saved = write_docx(&archive, &archive.document).expect("saves");
    same_entries(&entries(&saved), &before, |a| a.to_vec());
    /* An edit elsewhere: the drawings' paragraphs keep their bytes. */
    let edited = archive.document.insert_text(
        engine::LogicalPos::new(engine::BlockPath::top(0), 0),
        "New ",
    );
    let saved = write_docx(&archive, &edited).expect("saves");
    same_entries(&entries(&saved), &before, |a| {
        String::from_utf8_lossy(a).replace("New ", "").into_bytes()
    });
    /* The model built from it again shows the same charts. */
    let again = read_docx(&saved).unwrap().document;
    assert_eq!(again.charts, edited.charts);
    assert_eq!(again.charts.as_ref().unwrap().len(), 6);
}
