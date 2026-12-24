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

/// The workbook Word puts into a document for its chart: the names of
/// [`CHART_SERIES`] in the first row, the categories in the first column, a
/// table around them; `more` rows stand below, `chain` is the part that says
/// in which order the formulas are worked out.
pub fn chart_workbook(more: &str, chain: bool) -> Vec<u8> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let mut strings = vec![" ", CHART_SERIES[0].0, CHART_SERIES[1].0];
    strings.extend(CHART_CATEGORIES);
    let shared: String = strings
        .iter()
        .map(|s| format!("<si><t xml:space=\"preserve\">{s}</t></si>"))
        .collect();
    let text = |at: &str, i: usize| format!("<c r=\"{at}\" t=\"s\"><v>{i}</v></c>");
    let mut rows = format!(
        "<row r=\"1\" spans=\"1:3\">{}{}{}</row>",
        text("A1", 0),
        text("B1", 1),
        text("C1", 2)
    );
    for i in 0..CHART_CATEGORIES.len() {
        let r = i + 2;
        let [a, b] = [CHART_SERIES[0].1[i], CHART_SERIES[1].1[i]];
        rows += &format!(
            "<row r=\"{r}\" spans=\"1:3\">{}<c r=\"B{r}\" s=\"1\"><v>{a}</v></c>\
             <c r=\"C{r}\" s=\"1\"><v>{b}</v></c></row>",
            text(&format!("A{r}"), i + 3)
        );
    }
    let sheet = format!(
        "{head}<worksheet xmlns=\"{MAIN}\" xmlns:r=\"{REL}\"><dimension ref=\"A1:C5\"/>\
         <sheetData>{rows}{more}</sheetData><pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" \
         bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/><tableParts count=\"1\">\
         <tablePart r:id=\"rId1\"/></tableParts></worksheet>"
    );
    let columns: String = strings[..3]
        .iter()
        .enumerate()
        .map(|(i, s)| format!("<tableColumn id=\"{}\" name=\"{s}\"/>", i + 1))
        .collect();
    let table = format!(
        "{head}<table xmlns=\"{MAIN}\" id=\"1\" name=\"Table1\" displayName=\"Table1\" \
         ref=\"A1:C5\" totalsRowShown=\"0\"><tableColumns count=\"3\">{columns}</tableColumns></table>"
    );
    let styles = format!(
        "{head}<styleSheet xmlns=\"{MAIN}\"><fonts count=\"1\"><font><sz val=\"11\"/>\
         <name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill \
         patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills>\
         <borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
         <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>\
         </cellStyleXfs><cellXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" \
         borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"2\" fontId=\"0\" fillId=\"0\" borderId=\"0\" \
         xfId=\"0\" applyNumberFormat=\"1\"/></cellXfs></styleSheet>"
    );
    let workbook = format!(
        "{head}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{REL}\"><sheets><sheet name=\"Notes\" \
         sheetId=\"2\" r:id=\"rId2\"/><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets>\
         </workbook>"
    );
    let notes = format!(
        "{head}<worksheet xmlns=\"{MAIN}\"><sheetData><row r=\"1\"><c r=\"A1\"><v>7</v></c></row>\
         </sheetData></worksheet>"
    );
    let kind = |k: &str| format!("{REL}/{k}");
    let mut rows_of_book = vec![
        ("rId1", kind("worksheet"), "worksheets/sheet1.xml"),
        ("rId2", kind("worksheet"), "worksheets/sheet2.xml"),
        ("rId3", kind("styles"), "styles.xml"),
        ("rId4", kind("sharedStrings"), "sharedStrings.xml"),
    ];
    let part = |name: &str, kind: &str| {
        format!(
            "<Override PartName=\"/xl/{name}.xml\" ContentType=\
             \"application/vnd.openxmlformats-officedocument.spreadsheetml.{kind}+xml\"/>"
        )
    };
    let mut parts = [
        part("workbook", "sheet.main"),
        part("worksheets/sheet1", "worksheet"),
        part("worksheets/sheet2", "worksheet"),
        part("tables/table1", "table"),
        part("styles", "styles"),
        part("sharedStrings", "sharedStrings"),
    ]
    .concat();
    let order = format!("{head}<calcChain xmlns=\"{MAIN}\"><c r=\"B8\" i=\"1\"/></calcChain>");
    if chain {
        rows_of_book.push(("rId5", kind("calcChain"), "calcChain.xml"));
        parts += &part("calcChain", "calcChain");
    }
    let types = format!(
        "{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>{parts}</Types>"
    );
    let borrowed: Vec<(&str, &str, &str)> = rows_of_book
        .iter()
        .map(|(id, kind, to)| (*id, kind.as_str(), *to))
        .collect();
    let book_rels = super::rels(&borrowed);
    let dot_rels = super::rels(&[("rId1", &kind("officeDocument"), "xl/workbook.xml")]);
    let sheet_rels = super::rels(&[("rId1", &kind("table"), "../tables/table1.xml")]);
    let shared =
        format!("{head}<sst xmlns=\"{MAIN}\" count=\"7\" uniqueCount=\"7\">{shared}</sst>");
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", book_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
        ("xl/worksheets/sheet2.xml", notes.as_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels.as_bytes()),
        ("xl/tables/table1.xml", table.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/sharedStrings.xml", shared.as_bytes()),
    ];
    if chain {
        entries.push(("xl/calcChain.xml", order.as_bytes()));
    }
    super::zip_entries(entries)
}

/// The chart part `chart` over the cells of [`chart_workbook`], which it
/// names as `rId1`.
pub fn over_chart_cells(chart: &str) -> String {
    let mut out = chart.replace("<c:f>S!B</c:f>", "<c:f>Sheet1!$A$2:$A$5</c:f>");
    for column in ["B", "C", "D"] {
        let k = column.as_bytes()[0] - b'B';
        let (name, values) = (
            format!("<c:f>Sheet1!${column}$1</c:f>"),
            format!("<c:f>Sheet1!${column}$2:${column}$5</c:f>"),
        );
        out = out
            .replacen(&format!("<c:f>S!A{k}</c:f>"), &name, 1)
            .replacen("<c:f>S!C</c:f>", &values, 1);
    }
    out.replace(
        "</c:chartSpace>",
        "<c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData></c:chartSpace>",
    )
}

/// The entry of the workbook in [`chart_with_workbook_docx`].
pub const CHART_WORKBOOK_ENTRY: &str = "word/embeddings/Microsoft_Excel_Worksheet.xlsx";

/// [`one_chart_docx`] of a chart that has `workbook`, as Word writes it.
pub fn chart_with_workbook_docx(chart: &str, workbook: &[u8]) -> Vec<u8> {
    let docx = one_chart_docx(&over_chart_cells(chart));
    let limits = crate::opc::limits::PackageLimits::DEFAULT;
    let mut entries = crate::opc::limits::read_package_entries(&docx, &limits).expect("a package");
    for (name, bytes) in &mut entries {
        if name == "[Content_Types].xml" {
            let types = String::from_utf8(std::mem::take(bytes)).expect("text");
            *bytes = types
                .replacen(
                    "<Default Extension=\"xml\"",
                    "<Default Extension=\"xlsx\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet\"/><Default Extension=\"xml\"",
                    1,
                )
                .into_bytes();
        }
    }
    let rels = super::rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package",
        "../embeddings/Microsoft_Excel_Worksheet.xlsx",
    )]);
    entries.push((
        "word/charts/_rels/chart1.xml.rels".into(),
        rels.into_bytes(),
    ));
    entries.push((CHART_WORKBOOK_ENTRY.into(), workbook.to_vec()));
    super::zip_entries(
        entries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect(),
    )
}

/// One chart over its workbook, as Word writes them (`chart_data.docx`,
/// `chart-data.spec.ts`).
pub fn chart_data_docx() -> Vec<u8> {
    let plot = bar_plot_xml("col", "clustered");
    let chart = chart_part_xml(Some("Sales"), &plot, Some("b"));
    chart_with_workbook_docx(&chart, &chart_workbook("", false))
}
