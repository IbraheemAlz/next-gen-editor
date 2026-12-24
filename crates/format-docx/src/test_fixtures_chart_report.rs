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
