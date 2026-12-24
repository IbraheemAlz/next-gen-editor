//! Issue #948 — which axes the groups of a combination chart stand over.

use super::*;
use crate::test_fixtures as fx;

fn spec(plot: &str) -> ChartSpec {
    let part = fx::chart_part_xml(Some("Both"), plot, None);
    parse_chart_xml(part.as_bytes(), None)
}

fn kinds(s: &ChartSpec) -> Vec<(&'static str, bool)> {
    s.plots.iter().map(|p| (p.kind.label(), p.second)).collect()
}

#[test]
fn a_line_over_columns_brings_its_own_pair_of_axes() {
    let s = spec(&fx::combo_plot_xml());
    assert!(s.is_drawn());
    assert_eq!(s.description(), "Combination chart: Both");
    assert_eq!(kinds(&s), [("Column chart", false), ("Line chart", true)]);
    assert_eq!(s.value_axis.crosses, AxisCrossing::Zero);
    let second = s.second_axes.as_deref().expect("a second pair");
    assert_eq!(second.value.crosses, AxisCrossing::Max);
    assert_eq!(second.value.format.as_deref(), Some("0%"));
    assert!(second.category.deleted && !second.value.deleted);
    /* Whatever the file writes first: the first group's axes are the first
    pair, the axes stand in any order. */
    let line = fx::margin_line_xml([3, 4], "");
    let turned = line.clone() + &fx::combo_plot_xml().replacen(&line, "", 1);
    let s = spec(&turned);
    assert_eq!(kinds(&s), [("Line chart", false), ("Column chart", true)]);
    assert_eq!(s.value_axis.crosses, AxisCrossing::Max);
    assert!(s.category_axis.deleted);
    assert!(!s.second_axes.unwrap().category.deleted);
}

#[test]
fn a_category_axis_both_pairs_name_is_drawn_once() {
    let plot = fx::bar_plot_xml("col", "clustered")
        + &fx::margin_line_xml([1, 4], "")
        + &fx::second_axes_xml("0%");
    let s = spec(&plot);
    let second = s.second_axes.as_deref().expect("a second pair");
    assert!(second.category.deleted && !s.category_axis.deleted);
    assert_eq!(second.value.format.as_deref(), Some("0%"));
    /* The same axes in another order are the same pair. */
    let same = fx::bar_plot_xml("col", "clustered") + &fx::margin_line_xml([2, 1], "");
    let s = spec(&same);
    assert!(s.is_drawn() && s.second_axes.is_none());
    assert_eq!(kinds(&s), [("Column chart", false), ("Line chart", false)]);
    /* An id that leads nowhere is an axis the file does not show. */
    let lost = fx::bar_plot_xml("col", "clustered") + &fx::margin_line_xml([8, 9], "");
    let second = *spec(&lost).second_axes.expect("a second pair");
    assert!(second.category.deleted && second.value.deleted);
}

#[test]
fn areas_lie_under_columns_and_columns_under_lines() {
    let area = |ids: &str| {
        format!(
            "<c:areaChart>{}{ids}</c:areaChart>",
            fx::chart_series_xml(5, "Area", &[1.0], "")
        )
    };
    let ids = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";
    let plot = fx::margin_line_xml([1, 2], "") + &fx::bar_plot_xml("col", "stacked") + &area(ids);
    let all = [
        ("Area chart", false),
        ("Column chart", false),
        ("Line chart", false),
    ];
    assert_eq!(kinds(&spec(&plot)), all);
}

#[test]
fn groups_that_share_no_plane_are_named() {
    let columns = fx::bar_plot_xml("col", "clustered");
    let third = format!(
        "{columns}{}{}",
        fx::margin_line_xml([3, 4], ""),
        fx::margin_line_xml([5, 6], "")
    );
    let lying = columns.clone() + &fx::bar_plot_xml("bar", "clustered");
    let points =
        columns.clone() + &fx::scatter_plot_xml("lineMarker").replace("valAx>", "ignored>");
    for plot in [third, lying, points, fx::pie_plot_xml() + &columns] {
        let s = spec(&plot);
        assert!(!s.is_drawn(), "{plot}");
        assert_eq!(s.description(), "Combination chart: Both");
    }
}

#[test]
fn a_crossing_is_a_place_or_a_value() {
    let with = |xml: &str| {
        let plot = fx::bar_plot_xml("col", "clustered");
        spec(&plot.replacen("<c:crosses val=\"autoZero\"/>", xml, 1))
            .category_axis
            .crosses
    };
    assert_eq!(with("<c:crosses val=\"min\"/>"), AxisCrossing::Min);
    assert_eq!(with("<c:crosses val=\"max\"/>"), AxisCrossing::Max);
    assert_eq!(with("<c:crossesAt val=\"2.5\"/>"), AxisCrossing::At(2.5));
    for xml in ["", "<c:crossesAt val=\"NaN\"/>", "<c:crosses val=\"?\"/>"] {
        assert_eq!(with(xml), AxisCrossing::Zero, "{xml}");
    }
}
