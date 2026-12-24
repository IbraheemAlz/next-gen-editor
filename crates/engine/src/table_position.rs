//! Issue #185 — a table beside which the text of its page runs: what
//! `<w:tblpPr>` and `<w:tblOverlap>` say about its place (ECMA-376 §17.4.57,
//! §17.4.56).

use crate::table_change::{TrackedProps, cut_child};
use crate::{FloatAlign, Table, TableProperties};
use serde::{Deserialize, Serialize};

/// The children of `<w:tblPr>` that say it.
const CHILDREN: [&str; 2] = ["w:tblpPr", "w:tblOverlap"];

/// What a distance is counted from (`w:horzAnchor` / `w:vertAnchor`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableAnchor {
    /// The column, or the top of the paragraph behind the table.
    Text,
    Margin,
    Page,
}

/// Where it stands along one axis.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableOffset {
    /// So far from the anchor's edge (`w:tblpX` / `w:tblpY`).
    Twips(i32),
    /// `w:tblpXSpec` / `w:tblpYSpec`, which win over the distance.
    Align(FloatAlign),
}

/// The space text keeps (`w:leftFromText` …), in twips.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct TextDistance {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
}

/// Issue #185 — `<w:tblpPr>`: the table takes no place in the flow of the
/// text. It belongs to the paragraph behind it, stands on that paragraph's
/// page, and the text runs round it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct TablePosition {
    pub h_anchor: TableAnchor,
    pub h: TableOffset,
    pub v_anchor: TableAnchor,
    pub v: TableOffset,
    pub from_text: TextDistance,
    /// `<w:tblOverlap w:val="never"/>`: it does not lie over another such
    /// table.
    pub apart: bool,
}

/// What an element without attributes says. The anchors are those of [MS-DOC]
/// 2.9.190 (`PositionCodeOperand`, both codes 0: the column and the top
/// margin); not measured in Word.
impl Default for TablePosition {
    fn default() -> Self {
        Self {
            h_anchor: TableAnchor::Text,
            h: TableOffset::Twips(0),
            v_anchor: TableAnchor::Margin,
            v: TableOffset::Twips(0),
            from_text: TextDistance::default(),
            apart: false,
        }
    }
}

impl Table {
    /// Issue #1391 — this table in the flow of the text, the rest of its look
    /// as it is: two parts of one table with one place would lie one over the
    /// other. What a tracked change says it was before had no place either, so
    /// a rejection does not bring it back.
    pub(crate) fn into_flow(mut self) -> Self {
        let source = self.source_markup.as_deref_mut();
        let source = source.and_then(|m| m.tbl_pr.as_mut());
        /* The bytes of the file stay the rest of what they were. */
        let source = source.filter(|el| el.model == self.props);
        let recorded = self.props.change.as_deref_mut();
        let recorded = recorded.is_some_and(|c| c.before.leave_place());
        if recorded {
            self.props.take_record_xml();
        }
        let placed = self.props.leave_place();
        if let Some(el) = source.filter(|_| placed && !recorded) {
            for name in CHILDREN {
                cut_child(&mut el.xml, name);
            }
            el.model = self.props.clone();
        }
        self
    }
}

impl TableProperties {
    /// Whether they had a place to leave.
    fn leave_place(&mut self) -> bool {
        let is = |name: &[u8]| CHILDREN.iter().any(|c| c.as_bytes() == name);
        let said = self.leave_out(is).is_some();
        self.position.take().is_some() || said
    }
}

#[cfg(test)]
#[path = "table_position_tests.rs"]
mod tests;
