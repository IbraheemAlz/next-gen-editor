//! Issue #948 — the looks an author gives a chart by hand, as they are drawn.

use super::axes_tests::{apart, middle, stroked};
use super::tests::{COSTS, SALES, close, drawn, filled, text_at, texts};
use format_docx::test_fixtures as fx;
use layout::DrawingBox;
use std::sync::Arc;

/// The size of the chart in the tests' document.
const W: f32 = 340.16;
const H: f32 = 170.08;
const GREEN: [u8; 4] = [0, 0xB0, 0x50, 0xFF];

fn columns() -> String {
    fx::bar_plot_xml("col", "clustered")
}

fn part(plot: &str) -> String {
    fx::chart_part_xml(Some("Title"), plot, Some("b"))
}

fn all_texts(d: &DrawingBox) -> Vec<String> {
    texts(d).into_iter().map(|(t, _)| t).collect()
}

#[test]
fn a_plot_stands_in_the_rectangle_its_author_has_drawn() {
    let at = |target: &str| {
        let place = fx::chart_place_xml(target, (0.2, 0.25), Some((0.6, 0.5)));
        drawn(&fx::with_plot_at(&part(&columns()), &place))
    };
    let (left, top, right, bottom) = (0.2 * W, 0.25 * H, 0.8 * W, 0.75 * H);
    /* Without its labels: they hang outside. */
    let d = at("inner");
    let (zero, five) = (text_at(&d, "0"), text_at(&d, "5"));
    close(middle(zero).1, bottom, 0.1, "the foot of the plot");
    close(middle(five).1, top, 0.1, "its head");
    close(zero[2], left - 9.1, 0.1, "the values are left of it");
    /* The first one is the legend's. */
    let columns = filled(&d, SALES);
    close(columns[1][3], bottom, 0.1, "the columns' feet");
    let quarter = (right - left) / 4.0;
    for (i, q) in fx::CHART_CATEGORIES.iter().enumerate() {
        let x = left + (i as f32 + 0.5) * quarter;
        close(middle(text_at(&d, q)).0, x, 0.1, q);
    }
    assert!(text_at(&d, "Q1")[1] > bottom);
    /* With them: the rectangle holds everything. */
    let d = at("outer");
    let (zero, five) = (text_at(&d, "0"), text_at(&d, "5"));
    close(zero[0], left, 0.1, "the values start at its edge");
    close(middle(five).1, top, 0.1, "the head again");
    close(
        text_at(&d, "Q1")[3],
        bottom,
        0.6,
        "the names end at its foot",
    );
    assert!(middle(zero).1 < bottom - 6.0);
}

#[test]
fn title_and_legend_stand_where_they_were_put() {
    let legend = fx::chart_place_xml("", (0.5, 0.1), Some((0.4, 0.12)));
    let xml = part(&columns())
        .replacen(
            "<c:overlay val=\"0\"/></c:title>",
            &(fx::chart_place_xml("", (0.05, 0.02), None) + "</c:title>"),
            1,
        )
        .replacen(
            "<c:legendPos val=\"b\"/>",
            &format!("<c:legendPos val=\"r\"/>{legend}"),
            1,
        );
    let d = drawn(&xml);
    let title = text_at(&d, "Title");
    close(title[0], 0.05 * W, 0.1, "the title's left edge");
    close(title[1], 0.02 * H, 0.1, "its top");
    /* Both entries fit into one row of the box. */
    let (sales, costs) = (text_at(&d, "Sales"), text_at(&d, "Costs"));
    close(sales[1], costs[1], 0.1, "one row");
    assert!(sales[0] > 0.5 * W && costs[2] < 0.9 * W + 1.0);
    close(middle(sales).1, 0.16 * H, 0.6, "in the middle of the box");
    /* Beyond the chart is at its edge. */
    let far = xml.replace("<c:x val=\"0.05\"/>", "<c:x val=\"1.7\"/>");
    let title = text_at(&drawn(&far), "Title");
    close(title[2], W, 0.1, "inside the chart");
}

#[test]
fn a_trend_line_runs_through_the_columns_and_beyond() {
    let line = |extra: &str| {
        let trend = fx::trendline_xml("linear", extra);
        drawn(&part(&fx::in_first_series(&columns(), &trend)))
    };
    let d = line("");
    let (zero, five) = (middle(text_at(&d, "0")).1, middle(text_at(&d, "5")).1);
    let up = |v: f32| zero + (five - zero) * v / 5.0;
    let trend = stroked(&d, GREEN);
    let (first, last) = (trend[0], trend[trend.len() - 1]);
    /* y = 0.16x + 3.3 over the four categories. */
    close(first.x, middle(text_at(&d, "Q1")).0, 0.1, "from the first");
    close(last.x, middle(text_at(&d, "Q4")).0, 0.1, "to the last");
    close(first.y, up(3.46), 0.1, "its height there");
    close(last.y, up(3.94), 0.1, "and there");
    assert!(all_texts(&d).contains(&"Linear (Sales)".to_string()));
    apart(&d);
    /* Two categories on: the axis gets room for them, without names. */
    let forward =
        "<c:forward val=\"2\"/><c:backward val=\"0.5\"/>".to_string() + fx::TREND_SAYS_XML;
    let d = line(&forward);
    let pitch = |d: &DrawingBox| middle(text_at(d, "Q2")).0 - middle(text_at(d, "Q1")).0;
    close(
        pitch(&d) * 6.0,
        pitch(&line("")) * 4.0,
        0.5,
        "six categories",
    );
    let trend = stroked(&d, GREEN);
    let (first, last) = (trend[0], trend[trend.len() - 1]);
    close(last.x - first.x, 5.5 * pitch(&d), 0.1, "how far it goes");
    let says = "y = 0.16x + 3.3\u{2028}R\u{b2} = 0.0516";
    assert!(text_at(&d, says)[3] < last.y, "{:?}", all_texts(&d));
    assert_eq!(filled(&d, SALES).len(), 5, "no column more");
}

#[test]
fn the_numbers_stand_under_their_columns() {
    let xml = fx::chart_part_xml(Some("Title"), &(columns() + fx::CHART_TABLE_XML), None);
    let d = drawn(&xml);
    let bars = [filled(&d, SALES), filled(&d, COSTS)];
    for (k, (name, values)) in fx::CHART_SERIES.iter().enumerate() {
        let own = text_at(&d, name);
        /* Four columns and the key in front of the name. */
        assert_eq!(bars[k].len(), 5, "{name}");
        assert!(bars[k][4][2] < own[0], "{name}");
        for (i, v) in values.iter().enumerate() {
            /* 2.4 and 2.8 are no tick labels; 4.4 and 4.3 neither. */
            let cell = text_at(&d, &v.to_string());
            let above = text_at(&d, fx::CHART_CATEGORIES[i]);
            close(middle(cell).0, middle(above).0, 0.1, "under its category");
            close(middle(cell).1, middle(own).1, 0.6, "in its series' row");
            assert!(above[3] <= cell[1] + 0.5 && own[2] < cell[0]);
        }
    }
    /* The columns end where the table starts. */
    assert!(bars[0][0][3] < text_at(&d, "Q1")[1] + 0.5);
    let bottom = texts(&d).iter().map(|(_, r)| r[3]).fold(0.0, f32::max);
    assert!(bottom < H, "{bottom}");
}

#[test]
fn a_label_says_what_its_author_wrote() {
    let labels = format!(
        "<c:dLbls>{}<c:dLbl><c:idx val=\"1\"/><c:delete val=\"1\"/></c:dLbl>{}{}",
        fx::own_label_xml(3, fx::LABEL_WORDS_XML),
        fx::own_label_xml(
            0,
            "<c:layout><c:manualLayout><c:x val=\"0.1\"/><c:y val=\"-0.05\"/></c:manualLayout></c:layout>"
        ),
        fx::chart_labels_xml(&["showVal"]).replace("<c:dLbls>", "")
    );
    let d = drawn(&part(&fx::in_first_series(&columns(), &labels)));
    let said = all_texts(&d);
    let has = |t: &str| said.contains(&t.to_string());
    assert!(has("Best: 4.5") && has("3.5") && has("4.3"), "{said:?}");
    assert!(!has("4.5") && !has("2.5") && !has("[VALUE]"), "{said:?}");
    /* The first one was dragged away from its column. */
    let bar = filled(&d, SALES)[1];
    let moved = text_at(&d, "4.3");
    close(
        middle(moved).0,
        (bar[0] + bar[2]) / 2.0 + 0.1 * W,
        0.1,
        "dragged",
    );
}

#[test]
fn a_slice_stands_out_and_keeps_its_label() {
    let plain = drawn(&fx::chart_part_xml(
        None,
        &fx::exploded_pie_xml(0, ""),
        None,
    ));
    let d = drawn(&fx::chart_part_xml(
        None,
        &fx::exploded_pie_xml(25, ""),
        None,
    ));
    let size = |d: &Arc<DrawingBox>, c| {
        let r = filled(d, c)[0];
        (r[2] - r[0]).max(r[3] - r[1])
    };
    /* The other slices are smaller by what the first one needs. */
    close(size(&d, COSTS) * 1.25, size(&plain, COSTS), 0.5, "smaller");
    /* The first slice points to the upper right: it stands away from the
    centre of the others. */
    let (first, last) = (filled(&d, SALES)[0], filled(&d, super::tests::FOURTH)[0]);
    assert!(first[0] > last[2] + 1.0, "{first:?} {last:?}");
    /* A label dragged off its slice is tied to it. */
    let labels = |lines: u8| {
        let own = fx::own_label_xml(
            0,
            "<c:layout><c:manualLayout><c:x val=\"0.2\"/><c:y val=\"0\"/></c:manualLayout></c:layout>",
        );
        let rest = fx::chart_labels_xml(&["showPercent"])
            .replace("<c:dLbls>", "")
            .replace(
                "</c:dLbls>",
                &format!("<c:showLeaderLines val=\"{lines}\"/></c:dLbls>"),
            );
        let pie = fx::exploded_pie_xml(0, &format!("<c:dLbls>{own}{rest}"));
        drawn(&fx::chart_part_xml(None, &pie, None)).items.len()
    };
    assert_eq!(labels(1), labels(0) + 1);
}

#[test]
fn a_chart_of_a_report_is_drawn_at_any_size() {
    let all = super::tests::drawings(&super::tests::engine_of(&fx::report_charts_docx()));
    assert_eq!(all.len(), fx::REPORT_CHART_NAMES.len());
    for (d, name) in all.iter().zip(fx::REPORT_CHART_NAMES) {
        assert!(d.items.len() > 8, "{name}");
    }
}
