//! Issue #948 — the looks an author gives a chart by hand: places, labels of
//! single points, trend lines, the numbers under the plot.

use super::*;
use crate::test_fixtures as fx;

fn spec(plot: &str) -> ChartSpec {
    let part = fx::chart_part_xml(Some("Title"), plot, Some("r"));
    parse_chart_xml(part.as_bytes(), None)
}

fn columns() -> String {
    fx::bar_plot_xml("col", "clustered")
}

#[test]
fn an_element_stands_where_its_author_has_put_it() {
    let part = fx::chart_part_xml(Some("Title"), &columns(), Some("r"));
    let s = parse_chart_xml(part.as_bytes(), None);
    assert!(s.plot_place.is_none(), "an empty layout says nothing");
    assert!(s.title.as_ref().unwrap().place.is_none());
    let plot = fx::chart_place_xml("inner", (0.1, 0.2), Some((0.7, 0.5)));
    let legend = "<c:layout><c:manualLayout><c:xMode val=\"edge\"/><c:yMode val=\"edge\"/>\
                  <c:wMode val=\"edge\"/><c:x val=\"0.6\"/><c:y val=\"0.1\"/><c:w val=\"0.9\"/>\
                  <c:h val=\"0.3\"/></c:manualLayout></c:layout>";
    let title = "<c:layout><c:manualLayout><c:x val=\"-0.25\"/><c:y val=\"NaN\"/>\
                 </c:manualLayout></c:layout>";
    let part = fx::with_plot_at(&part, &plot)
        .replacen(
            "<c:legendPos val=\"r\"/>",
            &format!("<c:legendPos val=\"r\"/>{legend}"),
            1,
        )
        .replacen("<c:overlay", &format!("{title}<c:overlay"), 1);
    let s = parse_chart_xml(part.as_bytes(), None);
    let place = |x, y, w, h, inner| ChartPlace { x, y, w, h, inner };
    let edge = |v| Some(ChartOffset::Edge(v));
    assert_eq!(
        s.plot_place,
        Some(place(edge(0.1), edge(0.2), Some(0.7), Some(0.5), true))
    );
    /* `wMode edge`: the right edge, not the width. */
    let l = s.legend.unwrap().place.expect("the legend's");
    assert_eq!((l.x, l.h, l.inner), (edge(0.6), Some(0.3), false));
    assert!((l.w.unwrap() - 0.3).abs() < 1e-6);
    let t = s.title.unwrap().place.expect("the title's");
    assert_eq!(
        t,
        place(Some(ChartOffset::Moved(-0.25)), None, None, None, false)
    );
}

#[test]
fn a_label_can_be_written_by_hand() {
    let range = "<c:extLst><c:ext uri=\"{02D57815-91ED-43cb-92C2-25804820EDAC}\" \
                 xmlns:c15=\"urn:c15\"><c15:datalabelsRange><c15:f>S!D</c15:f>\
                 <c15:dlblRangeCache><c:ptCount val=\"4\"/><c:pt idx=\"1\"><c:v>two</c:v></c:pt>\
                 </c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst>";
    let cells = "<c:extLst><c:ext uri=\"{CE6537A1-D6FC-4f65-9D91-7224C49458BB}\" \
                 xmlns:c15=\"urn:c15\"><c15:showDataLabelsRange val=\"1\"/></c:ext></c:extLst>";
    let dragged = "<c:layout><c:manualLayout><c:x val=\"0.1\"/><c:y val=\"-0.2\"/>\
                   </c:manualLayout></c:layout>";
    let labels = format!(
        "<c:dLbls>{}{}<c:dLbl><c:idx val=\"0\"/><c:delete val=\"1\"/></c:dLbl>{}",
        fx::own_label_xml(3, fx::LABEL_WORDS_XML),
        fx::own_label_xml(1, &(dragged.to_string() + "<c:dLblPos val=\"inEnd\"/>")),
        fx::chart_labels_xml(&["showVal"])
            .replace("<c:dLbls>", "")
            .replace("</c:dLbls>", &format!("{cells}</c:dLbls>"))
    );
    let plot = fx::in_first_series(&columns(), &labels).replacen(
        "</c:ser>",
        &format!("{range}</c:ser>"),
        1,
    );
    let s = spec(&plot);
    let ser = s.series().next().unwrap();
    let l = &ser.labels;
    assert!(l.parts.cell && l.parts.value && !l.parts.category);
    assert_eq!(ser.cells, ["", "two", "", ""]);
    let at: Vec<u32> = l.points.iter().map(|p| p.at).collect();
    assert_eq!(at, [0, 1, 3], "in the order of the points");
    assert!(l.at(0).is_empty() && l.own(0).unwrap().text.is_empty());
    assert_eq!(l.position_at(1), LabelPosition::InsideEnd);
    assert_eq!(l.offset_at(1), (0.1, -0.2));
    assert_eq!(
        (l.position_at(3), l.offset_at(3)),
        (LabelPosition::Auto, (0.0, 0.0))
    );
    let own = l.own(3).unwrap();
    /* The field says what to write, its cached text is a placeholder. */
    assert_eq!(
        own.text,
        [LabelPiece::Text("Best: ".into()), LabelPiece::Value]
    );
    assert_eq!(own.font.bold, Some(true));
}

#[test]
fn a_trend_line_is_a_kind_and_its_numbers() {
    let read = |kind: &str, extra: &str| {
        let line = fx::trendline_xml(kind, extra);
        let s = spec(&fx::in_first_series(&columns(), &line));
        let first = s.series().next().unwrap().trendlines.first().cloned();
        first
    };
    let t = read(
        "poly",
        "<c:order val=\"3\"/><c:forward val=\"2\"/><c:backward val=\"0.5\"/>\
         <c:intercept val=\"1.5\"/><c:dispRSqr val=\"1\"/><c:dispEq val=\"0\"/>",
    )
    .expect("a line");
    assert_eq!(t.kind, TrendKind::Polynomial(3));
    assert_eq!((t.forward, t.backward, t.intercept), (2.0, 0.5, Some(1.5)));
    assert_eq!((t.shows_equation, t.shows_r_squared), (false, true));
    assert_eq!(t.line.paint, ChartPaint::Solid([0, 0xB0, 0x50, 0xFF]));
    assert_eq!(t.title("Sales"), "Poly. (Sales)");
    let kind = |k: &str, extra: &str| read(k, extra).map(|t| (t.kind, t.title("S")));
    let is = |k, t: &str| Some((k, t.to_string()));
    assert_eq!(kind("linear", ""), is(TrendKind::Linear, "Linear (S)"));
    assert_eq!(kind("exp", ""), is(TrendKind::Exponential, "Expon. (S)"));
    assert_eq!(kind("log", ""), is(TrendKind::Logarithmic, "Log. (S)"));
    assert_eq!(kind("power", ""), is(TrendKind::Power, "Power (S)"));
    assert_eq!(
        kind("movingAvg", "<c:period val=\"3\"/>"),
        is(TrendKind::MovingAverage(3), "3 per. Mov. Avg. (S)")
    );
    assert_eq!(
        kind("poly", "<c:order val=\"99\"/>"),
        is(TrendKind::Polynomial(6), "Poly. (S)")
    );
    assert_eq!(kind("other", ""), None);
    let named = spec(&fx::in_first_series(
        &columns(),
        "<c:trendline><c:name>Our goal</c:name><c:trendlineType val=\"linear\"/></c:trendline>",
    ));
    let t = &named.series().next().unwrap().trendlines[0];
    assert_eq!(t.title("Sales"), "Our goal");
    /* A million of them is not. */
    let many = fx::trendline_xml("linear", "").repeat(1000);
    let s = spec(&fx::in_first_series(&columns(), &many));
    assert_eq!(s.series().next().unwrap().trendlines.len(), MAX_TRENDLINES);
}

#[test]
fn numbers_under_the_plot_and_slices_that_stand_out() {
    let s = spec(&(columns() + fx::CHART_TABLE_XML));
    let t = s.data_table.expect("a table");
    assert!(t.rows && t.columns && t.outline && t.keys);
    assert!(spec(&columns()).data_table.is_none());
    let pie = fx::exploded_pie_xml(20, "<c:explosion val=\"5\"/>");
    let s = spec(&pie);
    let ser = s.series().next().unwrap();
    assert_eq!((ser.explosion(0), ser.explosion(1)), (0.2, 0.05));
}
