//! Issue #948 — the charts of reports, in Word's own shape: columns with a
//! line on a second pair of axes, and the looks an author gives a chart by
//! hand. The source of `report_charts.docx` (golden `charts-report`,
//! `chart-looks.spec.ts`).

use super::chart::*;

/// The share the line of [`combo_plot_xml`] shows, per category.
pub const CHART_MARGIN: [f64; 4] = [0.12, 0.31, 0.22, 0.35];

/// The second pair of axes as Word writes it: a value axis on the right
/// (`id` 4) and a hidden category axis (`id` 3).
pub fn second_axes_xml(format: &str) -> String {
    format!(
        "<c:valAx><c:axId val=\"4\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling>\
         <c:delete val=\"0\"/><c:axPos val=\"r\"/><c:numFmt formatCode=\"{format}\" sourceLinked=\"0\"/>\
         <c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/>\
         <c:crossAx val=\"3\"/><c:crosses val=\"max\"/><c:crossBetween val=\"between\"/></c:valAx>\
         <c:catAx><c:axId val=\"3\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling>\
         <c:delete val=\"1\"/><c:axPos val=\"b\"/><c:majorTickMark val=\"out\"/>\
         <c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"4\"/>\
         <c:crosses val=\"autoZero\"/></c:catAx>"
    )
}

/// The line "Margin" (series 2) over axes `ids`; `extra` goes into its
/// series.
pub fn margin_line_xml(ids: [u8; 2], extra: &str) -> String {
    format!(
        "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{}\
         <c:marker val=\"1\"/><c:axId val=\"{}\"/><c:axId val=\"{}\"/></c:lineChart>",
        chart_series_xml(
            2,
            "Margin",
            &CHART_MARGIN,
            &format!("<c:marker><c:symbol val=\"circle\"/></c:marker>{extra}")
        )
        .replace("</c:ser>", "<c:smooth val=\"0\"/></c:ser>"),
        ids[0],
        ids[1]
    )
}

/// Sales and Costs as columns, their margin as a line on a second axis in
/// percent.
pub fn combo_plot_xml() -> String {
    let columns = bar_plot_xml("col", "clustered");
    let at = columns.find("<c:catAx>").expect("the first axis");
    format!(
        "{}{}{}{}",
        &columns[..at],
        margin_line_xml([3, 4], ""),
        &columns[at..],
        second_axes_xml("0%")
    )
}

/// `<c:layout>` with the place an author has given an element, in shares of
/// the chart; `target` is `inner` or `outer` for a plot, else empty.
pub fn chart_place_xml(target: &str, at: (f64, f64), size: Option<(f64, f64)>) -> String {
    let target = match target {
        "" => String::new(),
        t => format!("<c:layoutTarget val=\"{t}\"/>"),
    };
    let size = size.map_or(String::new(), |(w, h)| {
        format!("<c:w val=\"{w}\"/><c:h val=\"{h}\"/>")
    });
    format!(
        "<c:layout><c:manualLayout>{target}<c:xMode val=\"edge\"/><c:yMode val=\"edge\"/>\
         <c:x val=\"{}\"/><c:y val=\"{}\"/>{size}</c:manualLayout></c:layout>",
        at.0, at.1
    )
}

/// A green `<c:trendline>`; `extra` follows its kind.
pub fn trendline_xml(kind: &str, extra: &str) -> String {
    format!(
        "<c:trendline><c:spPr><a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"00B050\"/>\
         </a:solidFill><a:prstDash val=\"sysDot\"/></a:ln></c:spPr>\
         <c:trendlineType val=\"{kind}\"/>{extra}</c:trendline>"
    )
}

/// What a trend line says of itself.
pub const TREND_SAYS_XML: &str = "<c:dispRSqr val=\"1\"/><c:dispEq val=\"1\"/>";

/// `<c:dTable>` with every line and the legend's keys.
pub const CHART_TABLE_XML: &str = "<c:dTable><c:showHorzBorder val=\"1\"/>\
    <c:showVertBorder val=\"1\"/><c:showOutline val=\"1\"/><c:showKeys val=\"1\"/></c:dTable>";

/// `<c:dLbl>` of point `at`, `inner` between its index and what it shows.
pub fn own_label_xml(at: usize, inner: &str) -> String {
    format!(
        "<c:dLbl><c:idx val=\"{at}\"/>{inner}<c:showLegendKey val=\"0\"/><c:showVal val=\"1\"/>\
         <c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/>\
         <c:showBubbleSize val=\"0\"/></c:dLbl>"
    )
}

/// The words of a label written by hand: "Best: " and the point's value.
pub const LABEL_WORDS_XML: &str = "<c:tx><c:rich><a:bodyPr/><a:p><a:r>\
    <a:rPr lang=\"en-US\" b=\"1\"/><a:t>Best: </a:t></a:r><a:fld id=\"{1}\" type=\"VALUE\">\
    <a:rPr lang=\"en-US\"/><a:pPr/><a:t>[VALUE]</a:t></a:fld></a:p></c:rich></c:tx>";

/// `plot` with `extra` in its first series, in front of the data.
pub fn in_first_series(plot: &str, extra: &str) -> String {
    let at = plot.find("<c:cat>").expect("a series");
    format!("{}{extra}{}", &plot[..at], &plot[at..])
}

/// `part` with the plot at a place of its own.
pub fn with_plot_at(part: &str, place: &str) -> String {
    part.replacen(
        "<c:plotArea><c:layout/>",
        &format!("<c:plotArea>{place}"),
        1,
    )
}

/// The slices of a pie with the first one standing out by `by` percent.
pub fn exploded_pie_xml(by: u32, labels: &str) -> String {
    let point = format!("<c:dPt><c:idx val=\"0\"/><c:explosion val=\"{by}\"/></c:dPt>");
    in_first_series(&pie_plot_xml(), &(point + labels))
}

/// What a screen reader is told about the charts of [`report_charts_docx`].
pub const REPORT_CHART_NAMES: [&str; 8] = [
    "Combination chart: Sales and margin",
    "Combination chart: المبيعات والهامش",
    "Column chart: Placed",
    "Column chart: Trend",
    "Column chart: Numbers",
    "Column chart: Remarks",
    "Pie chart: Shares",
    "Scatter chart: Curve",
];

/// Eight charts, two in a row, as reports have them: columns with a line on
/// a second axis, the same in Arabic from right to left, one with its title,
/// legend and plot where the author has put them, one with a trend line and a
/// forecast, one with its numbers under it, one with labels written by hand,
/// a pie with a slice that stands out, and points with a curve through them.
pub fn report_charts_docx() -> Vec<u8> {
    let columns = bar_plot_xml("col", "clustered");
    let placed = chart_part_xml(Some("Placed"), &columns, Some("r"))
        .replacen(
            "<c:overlay val=\"0\"/></c:title>",
            &(chart_place_xml("", (0.03, 0.03), None) + "<c:overlay val=\"0\"/></c:title>"),
            1,
        )
        .replacen(
            "<c:legendPos val=\"r\"/>",
            &("<c:legendPos val=\"r\"/>".to_string()
                + &chart_place_xml("", (0.5, 0.04), Some((0.46, 0.1)))),
            1,
        );
    let arabic = combo_plot_xml()
        .replacen("val=\"minMax\"", "val=\"maxMin\"", 1)
        .replace("Sales", "المبيعات")
        .replace("Costs", "التكاليف")
        .replace("Margin", "الهامش");
    let forecast = "<c:forward val=\"1\"/><c:backward val=\"0\"/>".to_string() + TREND_SAYS_XML;
    let remarks = format!(
        "<c:dLbls>{}{}{}",
        own_label_xml(3, LABEL_WORDS_XML),
        own_label_xml(1, "<c:delete val=\"1\"/>").replace("<c:showLegendKey val=\"0\"/>", ""),
        chart_labels_xml(&["showVal"]).replace("<c:dLbls>", "")
    );
    let dragged = format!(
        "<c:dLbls>{}{}",
        own_label_xml(
            0,
            "<c:layout><c:manualLayout><c:x val=\"0.16\"/><c:y val=\"-0.06\"/></c:manualLayout></c:layout>"
        ),
        chart_labels_xml(&["showPercent"])
            .replace("<c:dLbls>", "")
            .replace("</c:dLbls>", "<c:showLeaderLines val=\"1\"/></c:dLbls>")
    );
    let curve = trendline_xml("poly", "<c:order val=\"2\"/>");
    let charts = [
        chart_part_xml(Some("Sales and margin"), &combo_plot_xml(), Some("b")),
        chart_part_xml(Some("المبيعات والهامش"), &arabic, Some("b")),
        with_plot_at(
            &placed,
            &chart_place_xml("inner", (0.12, 0.25), Some((0.84, 0.6))),
        ),
        chart_part_xml(
            Some("Trend"),
            &in_first_series(&columns, &trendline_xml("linear", &forecast)),
            Some("b"),
        ),
        chart_part_xml(Some("Numbers"), &(columns.clone() + CHART_TABLE_XML), None),
        chart_part_xml(
            Some("Remarks"),
            &in_first_series(&columns, &remarks),
            Some("b"),
        ),
        chart_part_xml(Some("Shares"), &exploded_pie_xml(20, &dragged), Some("r")),
        chart_part_xml(
            Some("Curve"),
            &scatter_plot_xml("lineMarker").replacen("<c:xVal>", &(curve + "<c:xVal>"), 1),
            Some("b"),
        ),
    ];
    let close = r#"<w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr>"#;
    let text = |t: &str| format!("{close}<w:r><w:t>{t}</w:t></w:r></w:p>");
    let mut body = text(CHART_TEXTS[0]);
    for row in 0..charts.len() / 2 {
        body.push_str(close);
        for col in 1..=2 {
            body.push_str(&chart_run_xml(row * 2 + col, 2_800_000, 2_050_000));
        }
        body.push_str("</w:p>");
    }
    body.push_str(&text(CHART_TEXTS[1]));
    super::docx_with_charts(&body, &charts)
}
