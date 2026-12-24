//! `CT_TblPr` / `CT_TrPr` / `CT_TcPr` (table, row, cell properties) —
//! shared schema knowledge for the table part parser and the writer.
//!
//! Issue #84 — the read side is still `parts::table`; this module only
//! publishes which children the model expresses (everything else is
//! captured verbatim into the owning grab bag) and where each child sits
//! in the schema sequence (so the writer can interleave bag fragments with
//! the modeled children in a schema-valid order).

use crate::schema::ct_rpr::{attr_val, schema_rank};
use crate::schema::measure::{SIGNED_TWIPS, TWIPS, attr_measure_twips};
use quick_xml::events::BytesStart;

/// `true` for the `<w:tblPr>` children `parts::table` consumes.
pub fn tbl_pr_child_is_modeled(name: &[u8]) -> bool {
    matches!(
        name,
        b"w:tblStyle"
            | b"w:bidiVisual"
            | b"w:tblW"
            | b"w:jc"
            | b"w:tblCellSpacing"
            | b"w:tblInd"
            | b"w:tblBorders"
            | b"w:tblLayout"
            | b"w:tblCellMar"
    )
}

/// Rank in the `CT_TblPrBase` sequence (ECMA-376 §17.4.60) + the
/// `CT_TblPr` `tblPrChange` tail.
pub fn tbl_pr_child_rank(name: &[u8]) -> u16 {
    const ORDER: &[&[u8]] = &[
        b"w:tblStyle",
        b"w:tblpPr",
        b"w:tblOverlap",
        b"w:bidiVisual",
        b"w:tblStyleRowBandSize",
        b"w:tblStyleColBandSize",
        b"w:tblW",
        b"w:jc",
        b"w:tblCellSpacing",
        b"w:tblInd",
        b"w:tblBorders",
        b"w:shd",
        b"w:tblLayout",
        b"w:tblCellMar",
        b"w:tblLook",
        b"w:tblCaption",
        b"w:tblDescription",
    ];
    schema_rank(ORDER, name, b"w:tblPrChange")
}

/// `true` for the `<w:trPr>` children `parts::table` consumes. Issue
/// #365 — the tracked row insertion / deletion (`<w:ins/>` / `<w:del/>`)
/// is modeled as `RowProperties::revisions`.
pub fn tr_pr_child_is_modeled(name: &[u8]) -> bool {
    matches!(
        name,
        b"w:trHeight"
            | b"w:cantSplit"
            | b"w:tblHeader"
            | b"w:gridBefore"
            | b"w:gridAfter"
            | b"w:wBefore"
            | b"w:wAfter"
            | b"w:tblCellSpacing"
            | b"w:ins"
            | b"w:del"
    )
}

/// Rank in the `EG_TrPrBase` listing (ECMA-376 §17.4.82; an unbounded
/// choice, so any order validates — the listed order is what Word
/// writes) + the `CT_TrPr` tail (`ins`, `del`, `trPrChange`).
pub fn tr_pr_child_rank(name: &[u8]) -> u16 {
    const ORDER: &[&[u8]] = &[
        b"w:cnfStyle",
        b"w:divId",
        b"w:gridBefore",
        b"w:gridAfter",
        b"w:wBefore",
        b"w:wAfter",
        b"w:cantSplit",
        b"w:trHeight",
        b"w:tblHeader",
        b"w:tblCellSpacing",
        b"w:jc",
        b"w:hidden",
        b"w:ins",
        b"w:del",
    ];
    schema_rank(ORDER, name, b"w:trPrChange")
}

/// `true` for the `<w:tcPr>` children `parts::table` consumes.
pub fn tc_pr_child_is_modeled(name: &[u8]) -> bool {
    matches!(
        name,
        b"w:tcW"
            | b"w:gridSpan"
            | b"w:vMerge"
            | b"w:tcBorders"
            | b"w:shd"
            | b"w:tcMar"
            | b"w:vAlign"
            | b"w:noWrap"
            | b"w:textDirection"
            | b"w:tcFitText"
    )
}

/// Rank in the `CT_TcPrBase` sequence (ECMA-376 §17.4.71) + the
/// `CT_TcPr` tail (`cellIns`, `cellDel`, `cellMerge`, `tcPrChange`).
pub fn tc_pr_child_rank(name: &[u8]) -> u16 {
    const ORDER: &[&[u8]] = &[
        b"w:cnfStyle",
        b"w:tcW",
        b"w:gridSpan",
        b"w:hMerge",
        b"w:vMerge",
        b"w:tcBorders",
        b"w:shd",
        b"w:noWrap",
        b"w:tcMar",
        b"w:textDirection",
        b"w:tcFitText",
        b"w:vAlign",
        b"w:hideMark",
        b"w:headers",
        b"w:cellIns",
        b"w:cellDel",
        b"w:cellMerge",
    ];
    schema_rank(ORDER, name, b"w:tcPrChange")
}

/// Issue #356 — `<w:tblLook>` (§17.4.56) in either spelling: the legacy
/// `w:val` hex mask (`04A0`), then the ISO 29500 attributes
/// (`w:firstRow="1"` …), an attribute winning over the mask. A mask that
/// is no hex number reads as no mask.
pub fn parse_tbl_look(e: &BytesStart) -> engine::TableLook {
    let mut look = attr_val(e, b"w:val")
        .and_then(|v| u16::from_str_radix(v.trim(), 16).ok())
        .map(engine::TableLook::from_bits)
        .unwrap_or_default();
    for (attr, slot) in [
        (&b"w:firstRow"[..], &mut look.first_row),
        (b"w:lastRow", &mut look.last_row),
        (b"w:firstColumn", &mut look.first_column),
        (b"w:lastColumn", &mut look.last_column),
        (b"w:noHBand", &mut look.no_h_band),
        (b"w:noVBand", &mut look.no_v_band),
    ] {
        if let Some(on) = attr_val(e, attr).and_then(|v| st_on_off(&v)) {
            *slot = on;
        }
    }
    look
}

/// `ST_OnOff` (`1` / `true` / `on`, `0` / `false` / `off`); `None` for
/// anything else.
fn st_on_off(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" => Some(true),
        "0" | "false" | "off" => Some(false),
        _ => None,
    }
}

/// Issue #356 — `<w:tblStyleRowBandSize>` / `<w:tblStyleColBandSize>`
/// `w:val` (`ST_DecimalNumber`); a negative or unparsable value reads as
/// none.
pub fn parse_band_size(e: &BytesStart) -> Option<u32> {
    attr_val(e, b"w:val").and_then(|v| v.trim().parse::<u32>().ok())
}

/// Issue #356 — the read-only typed views of `<w:tblPr>` children that
/// ride the table's grab bag (the writer never spells them from the
/// model): `<w:tblLook>` and the band sizes.
pub fn read_tbl_pr_view(name: &[u8], e: &BytesStart, props: &mut engine::TableProperties) {
    match name {
        b"w:tblLook" => props.look = Some(parse_tbl_look(e)),
        b"w:tblStyleRowBandSize" => props.row_band_size = parse_band_size(e),
        b"w:tblStyleColBandSize" => props.col_band_size = parse_band_size(e),
        b"w:tblpPr" => props.position = parse_position(e),
        b"w:tblOverlap" => {
            if let Some(position) = &mut props.position {
                position.apart = attr_val(e, b"w:val").is_some_and(|v| v.trim() == "never");
            }
        }
        _ => {}
    }
}

/// Issue #624 — give `props` the `children` of a `<w:tblPr>` which the model
/// keeps as they are, with what it reads of them.
pub fn keep_tbl_pr_children(props: &mut engine::TableProperties, children: Vec<String>) {
    for xml in children {
        if let Ok(quick_xml::events::Event::Empty(e)) =
            quick_xml::Reader::from_str(&xml).read_event()
        {
            read_tbl_pr_view(e.name().as_ref(), &e, props);
        }
        engine::GrabBag::push_into(&mut props.grab_bag, xml.into_bytes());
    }
}

/// Issue #185 — `<w:tblpPr>` (§17.4.57). `w:tblpYSpec="inline"` is a table in
/// the flow: `None`. An alignment down the page counts from the page or its
/// margin alone, from the text only the distance does.
fn parse_position(e: &BytesStart) -> Option<engine::TablePosition> {
    use engine::{FloatAlign, TableAnchor, TableOffset, TablePosition, TextDistance};
    let said = |name: &[u8]| attr_val(e, name).map(|v| v.trim().to_owned());
    let anchor = |name: &[u8]| match said(name)?.as_str() {
        "text" => Some(TableAnchor::Text),
        "margin" => Some(TableAnchor::Margin),
        "page" => Some(TableAnchor::Page),
        _ => None,
    };
    let distance = |name: &[u8]| attr_measure_twips(e, name, TWIPS).unwrap_or(0) as u32;
    let default = TablePosition::default();
    let v_anchor = anchor(b"w:vertAnchor").unwrap_or(default.v_anchor);
    let across = match said(b"w:tblpXSpec").as_deref() {
        Some("left") => Some(FloatAlign::Left),
        Some("center") => Some(FloatAlign::Center),
        Some("right") => Some(FloatAlign::Right),
        Some("inside") => Some(FloatAlign::Inside),
        Some("outside") => Some(FloatAlign::Outside),
        _ => None,
    };
    let down = match said(b"w:tblpYSpec").as_deref() {
        Some("inline") => return None,
        _ if v_anchor == TableAnchor::Text => None,
        Some("top") => Some(FloatAlign::Top),
        Some("center") => Some(FloatAlign::Center),
        Some("bottom") => Some(FloatAlign::Bottom),
        Some("inside") => Some(FloatAlign::Inside),
        Some("outside") => Some(FloatAlign::Outside),
        _ => None,
    };
    let offset = |keyword: Option<FloatAlign>, name: &[u8]| match keyword {
        Some(align) => TableOffset::Align(align),
        None => TableOffset::Twips(attr_measure_twips(e, name, SIGNED_TWIPS).unwrap_or(0)),
    };
    Some(TablePosition {
        h_anchor: anchor(b"w:horzAnchor").unwrap_or(default.h_anchor),
        h: offset(across, b"w:tblpX"),
        v_anchor,
        v: offset(down, b"w:tblpY"),
        from_text: TextDistance {
            left: distance(b"w:leftFromText"),
            right: distance(b"w:rightFromText"),
            top: distance(b"w:topFromText"),
            bottom: distance(b"w:bottomFromText"),
        },
        apart: false,
    })
}

/// Dispatch by container: `(is_modeled, rank)` for a child of `parent`
/// (`w:tblPr` / `w:trPr` / `w:tcPr`), `None` for any other parent.
pub fn child_is_modeled(parent: &[u8], name: &[u8]) -> Option<bool> {
    match parent {
        b"w:tblPr" => Some(tbl_pr_child_is_modeled(name)),
        b"w:trPr" => Some(tr_pr_child_is_modeled(name)),
        b"w:tcPr" => Some(tc_pr_child_is_modeled(name)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_follow_schema_sequences() {
        assert!(tbl_pr_child_rank(b"w:bidiVisual") < tbl_pr_child_rank(b"w:tblW"));
        assert!(tbl_pr_child_rank(b"w:tblW") < tbl_pr_child_rank(b"w:jc"));
        assert!(tbl_pr_child_rank(b"w:jc") < tbl_pr_child_rank(b"w:tblInd"));
        assert!(tbl_pr_child_rank(b"w:tblBorders") < tbl_pr_child_rank(b"w:tblLayout"));
        assert!(tbl_pr_child_rank(b"w:tblCellMar") < tbl_pr_child_rank(b"w:tblLook"));
        assert!(tr_pr_child_rank(b"w:cnfStyle") < tr_pr_child_rank(b"w:cantSplit"));
        assert!(tr_pr_child_rank(b"w:cantSplit") < tr_pr_child_rank(b"w:trHeight"));
        assert!(tr_pr_child_rank(b"w:tblHeader") < tr_pr_child_rank(b"w:jc"));
        assert!(tc_pr_child_rank(b"w:shd") < tc_pr_child_rank(b"w:noWrap"));
        assert!(tc_pr_child_rank(b"w:tcMar") < tc_pr_child_rank(b"w:vAlign"));
        assert!(tc_pr_child_rank(b"w:vAlign") < tc_pr_child_rank(b"w:hideMark"));
    }

    #[test]
    fn unknown_ranks_before_change_record() {
        assert!(tbl_pr_child_rank(b"w14:custom") > tbl_pr_child_rank(b"w:tblDescription"));
        assert!(tbl_pr_child_rank(b"w14:custom") < tbl_pr_child_rank(b"w:tblPrChange"));
        assert_eq!(tc_pr_child_rank(b"w:tcPrChange"), u16::MAX);
    }

    #[test]
    fn modeled_predicates_match_the_writer_surface() {
        assert!(tbl_pr_child_is_modeled(b"w:tblW"));
        assert!(!tbl_pr_child_is_modeled(b"w:tblLook"));
        /* Issue #79 — modeled (`TableProperties::bidi_visual`), no longer bagged. */
        assert!(tbl_pr_child_is_modeled(b"w:bidiVisual"));
        assert!(tr_pr_child_is_modeled(b"w:trHeight"));
        assert!(tr_pr_child_is_modeled(b"w:gridBefore"));
        assert!(!tr_pr_child_is_modeled(b"w:jc"));
        assert!(tc_pr_child_is_modeled(b"w:tcMar"));
        assert!(tc_pr_child_is_modeled(b"w:noWrap"));
        assert!(!tc_pr_child_is_modeled(b"w:hideMark"));
        assert_eq!(child_is_modeled(b"w:tblGrid", b"w:gridCol"), None);
    }
}
