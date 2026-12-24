//! Issue #948 — charts over a second pair of axes, and axes that stand
//! somewhere else than on the left and at the bottom.

use super::tests::{COSTS, SALES, THIRD, close, drawn, filled, text_at, texts};
use format_docx::test_fixtures as fx;
use layout::{DrawingBox, DrawingItem, PathSeg, Point};

pub(super) fn middle(r: [f32; 4]) -> (f32, f32) {
    ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0)
}

/// The points of the longest line stroked in `color`.
pub(super) fn stroked(d: &DrawingBox, color: [u8; 4]) -> Vec<Point> {
    let lines = d.items.iter().filter_map(|i| match i {
        DrawingItem::Path(p) => {
            let s = p.stroke.as_ref()?;
            (s.paint == layout::VectorPaint::Solid(color)).then(|| {
                p.path
                    .segs()
                    .iter()
                    .filter_map(|s| match *s {
                        PathSeg::MoveTo(a) | PathSeg::LineTo(a) => Some(a),
                        PathSeg::CubicTo(_, _, a) | PathSeg::QuadTo(_, a) => Some(a),
                        PathSeg::Close => None,
                    })
                    .collect::<Vec<_>>()
            })
        }
        _ => None,
    });
    lines.max_by_key(Vec::len).unwrap_or_default()
}

fn combo(change: impl Fn(String) -> String) -> std::sync::Arc<DrawingBox> {
    let part = fx::chart_part_xml(Some("Title"), &fx::combo_plot_xml(), Some("b"));
    drawn(&change(part))
}

/// Nothing written in the chart lies over anything else written there.
pub(super) fn apart(d: &DrawingBox) {
    let all = texts(d);
    for (i, (a, r)) in all.iter().enumerate() {
        for (b, s) in &all[i + 1..] {
            let apart = r[2] <= s[0] || s[2] <= r[0] || r[3] <= s[1] + 0.3 || s[3] <= r[1] + 0.3;
            assert!(apart, "{a:?} {r:?} over {b:?} {s:?}");
        }
        assert!(
            r[0] > -0.5 && r[1] > -0.5 && r[2] < 340.7 && r[3] < 170.6,
            "{a} {r:?}"
        );
    }
}

#[test]
fn a_line_on_a_second_axis_is_drawn_over_the_columns() {
    let d = combo(|p| p);
    apart(&d);
    /* The columns stand as without the line, over the axis on the left. */
    let (sales, costs) = (filled(&d, SALES), filled(&d, COSTS));
    assert_eq!((sales.len(), costs.len()), (5, 5));
    let (zero, five) = (middle(text_at(&d, "0")), middle(text_at(&d, "5")));
    let left = |v: f32| zero.1 + (five.1 - zero.1) * v / 5.0;
    for (i, b) in sales[1..].iter().enumerate() {
        close(b[1], left(fx::CHART_SERIES[0].1[i] as f32), 0.6, "a column");
        close(b[3], zero.1, 0.6, "its foot");
    }
    /* The line goes by the axis on the right. */
    let (none, most) = (middle(text_at(&d, "0%")), middle(text_at(&d, "40%")));
    close(none.1, zero.1, 0.01, "both axes start at the same height");
    close(most.1, five.1, 0.01, "and end at the same");
    assert!(
        text_at(&d, "0%")[0] > sales[4][2] + 9.0,
        "right of the plot"
    );
    assert!(text_at(&d, "5")[2] < sales[1][0]);
    let line = stroked(&d, THIRD);
    assert_eq!(line.len(), 4);
    for (i, p) in line.iter().enumerate() {
        let v = fx::CHART_MARGIN[i] as f32;
        close(p.y, none.1 + (most.1 - none.1) * v / 0.4, 0.6, "a point");
        close(
            p.x,
            middle(text_at(&d, fx::CHART_CATEGORIES[i])).0,
            0.6,
            "over its name",
        );
    }
    /* One legend for all three. */
    let names: Vec<f32> = ["Sales", "Costs", "Margin"]
        .iter()
        .map(|n| text_at(&d, n)[0])
        .collect();
    assert!(names[0] < names[1] && names[1] < names[2]);
}

#[test]
fn a_chart_from_right_to_left_mirrors_both_axes() {
    let reversed = |p: String| {
        let turned = p.replacen("val=\"minMax\"", "val=\"maxMin\"", 1);
        assert_ne!(turned, p);
        turned
    };
    let d = combo(reversed);
    apart(&d);
    let sales = filled(&d, SALES);
    assert!(sales[1][0] > sales[4][0], "Q1 is on the right");
    assert!(text_at(&d, "5")[0] > sales[1][2], "its values too");
    assert!(
        text_at(&d, "40%")[2] < sales[4][0],
        "the shares on the left"
    );
    /* The hidden category axis follows the one that is seen. */
    let line = stroked(&d, THIRD);
    for (i, p) in line.iter().enumerate() {
        close(
            p.x,
            middle(text_at(&d, fx::CHART_CATEGORIES[i])).0,
            0.6,
            "over its name",
        );
    }
}

#[test]
fn a_second_axis_shares_the_categories_and_gives_way() {
    /* As openpyxl writes it: one category axis for both, and nothing says
    that the second value axis stands on the right. */
    let shared = |p: String| {
        let from = p.find("<c:catAx><c:axId val=\"3\"/>").unwrap();
        let to = from + p[from..].find("</c:catAx>").unwrap() + "</c:catAx>".len();
        let own = p[from..to].to_string();
        p.replace(&own, "")
            .replace("<c:axId val=\"3\"/>", "<c:axId val=\"1\"/>")
            .replace("<c:crossAx val=\"3\"/>", "<c:crossAx val=\"1\"/>")
            .replace("<c:crosses val=\"max\"/>", "<c:crosses val=\"autoZero\"/>")
    };
    let d = combo(shared);
    apart(&d);
    let sales = filled(&d, SALES);
    assert!(text_at(&d, "40%")[0] > sales[4][2]);
    assert_eq!(stroked(&d, THIRD).len(), 4);
    /* And where the FIRST one says so, the second stays on the left. */
    let first = |p: String| {
        let p = shared(p);
        let at = p.find("<c:valAx><c:axId val=\"2\"/>").unwrap();
        let (a, b) = p.split_at(at);
        a.to_string() + &b.replacen("val=\"autoZero\"", "val=\"max\"", 1)
    };
    let d = combo(first);
    apart(&d);
    let sales = filled(&d, SALES);
    assert!(text_at(&d, "5")[0] > sales[4][2]);
    assert!(text_at(&d, "40%")[2] < sales[1][0]);
}

#[test]
fn columns_and_points_stand_on_a_second_axis_too() {
    let columns = |p: String| {
        p.replace("<c:lineChart>", "<c:barChart><c:barDir val=\"col\"/>")
            .replace("</c:lineChart>", "<c:gapWidth val=\"300\"/></c:barChart>")
    };
    let d = combo(columns);
    let (sales, margin) = (filled(&d, SALES), filled(&d, THIRD));
    assert_eq!(margin.len(), 5);
    let most = middle(text_at(&d, "40%")).1;
    let none = middle(text_at(&d, "0%")).1;
    close(
        margin[4][1],
        none + (most - none) * 0.35 / 0.4,
        0.6,
        "a column",
    );
    close(margin[4][3], sales[4][3], 0.6, "on the same foot");
    /* Points at x values over columns: 1 is the first column's middle. */
    let points = |p: String| {
        let from = p.find("<c:lineChart>").unwrap();
        let to = p.find("</c:lineChart>").unwrap() + "</c:lineChart>".len();
        let pts = |v: [f64; 2]| {
            format!(
                "<c:numLit><c:pt idx=\"0\"><c:v>{}</c:v></c:pt><c:pt idx=\"1\"><c:v>{}</c:v>\
                 </c:pt></c:numLit>",
                v[0], v[1]
            )
        };
        let scatter = format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:ser><c:idx val=\"2\"/>\
             <c:tx><c:v>Margin</c:v></c:tx><c:xVal>{}</c:xVal><c:yVal>{}</c:yVal></c:ser>\
             <c:axId val=\"3\"/><c:axId val=\"4\"/></c:scatterChart>",
            pts([1.0, 4.0]),
            pts([0.1, 0.3])
        );
        format!("{}{scatter}{}", &p[..from], &p[to..])
            .replace(
                "<c:catAx><c:axId val=\"3\"/>",
                "<c:valAx><c:axId val=\"3\"/>",
            )
            .replace(
                "<c:crosses val=\"autoZero\"/></c:catAx></c:plotArea>",
                "</c:valAx></c:plotArea>",
            )
    };
    let d = combo(points);
    let line = stroked(&d, THIRD);
    assert_eq!(line.len(), 2, "{:?}", texts(&d));
    close(line[0].x, middle(text_at(&d, "Q1")).0, 0.6, "x = 1");
    close(line[1].x, middle(text_at(&d, "Q4")).0, 0.6, "x = 4");
}

#[test]
fn labels_that_change_sides_take_their_room_along() {
    let part = fx::chart_part_xml(None, &fx::bar_plot_xml("col", "clustered"), None);
    /* From right to left: the values are on the right, inside the chart. */
    let rtl = drawn(&part.replacen("val=\"minMax\"", "val=\"maxMin\"", 1));
    apart(&rtl);
    let bars = filled(&rtl, SALES);
    let five = text_at(&rtl, "5");
    assert!(five[0] > bars[0][2] + 9.0, "beside the plot");
    assert!(five[2] <= 340.16 - 6.5, "{five:?}");
    /* Values from the top down: the names are above, below the edge. */
    let at = part.find("<c:valAx>").unwrap();
    let down = part[..at].to_string() + &part[at..].replacen("minMax", "maxMin", 1);
    let d = drawn(&down);
    apart(&d);
    let (q1, bars) = (text_at(&d, "Q1"), filled(&d, SALES));
    assert!(q1[3] < bars[0][1] && q1[1] > 0.0, "{q1:?} {bars:?}");
    /* Names above although the axis is below. */
    let high = part.replacen("val=\"nextTo\"", "val=\"high\"", 1);
    let d = drawn(&high);
    apart(&d);
    assert!(text_at(&d, "Q1")[3] < filled(&d, SALES)[0][1]);
}

#[test]
fn columns_stand_where_the_axes_cross() {
    let part = fx::chart_part_xml(None, &fx::bar_plot_xml("col", "clustered"), None);
    /* The category axis crosses at 3: what is less hangs from it. */
    let at_3 = part.replacen(
        "<c:crosses val=\"autoZero\"/></c:catAx>",
        "<c:crossesAt val=\"3\"/></c:catAx>",
        1,
    );
    let d = drawn(&at_3);
    let three = middle(text_at(&d, "3")).1;
    let bars = filled(&d, SALES);
    close(bars[0][3], three, 0.6, "4.3 stands on 3");
    close(bars[1][1], three, 0.6, "2.5 hangs from it");
    /* The value axis crosses in front of the third category. */
    let third = part.replacen(
        "<c:crosses val=\"autoZero\"/></c:valAx>",
        "<c:crossesAt val=\"3\"/></c:valAx>",
        1,
    );
    let d = drawn(&third);
    let (five, bars) = (text_at(&d, "5"), filled(&d, SALES));
    assert!(
        five[2] < bars[2][0] && five[0] > bars[1][0],
        "{five:?} {bars:?}"
    );
}
