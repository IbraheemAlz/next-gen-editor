//! Issue #503 (item 2) - the command-boundary range guard for the page /
//! paragraph point fields.
//!
//! The #407 finiteness guard only refuses `NaN` / infinity, so
//! `SetPageMargins` took a `1e33` pt margin, `SetParagraphIndent` an indent
//! of `f32::MAX`, `SetColumns` a gutter wider than the universe and
//! `SetTabStops` a stop at `-1e30`: finite, absurd, and a page with no text
//! area for the layout to survive. Since #503 the `.docx` reader CLAMPS into
//! Word's limits (a file is not the user's to re-type); this guard is the
//! command path's twin, run by `Engine::apply_command` right after the
//! font-size guard and before any gate or handler:
//!
//! | command | field | accepted |
//! | --- | --- | --- |
//! | `SetPageMargins` | `top_pt` / `right_pt` / `bottom_pt` / `left_pt` | `0 ..= 1584` |
//! | `SetPageSetup` | `margins.{top_pt, right_pt, bottom_pt, left_pt}` | `0 ..= 1584` (issue #874) |
//! | `SetPageSetup` | `paper.{width_pt, height_pt}` | `7.2 ..= 1584`, Word's 0.1 to 22 in |
//! | `SetColumns` | `count` | `1 ..= 45`, Word's column limit (issue #729) |
//! | `SetColumns` | `gutter_pt` / `cols[i].space_pt` | `0 ..= 1584` |
//! | `SetColumns` | `cols[i].width_pt` | above 0, at most 1584 (issue #705) |
//! | `SetColumns` | `cols` (the list length) | at most 45 |
//! | `SetParagraphIndent` | `start_pt` / `end_pt` / `first_line_pt` | `-1584 ..= 1584` |
//! | `SetLineSpacing` | `multiplier` | `<= 0` (clear) or `0.06 ..= 132` |
//! | `SetParagraphSpacing` | `before_pt`, `after_pt` | `0 ..= 1584` |
//! | `SetParagraphProperties` | `patch.set.{start_pt, end_pt, left_pt, right_pt, first_line_pt}` | `-1584 ..= 1584` (issue #1214) |
//! | `SetParagraphProperties` | `patch.set.{before_pt, after_pt}` | `0 ..= 1584` |
//! | `SetParagraphProperties` | `patch.set.line` | `0.06 ..= 132` lines, `0.7 ..= 1584` points |
//! | `SetParagraphProperties` | `patch.set.outline_level` | `0 ..= 9` |
//! | `SetTabStops` | `stops[i].position_pt` | `-1584 ..= 1584` |
//! | `SetTabStops` | `stops` (the list length) | at most 64 (issue #503 residue) |
//! | `SetLineNumbering` | `numbering.{count_by, start_at, distance_pt}` | `1 ..= 100`, `1 ..= 32767`, `0 ..= 1584` (issue #865) |
//! | `SetListNumbering` | `mode.value` of `StartAt` | `0 ..= 32767` (issue #1222) |
//! | `SetDropCap` | `drop_cap.{lines, distance_pt}` of a drop cap | `1 ..= 10`, `0 ..= 1584` (issue #865) |
//! | `SetTableProperties` | `patch.indent_pt` | `-1584 ..= 1584` |
//! | `SetTableProperties` | `patch.width`, `patch.columns.width`, `patch.rows.height` in points | `0 ..= 1584` |
//! | `SetTableProperties` | the same widths in percent | `0 ..= 600` |
//! | `SetTableProperties` | `patch.cell_margins`, `patch.cells.margins` (issue #919) | `0 ..= 1584` each |
//! | `ModifyStyle` | `properties.paragraph` | as `SetParagraphProperties.patch` (issue #1348) |
//! | `ModifyStyle` | `properties.tab_stops` | as `SetTabStops.stops` (issue #1375) |
//! | `ModifyStyle` | `properties.para_props.{indent_start_pt, indent_end_pt, first_line_pt, line_spacing_multiplier, space_before_pt, space_after_pt}` | as the direct commands |
//!
//! (1584 pt = 22 in, Word's largest margin / indent / spacing / tab
//! position; see `engine::point_bounds`.) What a single field cannot show -
//! the margins of ONE axis together leaving at least 0.1 in of text area on
//! the section's actual page - is checked by `Engine::do_set_page_setup`
//! (it knows the section), with the same `OutOfRange` kind.
//!
//! A value outside is refused with `Event::Error { kind: OutOfRange }`
//! naming the command, the field and the value; nothing is applied (the
//! #341 "error => no mutation" invariant).
//!
//! A NEW command field that carries a page / paragraph measure in points
//! must be added to [`first_refused`].

use bridge::{
    BridgeParaPropertiesPatch, CellMarginSides, CellMarginsPatch, Command, ErrorKind, Event,
    LineDistance, ParagraphValues, TableRowHeight, TableWidth,
};
use engine::{
    MAX_COLUMNS, MAX_LINE_SPACING_MULTIPLE, MAX_POINT_FIELD_PT, MAX_TAB_STOPS, MIN_LINE_HEIGHT_PT,
    MIN_LINE_SPACING_MULTIPLE, MIN_PAGE_SIDE_PT, column_count_in_bound, column_gutter_in_bound,
    column_width_in_bound, indent_in_bound, line_height_in_bound, line_spacing_multiple_in_bound,
    margin_in_bound, page_side_in_bound, paragraph_spacing_in_bound, tab_position_in_bound,
};

/// A refused field: its name, value and the range it should have held.
struct Refused {
    field: String,
    value: f32,
    range: String,
}

fn margin(field: &str, value: f32) -> Option<Refused> {
    (!margin_in_bound(value)).then(|| Refused {
        field: field.to_string(),
        value,
        range: format!("0..={MAX_POINT_FIELD_PT}, Word's margin limits"),
    })
}

fn page_side(field: &str, value: f32) -> Option<Refused> {
    (!page_side_in_bound(value)).then(|| Refused {
        field: field.to_string(),
        value,
        range: format!("{MIN_PAGE_SIDE_PT}..={MAX_POINT_FIELD_PT}, Word's page size limits"),
    })
}

fn gutter(field: &str, value: f32) -> Option<Refused> {
    (!column_gutter_in_bound(value)).then(|| Refused {
        field: field.to_string(),
        value,
        range: format!("0..={MAX_POINT_FIELD_PT}, Word's spacing limits"),
    })
}

/// Issue #729 — Word's column limit, for the count and for the list of
/// explicit columns alike.
fn column_count(field: &str, count: usize) -> Option<Refused> {
    (!column_count_in_bound(count)).then(|| Refused {
        field: field.to_string(),
        value: count as f32,
        range: format!("1..={MAX_COLUMNS} columns, Word's limit"),
    })
}

fn column_width(field: &str, value: f32) -> Option<Refused> {
    (!column_width_in_bound(value)).then(|| Refused {
        field: field.to_string(),
        value,
        range: format!("above 0, at most {MAX_POINT_FIELD_PT}, Word's column width limits"),
    })
}

/// Issue #705 — every column of an explicit list: its width and the space
/// after it. An empty list is "no list" (`count` equal columns).
fn columns(cols: &[bridge::BridgeColumn]) -> Option<Refused> {
    if cols.is_empty() {
        return None;
    }
    column_count("cols (column count)", cols.len()).or_else(|| {
        cols.iter().enumerate().find_map(|(i, c)| {
            column_width(&format!("cols[{i}].width_pt"), c.width_pt)
                .or_else(|| gutter(&format!("cols[{i}].space_pt"), c.space_pt))
        })
    })
}

fn indent(field: &str, value: f32) -> Option<Refused> {
    (!indent_in_bound(value)).then(|| Refused {
        field: field.to_string(),
        value,
        range: format!(
            "-{MAX_POINT_FIELD_PT}..={MAX_POINT_FIELD_PT}, Word's indent limits (22 in)"
        ),
    })
}

fn tab(field: &str, value: f32) -> Option<Refused> {
    (!tab_position_in_bound(value)).then(|| Refused {
        field: field.to_string(),
        value,
        range: format!(
            "-{MAX_POINT_FIELD_PT}..={MAX_POINT_FIELD_PT}, Word's tab position limits (22 in)"
        ),
    })
}

/// Issue #503 (residue): Word holds at most 64 tab stops per paragraph.
fn tab_list(field: &str, stops: &[bridge::BridgeTabStop]) -> Option<Refused> {
    if stops.len() > MAX_TAB_STOPS {
        return Some(Refused {
            field: format!("{field} (tab stop count)"),
            value: stops.len() as f32,
            range: format!("at most {MAX_TAB_STOPS} tab stops per paragraph, Word's limit"),
        });
    }
    let mut all = stops.iter().enumerate();
    all.find_map(|(i, s)| tab(&format!("{field}[{i}].position_pt"), s.position_pt))
}

fn multiple(field: &str, value: f32) -> Option<Refused> {
    (!line_spacing_multiple_in_bound(value)).then(|| Refused {
        field: field.to_string(),
        value,
        range: format!(
            "<= 0 clears, else {MIN_LINE_SPACING_MULTIPLE}..={MAX_LINE_SPACING_MULTIPLE}, \
             Word's Multiple line-spacing limits"
        ),
    })
}

/// Issue #865 — Word's limits for the "Drop Cap" dialog; no drop cap has no
/// size.
fn drop_cap(cap: &bridge::BridgeDropCap) -> Option<Refused> {
    if cap.kind == bridge::DropCapKind::None {
        return None;
    }
    (!(1..=10).contains(&cap.lines))
        .then(|| Refused {
            field: "drop_cap.lines".to_owned(),
            value: cap.lines as f32,
            range: "1..=10, Word's drop cap limits".to_owned(),
        })
        .or_else(|| gutter("drop_cap.distance_pt", cap.distance_pt))
}

/// Issue #865 — Word's limits for the "Line Numbers" dialog.
fn line_numbering(n: &bridge::LineNumberingPatch) -> Option<Refused> {
    let count = |field: &str, value: Option<u32>, max: u32| {
        value.filter(|v| !(1..=max).contains(v)).map(|v| Refused {
            field: format!("numbering.{field}"),
            value: v as f32,
            range: format!("1..={max}, Word's line numbering limits"),
        })
    };
    count("count_by", n.count_by, engine::LineNumbering::MAX_COUNT_BY)
        .or_else(|| count("start_at", n.start_at, engine::LineNumbering::MAX_START_AT))
        .or_else(|| {
            n.distance_pt
                .and_then(|d| gutter("numbering.distance_pt", d))
        })
}

/// Issue #1222 — the first number of a list, as in Word's box for it.
const MAX_LIST_START: u32 = 32_767;

fn list_numbering(mode: bridge::ListNumbering) -> Option<Refused> {
    let bridge::ListNumbering::StartAt { value } = mode else {
        return None;
    };
    (value > MAX_LIST_START).then(|| Refused {
        field: "mode.value".to_owned(),
        value: value as f32,
        range: format!("0..={MAX_LIST_START}, Word's limits for the number of an item"),
    })
}

/// Issue #815 — a paragraph's space before / after.
fn paragraph_gap(field: &str, value: Option<f32>) -> Option<Refused> {
    let value = value.filter(|v| !paragraph_spacing_in_bound(*v))?;
    Some(Refused {
        field: field.to_string(),
        value,
        range: format!("0..={MAX_POINT_FIELD_PT}, Word's paragraph spacing limits (22 in)"),
    })
}

/// Issue #1214 — the boxes of the Paragraph dialog.
fn paragraph_values(set: &ParagraphValues) -> Option<Refused> {
    [
        ("start_pt", set.start_pt),
        ("end_pt", set.end_pt),
        ("left_pt", set.left_pt),
        ("right_pt", set.right_pt),
        ("first_line_pt", set.first_line_pt),
    ]
    .into_iter()
    .find_map(|(side, pt)| indent(&format!("patch.set.{side}"), pt?))
    .or_else(|| paragraph_gap("patch.set.before_pt", set.before_pt))
    .or_else(|| paragraph_gap("patch.set.after_pt", set.after_pt))
    .or_else(|| line_distance("patch.set.line", set.line?))
    .or_else(|| {
        let level = set.outline_level.filter(|l| *l > engine::BODY_TEXT_LEVEL)?;
        Some(Refused {
            field: "patch.set.outline_level".to_owned(),
            value: f32::from(level),
            range: format!("0..={}, Word's outline levels", engine::BODY_TEXT_LEVEL),
        })
    })
}

fn line_distance(field: &str, line: LineDistance) -> Option<Refused> {
    let pt = match line {
        /* Nothing to clear here: that is the patch's `from_style`. */
        LineDistance::Multiple { lines } if lines <= 0.0 => {
            return Some(Refused {
                field: field.to_string(),
                value: lines,
                range: format!("{MIN_LINE_SPACING_MULTIPLE}..={MAX_LINE_SPACING_MULTIPLE} lines"),
            });
        }
        LineDistance::Multiple { lines } => return multiple(field, lines),
        LineDistance::AtLeast { pt } | LineDistance::Exactly { pt } => pt,
    };
    (!line_height_in_bound(pt)).then(|| Refused {
        field: field.to_string(),
        value: pt,
        range: format!("{MIN_LINE_HEIGHT_PT}..={MAX_POINT_FIELD_PT}, Word's line height limits"),
    })
}

fn para_patch(patch: &BridgeParaPropertiesPatch) -> Option<Refused> {
    let base = "properties.para_props";
    patch
        .indent_start_pt
        .and_then(|v| indent(&format!("{base}.indent_start_pt"), v))
        .or_else(|| {
            patch
                .indent_end_pt
                .and_then(|v| indent(&format!("{base}.indent_end_pt"), v))
        })
        .or_else(|| {
            patch
                .first_line_pt
                .and_then(|v| indent(&format!("{base}.first_line_pt"), v))
        })
        .or_else(|| {
            patch
                .line_spacing_multiplier
                .and_then(|v| multiple(&format!("{base}.line_spacing_multiplier"), v))
        })
        .or_else(|| paragraph_gap(&format!("{base}.space_before_pt"), patch.space_before_pt))
        .or_else(|| paragraph_gap(&format!("{base}.space_after_pt"), patch.space_after_pt))
}

/// Issue #864 — a table width, column width or row height.
fn measure(field: &str, value: f32) -> Option<Refused> {
    (!margin_in_bound(value)).then(|| Refused {
        field: field.to_string(),
        value,
        range: format!("0..={MAX_POINT_FIELD_PT}, Word's table measure limits (22 in)"),
    })
}

fn cell_margins(field: &str, m: &CellMarginSides) -> Option<Refused> {
    [
        ("top", m.top),
        ("start", m.start),
        ("bottom", m.bottom),
        ("end", m.end),
    ]
    .into_iter()
    .find_map(|(side, value)| measure(&format!("{field}.{side}"), value?))
}

/// Issue #864 — Word takes a table or column of up to 600 percent.
const MAX_TABLE_PERCENT: f32 = 600.0;

fn table_width(field: &str, width: TableWidth) -> Option<Refused> {
    match width {
        TableWidth::Auto => None,
        TableWidth::Points { points } => measure(field, points),
        TableWidth::Percent { percent } => {
            (!(0.0..=MAX_TABLE_PERCENT).contains(&percent)).then(|| Refused {
                field: field.to_string(),
                value: percent,
                range: format!("0..={MAX_TABLE_PERCENT} percent"),
            })
        }
    }
}

fn first_refused(cmd: &Command) -> Option<Refused> {
    match cmd {
        Command::SetPageMargins {
            top_pt,
            right_pt,
            bottom_pt,
            left_pt,
            ..
        } => margin("top_pt", *top_pt)
            .or_else(|| margin("right_pt", *right_pt))
            .or_else(|| margin("bottom_pt", *bottom_pt))
            .or_else(|| margin("left_pt", *left_pt)),
        Command::SetPageSetup { margins, paper, .. } => {
            let m = margins.unwrap_or_default();
            [
                ("margins.top_pt", m.top_pt),
                ("margins.right_pt", m.right_pt),
                ("margins.bottom_pt", m.bottom_pt),
                ("margins.left_pt", m.left_pt),
            ]
            .into_iter()
            .find_map(|(field, value)| margin(field, value?))
            .or_else(|| {
                let p = paper.as_ref()?;
                page_side("paper.width_pt", p.width_pt)
                    .or_else(|| page_side("paper.height_pt", p.height_pt))
            })
        }
        Command::SetColumns {
            count,
            gutter_pt,
            cols,
            ..
        } => column_count("count", usize::from(*count))
            .or_else(|| gutter("gutter_pt", *gutter_pt))
            .or_else(|| columns(cols)),
        Command::SetParagraphIndent {
            start_pt,
            end_pt,
            first_line_pt,
            ..
        } => [
            ("start_pt", *start_pt),
            ("end_pt", *end_pt),
            ("first_line_pt", *first_line_pt),
        ]
        .into_iter()
        .find_map(|(side, pt)| indent(side, pt?)),
        Command::SetListNumbering { mode, .. } => list_numbering(*mode),
        Command::SetLineSpacing { multiplier, .. } => multiple("multiplier", *multiplier),
        Command::SetParagraphSpacing {
            before_pt,
            after_pt,
            ..
        } => {
            paragraph_gap("before_pt", *before_pt).or_else(|| paragraph_gap("after_pt", *after_pt))
        }
        Command::SetParagraphProperties { patch, .. } => paragraph_values(&patch.set),
        Command::SetTabStops { stops, .. } => tab_list("stops", stops),
        Command::ModifyStyle { properties, .. } => {
            let settings = || paragraph_values(&properties.paragraph.as_ref()?.set);
            let stops = || tab_list("properties.tab_stops", properties.tab_stops.as_ref()?);
            (properties.para_props.as_ref().and_then(para_patch))
                .or_else(settings)
                .or_else(stops)
        }
        Command::SetLineNumbering { numbering, .. } => numbering.as_ref().and_then(line_numbering),
        Command::SetDropCap { drop_cap: cap, .. } => drop_cap(cap),
        Command::SetTableProperties { patch, .. } => patch
            .indent_pt
            .and_then(|v| indent("patch.indent_pt", v))
            .or_else(|| patch.width.and_then(|w| table_width("patch.width", w)))
            .or_else(|| {
                let width = patch.columns.as_ref()?.width?;
                table_width("patch.columns.width", width)
            })
            .or_else(|| match patch.rows.as_ref()?.height? {
                TableRowHeight::Auto => None,
                TableRowHeight::AtLeast { points } | TableRowHeight::Exactly { points } => {
                    measure("patch.rows.height", points)
                }
            })
            .or_else(|| cell_margins("patch.cell_margins", patch.cell_margins.as_ref()?))
            .or_else(|| match patch.cells.as_ref()?.margins.as_ref()? {
                CellMarginsPatch::Table => None,
                CellMarginsPatch::Own { margins } => cell_margins("patch.cells.margins", margins),
            }),
        _ => None,
    }
}

/// `Ok` when every page / paragraph point field `cmd` carries is inside
/// Word's bound; otherwise the typed `OutOfRange` reply (the dispatcher
/// stamps the wire name on it).
pub(crate) fn check_command(cmd: &Command) -> Result<(), Box<Event>> {
    match first_refused(cmd) {
        None => Ok(()),
        Some(r) => Err(Box::new(Event::error_kind(
            ErrorKind::OutOfRange,
            format!(
                "{}: {} {} is out of range ({})",
                cmd.kind().name(),
                r.field,
                r.value,
                r.range
            ),
        ))),
    }
}
