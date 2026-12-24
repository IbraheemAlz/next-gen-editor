//! `<w:tabs>` (CT_Tabs, ECMA-376 §17.3.1.38): the tab stops one level names
//! itself, for the paragraphs, the styles and the list levels alike.

use crate::error::{DocxWarning, warn};
use crate::schema::ct_rpr::attr_val;
use crate::schema::measure::{SIGNED_TWIPS, attr_measure_pt};
use engine::{MAX_TAB_STOPS, TabKind, TabLeader, TabStop};
use quick_xml::events::BytesStart;

/// Audit gap A.M3 — one `<w:tab w:val w:pos/>` child. `w:val` defaults to
/// `left`; `w:pos` is `ST_SignedTwipsMeasure`. `None` for a malformed entry
/// (missing or unusable pos), so it does not pollute the list with NaNs. Issue
/// #407 — through the measure reader: unit suffixes honoured, NaN / infinite
/// rejected and reported, clamped to ±22 in.
fn parse_tab_stop(e: &BytesStart) -> Option<TabStop> {
    let position_pt = attr_measure_pt(e, b"w:pos", SIGNED_TWIPS)?;
    let kind = match attr_val(e, b"w:val").as_deref().map(str::trim) {
        Some("center") => TabKind::Center,
        Some("right") | Some("end") => TabKind::Right,
        Some("decimal") => TabKind::Decimal,
        Some("clear") => TabKind::Clear,
        Some("bar") => TabKind::Bar,
        _ => TabKind::Left,
    };
    Some(TabStop {
        position_pt,
        kind,
        /* Issue #81 — `w:leader` (TOC dot leaders). */
        leader: attr_val(e, b"w:leader")
            .map(|v| TabLeader::from_ooxml(&v))
            .unwrap_or_default(),
    })
}

/// Reads one `<w:tabs>` after the other. Issue #503 — a list is held to Word's
/// 64 stops; how many a longer one lost is reported once, at its end.
#[derive(Debug, Default)]
pub(crate) struct TabsReader {
    dropped: u32,
}

impl TabsReader {
    /// A `<w:tab>` of the list `stops`.
    pub(crate) fn tab(&mut self, e: &BytesStart, stops: &mut Vec<TabStop>) {
        let Some(stop) = parse_tab_stop(e) else {
            return;
        };
        if stops.len() < MAX_TAB_STOPS {
            stops.push(stop);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    /// The list ended.
    pub(crate) fn end(&mut self) {
        let dropped = std::mem::take(&mut self.dropped);
        if dropped > 0 {
            warn(DocxWarning::MeasureClamped {
                attr: "w:tabs".to_string(),
                value: format!("{} tab stops", MAX_TAB_STOPS as u64 + u64::from(dropped)),
                twips: MAX_TAB_STOPS as i64,
            });
        }
    }
}
