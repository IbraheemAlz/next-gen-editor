//! Issue #947 — a chart whose numbers were changed: what the part says, what
//! the workbook in it says, and that nothing else was touched.

use super::*;
use crate::opc::limits::{PackageLimits, read_package_entries};
use crate::test_fixtures as fx;

type Entries = Vec<(String, Vec<u8>)>;

fn columns() -> String {
    fx::over_chart_cells(&fx::chart_part_xml(
        Some("Title"),
        &fx::bar_plot_xml("col", "clustered"),
        Some("b"),
    ))
}

fn unzipped(bytes: &[u8]) -> Entries {
    read_package_entries(bytes, &PackageLimits::DEFAULT).expect("a package")
}

fn entry(all: &Entries, name: &str) -> String {
    let (_, bytes) = all.iter().find(|(n, _)| n == name).expect(name);
    String::from_utf8(bytes.clone()).expect("text")
}

/// The edit `change` makes, the part and the workbook's entries after it.
fn edit(part: &str, book: &[u8], change: impl Fn(&mut ChartData)) -> (String, Entries) {
    let source = ChartSource::Workbook(book);
    let now = chart_now(part.as_bytes(), source).expect("a chart");
    assert!(!now.locked);
    let mut wanted = now.data;
    change(&mut wanted);
    let done = edited(part.as_bytes(), source, &wanted).expect("an edit");
    let part = String::from_utf8(done.part).expect("text");
    let book = done.workbook.expect("a workbook");
    /* What was asked for is what the next one to open it reads. */
    let after = chart_now(part.as_bytes(), ChartSource::Workbook(&book)).expect("a chart");
    assert!(!after.locked);
    for (i, s) in wanted.series.iter_mut().enumerate() {
        s.source = Some(i);
    }
    assert_eq!(after.data, wanted);
    (part, unzipped(&book))
}

const SHEET: &str = "xl/worksheets/sheet1.xml";
const TABLE: &str = "xl/tables/table1.xml";

#[test]
fn one_number_changes_and_every_other_byte_stays() {
    let (part, book) = (columns(), fx::chart_workbook("", false));
    let (new, after) = edit(&part, &book, |d| d.series[1].values[2] = Some(-7.25));
    assert_eq!(new, part.replacen("<c:v>1.8</c:v>", "<c:v>-7.25</c:v>", 1));
    let before = unzipped(&book);
    for (name, bytes) in &before {
        if name != SHEET {
            assert_eq!(entry(&after, name).as_bytes(), bytes, "{name}");
        }
    }
    let (old, sheet) = (entry(&before, SHEET), entry(&after, SHEET));
    assert_eq!(
        sheet,
        old.replacen("<v>1.8</v>", "<v>-7.25</v>", 1),
        "the cell keeps its look"
    );
    /* Asked for what it says: not a byte. */
    let source = ChartSource::Workbook(&book);
    let now = chart_now(part.as_bytes(), source).unwrap().data;
    let same = edited(part.as_bytes(), source, &now).unwrap();
    assert_eq!((same.part, same.workbook), (part.into_bytes(), None));
}

#[test]
fn a_row_and_a_series_more() {
    let (part, book) = (columns(), fx::chart_workbook("", false));
    let (new, after) = edit(&part, &book, |d| {
        d.categories.push("المجموع & <x>".into());
        for s in &mut d.series {
            s.values.push(Some(9.5));
        }
        d.series.push(SeriesData {
            name: "Goal".into(),
            values: vec![Some(1.0), None, Some(3.0), None, Some(5.0)],
            source: None,
        });
    });
    for f in ["$A$2:$A$6", "$B$2:$B$6", "$C$2:$C$6", "$D$2:$D$6", "$D$1"] {
        assert!(new.contains(&format!("<c:f>Sheet1!{f}</c:f>")), "{f}");
    }
    assert!(new.contains("<c:idx val=\"2\"/><c:order val=\"2\"/>"));
    assert_eq!(new.matches("<c:ptCount val=\"5\"/>").count(), 6);
    let sheet = entry(&after, SHEET);
    assert!(sheet.contains("<dimension ref=\"A1:D6\"/>"), "{sheet}");
    assert!(sheet.contains("<c r=\"D1\" t=\"inlineStr\"><is><t>Goal</t></is></c>"));
    assert!(
        sheet.contains("<c r=\"B6\" s=\"1\"><v>9.5</v></c>"),
        "looks as B5"
    );
    assert!(sheet.contains("<is><t>المجموع &amp; &lt;x&gt;</t></is>"));
    assert!(sheet.contains("<row r=\"2\" spans=\"1:4\">"));
    assert!(!sheet.contains("r=\"D3\""), "an empty cell is none");
    /* Excel refuses a table whose heads and size are not the cells'. */
    let table = entry(&after, TABLE);
    assert!(table.contains("ref=\"A1:D6\"") && table.contains("<tableColumns count=\"4\">"));
    assert!(table.contains("<tableColumn id=\"4\" name=\"Goal\"/></tableColumns>"));
}

#[test]
fn what_is_taken_away_leaves_the_block_whole() {
    let (part, book) = (columns(), fx::chart_workbook("", false));
    let (new, after) = edit(&part, &book, |d| {
        d.series.remove(0);
        d.categories.remove(1);
        d.series[0].values.remove(1);
    });
    assert!(!new.contains("Sales") && new.contains("<c:f>Sheet1!$B$2:$B$4</c:f>"));
    let sheet = entry(&after, SHEET);
    assert!(sheet.contains("<c r=\"B1\" t=\"inlineStr\"><is><t>Costs</t></is></c>"));
    assert!(sheet.contains("<c r=\"B3\" s=\"1\"><v>1.8</v></c>"));
    for gone in ["C1", "A5"] {
        assert!(!sheet.contains(&format!("r=\"{gone}\"")), "{gone}: {sheet}");
    }
    for empty in ["C2", "B5", "C5"] {
        assert!(
            sheet.contains(&format!("<c r=\"{empty}\" s=\"1\"/>")),
            "{empty}"
        );
    }
    let table = entry(&after, TABLE);
    assert!(table.contains("ref=\"A1:B4\"") && !table.contains("Sales"));
    assert!(table.contains("<tableColumn id=\"2\" name=\"Costs\"/></tableColumns>"));
}

#[test]
fn cells_that_belong_to_somebody_else_are_never_written_over() {
    let total = "<row r=\"6\"><c r=\"B6\"><f>SUM(B2:B5)</f><v>14.8</v></c></row>";
    let (part, book) = (columns(), fx::chart_workbook(total, false));
    let source = ChartSource::Workbook(&book);
    let mut wanted = chart_now(part.as_bytes(), source).unwrap().data;
    wanted.categories.push("Q5".into());
    wanted
        .series
        .iter_mut()
        .for_each(|s| s.values.push(Some(1.0)));
    let new = edited(part.as_bytes(), source, &wanted);
    assert_eq!(new, Err(ChartEditError::Locked));
    /* A formula that is the chart's own gives way to the number, and the
    list of formulas with it. */
    let (_, plain) = edit(&part, &fx::chart_workbook("", false), |d| {
        d.series[0].values[0] = Some(1.0);
    });
    let mut entries = unzipped(&fx::chart_workbook("", true));
    for (name, bytes) in &mut entries {
        if name == SHEET {
            let sheet = String::from_utf8(bytes.clone()).unwrap();
            *bytes = sheet
                .replacen("<v>4.3</v>", "<f>4+0.3</f><v>4.3</v>", 1)
                .into_bytes();
        }
    }
    let book = fx::zip_entries(entries.iter().map(|(n, b)| (n.as_str(), &b[..])).collect());
    let (_, after) = edit(&part, &book, |d| d.series[0].values[0] = Some(1.0));
    assert_eq!(entry(&after, SHEET), entry(&plain, SHEET));
    let names: Vec<&String> = after.iter().map(|(n, _)| n).collect();
    assert!(!names.iter().any(|n| n.contains("calcChain")));
    for part in ["[Content_Types].xml", "xl/_rels/workbook.xml.rels"] {
        assert!(!entry(&after, part).contains("calcChain"), "{part}");
    }
}

#[test]
fn a_chart_whose_numbers_are_elsewhere_keeps_them() {
    let part = columns();
    let book = fx::chart_workbook("", false);
    let locked = |part: &str, source| chart_now(part.as_bytes(), source).unwrap().locked;
    assert!(!locked(&part, ChartSource::Workbook(&book)));
    assert!(locked(&part, ChartSource::Elsewhere));
    assert!(locked(&part, ChartSource::Workbook(b"no workbook")));
    for other in [
        "(Sheet1!$C$2,Sheet1!$C$5)",
        "Lost!$C$2:$C$5",
        "Name",
        "Sheet1!$C$2:$C$4",
    ] {
        let part = part.replace("Sheet1!$C$2:$C$5", other);
        assert!(locked(&part, ChartSource::Workbook(&book)), "{other}");
    }
    let mut wanted = chart_now(part.as_bytes(), ChartSource::Elsewhere)
        .unwrap()
        .data;
    wanted.legend = None;
    /* Its looks can be changed all the same. */
    assert!(edited(part.as_bytes(), ChartSource::Elsewhere, &wanted).is_ok());
    wanted.series[0].values[0] = None;
    let new = edited(part.as_bytes(), ChartSource::Elsewhere, &wanted);
    assert_eq!(new, Err(ChartEditError::Locked));
    /* Points with an x value of their own, and a kind that is not drawn. */
    for plot in [fx::scatter_plot_xml("lineMarker"), fx::surface_plot_xml()] {
        let part = fx::chart_part_xml(None, &plot, None);
        assert_eq!(chart_now(part.as_bytes(), ChartSource::Part), None);
    }
    for size in [0, MAX_ROWS + 1] {
        let mut wanted = chart_now(part.as_bytes(), ChartSource::Part).unwrap().data;
        wanted.categories.resize(size, String::new());
        wanted
            .series
            .iter_mut()
            .for_each(|s| s.values.resize(size, None));
        let new = edited(part.as_bytes(), ChartSource::Part, &wanted);
        assert_eq!(new, Err(ChartEditError::Size));
    }
}

/// The names of the elements in the plot area of `part`.
fn elements(part: &str) -> Vec<String> {
    let root = parse(part).unwrap();
    let area = root.at(&["chart", "plotArea"]).unwrap();
    area.kids.iter().map(|k| k.name.to_string()).collect()
}

#[test]
fn a_chart_becomes_every_other_kind_and_comes_back() {
    use ChartChoice as K;
    let shaped = fx::bar_plot_xml("col", "clustered").replacen(
        "</c:tx>",
        "</c:tx><c:spPr><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></c:spPr>\
         <c:invertIfNegative val=\"0\"/><c:dLbls><c:dLblPos val=\"outEnd\"/><c:showVal val=\"1\"/></c:dLbls>",
        1,
    );
    let part = fx::chart_part_xml(Some("Title"), &shaped, Some("b"));
    let all = [K::Bar, K::Line, K::Area, K::Pie, K::Doughnut, K::Column];
    let mut now = part.clone();
    for kind in all {
        let mut wanted = chart_now(now.as_bytes(), ChartSource::Part).unwrap().data;
        let numbers = (wanted.categories.clone(), wanted.series.clone());
        wanted.kind = Some(kind);
        let new = edited(now.as_bytes(), ChartSource::Part, &wanted).unwrap();
        now = String::from_utf8(new.part).unwrap();
        let after = chart_now(now.as_bytes(), ChartSource::Part).unwrap().data;
        assert_eq!(after.kind, Some(kind));
        assert_eq!((after.categories, after.series), numbers, "{kind:?}");
        let axes = elements(&now).iter().filter(|n| n.ends_with("Ax")).count();
        let round = matches!(kind, K::Pie | K::Doughnut);
        assert_eq!(axes, if round { 0 } else { 2 }, "{kind:?}");
        assert!(kind == K::Bar || !now.contains("dLblPos"), "{kind:?}");
        assert_eq!(now.contains("<c:smooth val=\"0\"/>"), kind == K::Line);
        assert!(!now.contains("<c:axPos val=\"l\"/></c:scaling>"));
        /* The colour of a column is the colour of the line. */
        if kind == K::Line {
            let line = "<c:spPr><a:ln w=\"28575\" cap=\"rnd\"><a:solidFill>\
                        <a:srgbClr val=\"112233\"/></a:solidFill><a:round/></a:ln></c:spPr>\
                        <c:marker><c:symbol val=\"none\"/></c:marker>";
            assert!(now.contains(line), "{now}");
        }
        if kind == K::Area {
            assert!(now.contains(
                "<c:spPr><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></c:spPr>"
            ));
        }
    }
    /* Bars that lie have their categories on the left. */
    let mut wanted = chart_now(part.as_bytes(), ChartSource::Part).unwrap().data;
    wanted.kind = Some(K::Bar);
    let new = edited(part.as_bytes(), ChartSource::Part, &wanted).unwrap();
    let new = String::from_utf8(new.part).unwrap();
    let at = |what: &str| new.find(what).unwrap();
    assert!(at("<c:axPos val=\"l\"/>") < at("<c:axPos val=\"b\"/>"));
}

#[test]
fn title_legend_and_labels() {
    let part = fx::chart_part_xml(
        Some("Title"),
        &fx::bar_plot_xml("col", "clustered"),
        Some("r"),
    );
    let edit = |part: &str, change: &dyn Fn(&mut ChartData)| {
        let mut wanted = chart_now(part.as_bytes(), ChartSource::Part).unwrap().data;
        change(&mut wanted);
        let new = edited(part.as_bytes(), ChartSource::Part, &wanted).unwrap();
        let new = String::from_utf8(new.part).unwrap();
        let after = chart_now(new.as_bytes(), ChartSource::Part).unwrap().data;
        assert_eq!(after, wanted, "{new}");
        new
    };
    /* The title keeps its look. */
    let new = edit(&part, &|d| d.title = Some("Sales & \u{627}".into()));
    assert_eq!(
        new,
        part.replacen("<a:t>Title<", "<a:t>Sales &amp; \u{627}<", 1)
    );
    let none = edit(&part, &|d| (d.title, d.legend) = (None, None));
    assert!(!none.contains("<c:title>") && !none.contains("<c:legend>"));
    assert!(none.contains("<c:autoTitleDeleted val=\"1\"/>"));
    let back = edit(&none, &|d| {
        d.title = Some("Again".into());
        d.legend = Some(LegendPosition::Left);
    });
    assert!(back.contains("<c:chart><c:title>") && back.contains("<c:legendPos val=\"l\"/>"));
    let on = edit(&part, &|d| d.labels = true);
    assert_eq!(on.matches("<c:showVal val=\"1\"/>").count(), 2);
    let flags = on.find("<c:dLbls>").unwrap();
    assert!(on.find("</c:tx>").unwrap() < flags && flags < on.find("<c:cat>").unwrap());
    assert_eq!(edit(&on, &|d| d.labels = false), part);
    /* An automatic title: its looks go with the words. */
    let auto = part.replacen(
        &part[part.find("<c:tx>").unwrap()..part.find("<c:overlay").unwrap()],
        "",
        1,
    );
    let auto = auto.replacen(
        "</c:title>",
        "<c:txPr><a:bodyPr rot=\"0\"/><a:p><a:pPr><a:defRPr sz=\"2000\"/></a:pPr></a:p></c:txPr></c:title>",
        1,
    );
    let named = edit(&auto, &|d| d.title = Some("Mine".into()));
    assert!(named.contains(
        "<c:tx><c:rich><a:bodyPr rot=\"0\"/><a:p><a:pPr><a:defRPr sz=\"2000\"/></a:pPr><a:r>"
    ));
    assert!(!named.contains("txPr"));
}

#[test]
fn a_line_taken_out_of_a_combination_takes_its_axes_along() {
    let part = fx::chart_part_xml(Some("Both"), &fx::combo_plot_xml(), None);
    let mut wanted = chart_now(part.as_bytes(), ChartSource::Part).unwrap().data;
    assert_eq!((wanted.kind, wanted.series.len()), (None, 3));
    assert_eq!(wanted.series[2].name, "Margin", "in the order of the file");
    /* A series behind the line is a line. */
    let mut more = wanted.clone();
    more.series.push(SeriesData {
        name: "Goal".into(),
        values: vec![Some(0.3); 4],
        source: None,
    });
    let new = edited(part.as_bytes(), ChartSource::Part, &more)
        .unwrap()
        .part;
    let spec = parse_chart_xml(&new, None);
    assert_eq!(spec.plots[1].series[1].name, "Goal");
    assert!(spec.plots[1].second);
    wanted.series.pop();
    wanted.series[1].values[0] = Some(8.0);
    let new = edited(part.as_bytes(), ChartSource::Part, &wanted)
        .unwrap()
        .part;
    let new = String::from_utf8(new).unwrap();
    assert_eq!(elements(&new), ["layout", "barChart", "catAx", "valAx"]);
    let after = chart_now(new.as_bytes(), ChartSource::Part).unwrap().data;
    assert_eq!(after.series[1].values[0], Some(8.0));
    assert_eq!(after.kind, Some(ChartChoice::Column));
}

#[test]
fn a_date_stays_the_number_of_its_day() {
    let dates = "<c:numRef><c:f>S!B</c:f><c:numCache><c:formatCode>mmm\\-yy</c:formatCode>\
                 <c:ptCount val=\"4\"/><c:pt idx=\"0\"><c:v>45292</c:v></c:pt><c:pt idx=\"1\">\
                 <c:v>45323</c:v></c:pt><c:pt idx=\"2\"><c:v>45352</c:v></c:pt><c:pt idx=\"3\">\
                 <c:v>45383</c:v></c:pt></c:numCache></c:numRef>";
    let plot = fx::bar_plot_xml("col", "clustered");
    let from = plot.find("<c:strRef><c:f>S!B").unwrap();
    let to = from + plot[from..].find("</c:strRef>").unwrap() + "</c:strRef>".len();
    let plot = plot.replace(&plot[from..to], dates);
    let part = fx::over_chart_cells(&fx::chart_part_xml(None, &plot, None));
    let book = fx::chart_workbook("", false);
    let source = ChartSource::Workbook(&book);
    let mut wanted = chart_now(part.as_bytes(), source).unwrap().data;
    assert_eq!(wanted.categories, ["Jan-24", "Feb-24", "Mar-24", "Apr-24"]);
    wanted.categories.remove(0);
    wanted
        .series
        .iter_mut()
        .for_each(|s| _ = s.values.remove(0));
    let new = edited(part.as_bytes(), source, &wanted).unwrap();
    let text = String::from_utf8(new.part.clone()).unwrap();
    assert!(text.contains("<c:pt idx=\"0\"><c:v>45323</c:v></c:pt>") && !text.contains("45292"));
    let sheet = entry(&unzipped(&new.workbook.unwrap()), SHEET);
    assert!(sheet.contains("<c r=\"A2\"><v>45323</v></c>"), "{sheet}");
    /* A word among them makes all of them words. */
    let mut wanted = chart_now(part.as_bytes(), source).unwrap().data;
    wanted.categories[3] = "Total".into();
    let new = edited(part.as_bytes(), source, &wanted).unwrap();
    let now = chart_now(&new.part, ChartSource::Part).unwrap().data;
    assert_eq!(now.categories, ["Jan-24", "Feb-24", "Mar-24", "Total"]);
}

#[test]
fn many_points_are_quick() {
    let values: Vec<f64> = (0..MAX_ROWS).map(|i| i as f64).collect();
    let series = fx::chart_series_xml(0, "Many", &values, "");
    let plot = format!(
        "<c:lineChart><c:grouping val=\"standard\"/>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/>\
         </c:lineChart>{}",
        fx::chart_axes_xml(false)
    );
    let part = fx::chart_part_xml(None, &plot, None);
    let mut wanted = chart_now(part.as_bytes(), ChartSource::Part).unwrap().data;
    wanted.series[0].values[MAX_ROWS - 1] = None;
    let new = edited(part.as_bytes(), ChartSource::Part, &wanted)
        .unwrap()
        .part;
    let now = chart_now(&new, ChartSource::Part).unwrap().data;
    assert_eq!(now, wanted);
    /* One more than the reader draws: not a chart to edit. */
    let more = part.replace(
        &format!("<c:ptCount val=\"{MAX_ROWS}\"/>"),
        &format!("<c:ptCount val=\"{}\"/>", MAX_ROWS + 1),
    );
    assert_eq!(chart_now(more.as_bytes(), ChartSource::Part), None);
}
