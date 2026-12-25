//! Issue #1406 — a chart of which only a part is drawn says so
//! ([`ChartSpec::cut_short`]): a curve that stops early looks like one that
//! ends there.

use super::*;
use crate::test_fixtures as fx;

fn is_cut_short(plot: &str) -> bool {
    let xml = fx::chart_part_xml(None, plot, None);
    parse_chart_xml(xml.as_bytes(), None).cut_short
}

fn lines(series: usize, points: usize, extra: &str) -> String {
    let values = vec![1.0; points];
    let all: String = (0..series)
        .map(|i| fx::chart_series_xml(i, "S", &values, extra))
        .collect();
    format!("<c:lineChart>{all}</c:lineChart>")
}

#[test]
fn a_chart_says_when_only_a_part_of_it_is_drawn() {
    assert!(!is_cut_short(&lines(2, 4, "")));
    assert!(!is_cut_short(&lines(MAX_CHART_SERIES, 1, "")));
    assert!(is_cut_short(&lines(MAX_CHART_SERIES + 1, 1, "")), "series");
    assert!(!is_cut_short(&lines(1, MAX_CHART_POINTS, "")));
    assert!(is_cut_short(&lines(1, MAX_CHART_POINTS + 1, "")), "points");

    let trends = |n: usize| "<c:trendline/>".repeat(n);
    assert!(!is_cut_short(&lines(1, 4, &trends(MAX_TRENDLINES))));
    assert!(
        is_cut_short(&lines(1, 4, &trends(MAX_TRENDLINES + 1))),
        "trend lines"
    );

    let label = |i: usize| format!("<c:dLbl><c:idx val=\"{i}\"/><c:showVal val=\"1\"/></c:dLbl>");
    let labels: String = (0..MAX_CHART_POINTS).map(label).collect();
    let bars = |series: usize| {
        let series = "<c:ser/>".repeat(series);
        format!("<c:barChart>{series}<c:dLbls>{labels}</c:dLbls></c:barChart>")
    };
    assert!(!is_cut_short(&bars(4)));
    assert!(is_cut_short(&bars(5)), "labels");
}
