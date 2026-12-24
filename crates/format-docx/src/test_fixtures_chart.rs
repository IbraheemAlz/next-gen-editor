//! Issue #859 — documents with charts, in Word's own shape: one
//! `<w:drawing><wp:inline>` per chart whose `<c:chart r:id>` leads to
//! `word/charts/chartN.xml` with its cached data. The source of
//! `tools/roundtrip`'s `charts.docx`, the `charts` visual-diff golden, the
//! reader / layout pins and `charts.spec.ts`.

use super::{W_NS, rels, zip_entries};

/// The two series every fixture chart shows.
pub const CHART_SERIES: [(&str, [f64; 4]); 2] = [
    ("Sales", [4.3, 2.5, 3.5, 4.5]),
    ("Costs", [2.4, 4.4, 1.8, 2.8]),
];
/// Their categories.
pub const CHART_CATEGORIES: [&str; 4] = ["Q1", "Q2", "Q3", "Q4"];

/// One `<c:ser>`; `extra` goes in front of the data (`<c:spPr>`,
/// `<c:marker>`, `<c:dPt>` …).
pub fn chart_series_xml(idx: usize, name: &str, values: &[f64], extra: &str) -> String {
    let points = |texts: Vec<String>| {
        let n = texts.len();
        let pts: String = texts
            .iter()
            .enumerate()
            .map(|(i, t)| format!("<c:pt idx=\"{i}\"><c:v>{t}</c:v></c:pt>"))
            .collect();
        format!("<c:ptCount val=\"{n}\"/>{pts}")
    };
    let cats = points(
        (0..values.len())
            .map(|i| match CHART_CATEGORIES.get(i) {
                Some(c) => c.to_string(),
                None => format!("Category {}", i + 1),
            })
            .collect(),
    );
    let vals = points(values.iter().map(f64::to_string).collect());
    format!(
        "<c:ser><c:idx val=\"{idx}\"/><c:order val=\"{idx}\"/>\
         <c:tx><c:strRef><c:f>S!A{idx}</c:f><c:strCache><c:ptCount val=\"1\"/>\
         <c:pt idx=\"0\"><c:v>{name}</c:v></c:pt></c:strCache></c:strRef></c:tx>{extra}\
         <c:cat><c:strRef><c:f>S!B</c:f><c:strCache>{cats}</c:strCache></c:strRef></c:cat>\
         <c:val><c:numRef><c:f>S!C</c:f><c:numCache><c:formatCode>General</c:formatCode>{vals}\
         </c:numCache></c:numRef></c:val></c:ser>"
    )
}

/// The category and value axis of a chart (`horizontal`: a bar chart's).
pub fn chart_axes_xml(horizontal: bool) -> String {
    let (cat, val) = if horizontal { ("l", "b") } else { ("b", "l") };
    let axis = |name: &str, id: u8, cross: u8, pos: &str, grid: &str| {
        format!(
            "<c:{name}><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling>\
             <c:delete val=\"0\"/><c:axPos val=\"{pos}\"/>{grid}\
             <c:numFmt formatCode=\"General\" sourceLinked=\"0\"/><c:majorTickMark val=\"out\"/>\
             <c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{cross}\"/>\
             <c:crosses val=\"autoZero\"/></c:{name}>"
        )
    };
    axis("catAx", 1, 2, cat, "") + &axis("valAx", 2, 1, val, "<c:majorGridlines/>")
}

/// A chart part: `plot_area` inside the usual title / legend.
pub fn chart_part_xml(title: Option<&str>, plot_area: &str, legend: Option<&str>) -> String {
    let title = title.map_or("<c:autoTitleDeleted val=\"1\"/>".to_string(), |t| {
        format!(
            "<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:rPr lang=\"en-US\" sz=\"1400\"/>\
             <a:t>{t}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>\
             <c:autoTitleDeleted val=\"0\"/>"
        )
    });
    let legend = legend.map_or(String::new(), |p| {
        format!("<c:legend><c:legendPos val=\"{p}\"/><c:overlay val=\"0\"/></c:legend>")
    });
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
         <c:chart>{title}<c:plotArea><c:layout/>{plot_area}</c:plotArea>{legend}\
         <c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>"
    )
}

/// Both fixture series as `<c:ser>`s, `extra` in each.
pub fn chart_all_series_xml(extra: &str) -> String {
    CHART_SERIES
        .iter()
        .enumerate()
        .map(|(i, (name, values))| chart_series_xml(i, name, values, extra))
        .collect()
}

/// A bar chart's plot area.
pub fn bar_plot_xml(dir: &str, grouping: &str) -> String {
    let overlap = if grouping == "clustered" {
        ""
    } else {
        "<c:overlap val=\"100\"/>"
    };
    format!(
        "<c:barChart><c:barDir val=\"{dir}\"/><c:grouping val=\"{grouping}\"/>\
         <c:varyColors val=\"0\"/>{}<c:gapWidth val=\"150\"/>{overlap}\
         <c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{}",
        chart_all_series_xml(""),
        chart_axes_xml(dir == "bar")
    )
}

/// A line chart's plot area, with circle markers.
pub fn line_plot_xml() -> String {
    format!(
        "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{}\
         <c:marker val=\"1\"/><c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart>{}",
        chart_all_series_xml("<c:marker><c:symbol val=\"circle\"/></c:marker>"),
        chart_axes_xml(false)
    )
}

/// A pie chart's plot area (the first series).
pub fn pie_plot_xml() -> String {
    let (name, values) = CHART_SERIES[0];
    format!(
        "<c:pieChart><c:varyColors val=\"1\"/>{}<c:firstSliceAng val=\"0\"/></c:pieChart>",
        chart_series_xml(0, name, &values, "")
    )
}

/// An area chart's plot area, its points on the tick marks.
pub fn area_plot_xml(grouping: &str) -> String {
    format!(
        "<c:areaChart><c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>{}\
         <c:axId val=\"1\"/><c:axId val=\"2\"/></c:areaChart>{}",
        chart_all_series_xml(""),
        chart_axes_xml(false).replace(
            "<c:crosses val=\"autoZero\"/></c:valAx>",
            "<c:crosses val=\"autoZero\"/><c:crossBetween val=\"midCat\"/></c:valAx>",
        )
    )
}

/// A doughnut's plot area: both series, the hole half as wide as the ring.
pub fn doughnut_plot_xml() -> String {
    format!(
        "<c:doughnutChart><c:varyColors val=\"1\"/>{}<c:firstSliceAng val=\"0\"/>\
         <c:holeSize val=\"50\"/></c:doughnutChart>",
        chart_all_series_xml("")
    )
}

/// The points of the scatter chart's two series: x, y.
pub const CHART_POINTS: [[(f64, f64); 3]; 2] = [
    [(0.7, 2.7), (1.8, 3.2), (2.6, 0.8)],
    [(1.2, 1.5), (2.1, 2.4), (3.4, 3.1)],
];

/// A scatter chart's plot area; `style`: `c:scatterStyle`.
pub fn scatter_plot_xml(style: &str) -> String {
    let source = |tag: &str, all: Vec<f64>| {
        let pts: String = all
            .iter()
            .enumerate()
            .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
            .collect();
        format!(
            "<c:{tag}><c:numRef><c:f>S!X</c:f><c:numCache><c:formatCode>General</c:formatCode>\
             <c:ptCount val=\"{}\"/>{pts}</c:numCache></c:numRef></c:{tag}>",
            all.len()
        )
    };
    let series: String = CHART_POINTS
        .iter()
        .enumerate()
        .map(|(i, pts)| {
            format!(
                "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>{}</c:v></c:tx>\
                 <c:marker><c:symbol val=\"circle\"/></c:marker>{}{}</c:ser>",
                CHART_SERIES[i].0,
                source("xVal", pts.iter().map(|p| p.0).collect()),
                source("yVal", pts.iter().map(|p| p.1).collect())
            )
        })
        .collect();
    format!(
        "<c:scatterChart><c:scatterStyle val=\"{style}\"/><c:varyColors val=\"0\"/>{series}\
         <c:axId val=\"1\"/><c:axId val=\"2\"/></c:scatterChart>{}",
        chart_axes_xml(false).replace("catAx", "valAx")
    )
}

/// `<c:dLbls>` showing `what` (`showVal`, `showPercent` …).
pub fn chart_labels_xml(what: &[&str]) -> String {
    let shown: String = [
        "showLegendKey",
        "showVal",
        "showCatName",
        "showSerName",
        "showPercent",
        "showBubbleSize",
    ]
    .iter()
    .map(|s| format!("<c:{s} val=\"{}\"/>", u8::from(what.contains(s))))
    .collect();
    format!("<c:dLbls>{shown}</c:dLbls>")
}

/// A chart kind the editor does not draw.
pub fn surface_plot_xml() -> String {
    format!(
        "<c:surfaceChart><c:wireframe val=\"0\"/>{}<c:axId val=\"1\"/><c:axId val=\"2\"/>\
         </c:surfaceChart>{}",
        chart_all_series_xml(""),
        chart_axes_xml(false)
    )
}

/// The run holding chart `n` (1-based) at `cx` x `cy` EMU.
pub fn chart_run_xml(n: usize, cx: i64, cy: i64) -> String {
    format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Chart {n}\"/>\
         <wp:cNvGraphicFramePr/><a:graphic><a:graphicData \
         uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\">\
         <c:chart r:id=\"rIdC{n}\"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    )
}

/// A package whose `<w:body>` holds `body` and whose `word/charts/` holds
/// `charts` (`chart1.xml` = `rIdC1`, …).
pub fn docx_with_charts(body: &str, charts: &[String]) -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let overrides: String = (1..=charts.len())
        .map(|n| {
            format!(
                "<Override PartName=\"/word/charts/chart{n}.xml\" \
                 ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>"
            )
        })
        .collect();
    let content_types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         {overrides}</Types>"
    );
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let dot_rels = rels(&[(
        "rId1",
        &format!("{REL}/officeDocument"),
        "word/document.xml",
    )]);
    let ids: Vec<(String, String)> = (1..=charts.len())
        .map(|n| (format!("rIdC{n}"), format!("charts/chart{n}.xml")))
        .collect();
    let chart_rel = format!("{REL}/chart");
    let rows: Vec<(&str, &str, &str)> = ids
        .iter()
        .map(|(id, target)| (id.as_str(), chart_rel.as_str(), target.as_str()))
        .collect();
    let doc_rels = rels(&rows);
    let names: Vec<String> = (1..=charts.len())
        .map(|n| format!("word/charts/chart{n}.xml"))
        .collect();
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ];
    entries.extend(
        names
            .iter()
            .map(String::as_str)
            .zip(charts.iter().map(|c| c.as_bytes())),
    );
    zip_entries(entries)
}

/// One chart of 340 x 170 pt (the size of the Word reference) between two
/// text paragraphs.
pub fn one_chart_docx(chart: &str) -> Vec<u8> {
    let p = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
    let body = format!(
        "{}<w:p>{}</w:p>{}",
        p(CHART_TEXTS[0]),
        chart_run_xml(1, 4_320_000, 2_160_000),
        p(CHART_TEXTS[1])
    );
    docx_with_charts(&body, &[chart.to_string()])
}

/// The text paragraphs of [`charts_docx`] and [`one_chart_docx`].
pub const CHART_TEXTS: [&str; 2] = ["Before the charts", "After the charts"];

/// What a screen reader is told about the charts of [`charts_docx`].
pub const CHART_NAMES: [&str; 10] = [
    "Column chart: Columns",
    "Bar chart: المبيعات (bars)",
    "Column chart: Shares",
    "Line chart: Lines",
    "Pie chart: Pie",
    "Area chart: Areas",
    "Doughnut chart: Rings",
    "Scatter chart: Points",
    "Column chart: Labels",
    "Surface chart: Surface",
];

/// Ten charts, two in a row: columns, stacked bars (Arabic title), 100 %
/// columns with the legend on the right, lines, a pie with its percentages,
/// stacked areas, a doughnut, a scatter chart, columns with data labels over
/// long category names, and a kind the editor does not draw. Its paragraphs
/// say that they stand close: the package has no styles part, and with the
/// spacing Word gives such a file the fifth row is on the next page.
pub fn charts_docx() -> Vec<u8> {
    let charts = [
        chart_part_xml(
            Some("Columns"),
            &bar_plot_xml("col", "clustered"),
            Some("b"),
        ),
        chart_part_xml(
            Some("المبيعات (bars)"),
            &bar_plot_xml("bar", "stacked"),
            Some("b"),
        ),
        chart_part_xml(
            Some("Shares"),
            &bar_plot_xml("col", "percentStacked"),
            Some("r"),
        ),
        chart_part_xml(Some("Lines"), &line_plot_xml(), Some("b")),
        chart_part_xml(
            Some("Pie"),
            &pie_plot_xml().replace(
                "<c:firstSliceAng",
                &(chart_labels_xml(&["showPercent"]) + "<c:firstSliceAng"),
            ),
            Some("b"),
        ),
        chart_part_xml(Some("Areas"), &area_plot_xml("stacked"), Some("b")),
        chart_part_xml(Some("Rings"), &doughnut_plot_xml(), Some("b")),
        chart_part_xml(Some("Points"), &scatter_plot_xml("lineMarker"), Some("b")),
        chart_part_xml(
            Some("Labels"),
            &bar_plot_xml("col", "clustered")
                .replace(
                    "<c:gapWidth",
                    &(chart_labels_xml(&["showVal"]) + "<c:gapWidth"),
                )
                .replace("<c:v>Q", "<c:v>Quarternumber"),
            None,
        ),
        chart_part_xml(Some("Surface"), &surface_plot_xml(), Some("b")),
    ];
    let close = r#"<w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr>"#;
    let text = |t: &str| format!("{close}<w:r><w:t>{t}</w:t></w:r></w:p>");
    let mut body = text(CHART_TEXTS[0]);
    for row in 0..charts.len() / 2 {
        body.push_str(close);
        for col in 1..=2 {
            body.push_str(&chart_run_xml(row * 2 + col, 2_800_000, 1_650_000));
        }
        body.push_str("</w:p>");
    }
    body.push_str(&text(CHART_TEXTS[1]));
    docx_with_charts(&body, &charts)
}
