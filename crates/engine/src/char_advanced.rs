//! Issue #855 — the character formatting of the "Advanced" page of Word's
//! Font dialog: `<w:spacing>`, `<w:w>` and `<w:position>`.
//!
//! What each does (checked against what Word prints, Word for the web's
//! reading view, 2026-12-24):
//!
//! - **spacing** adds its amount after EVERY character of the run, the last
//!   one included. Arabic letters keep the joined shapes the shaper gave
//!   them and are pulled apart with real gaps (or overlap when condensed):
//!   the amount goes in after shaping, once per cluster;
//! - **scale** stretches the glyphs and their advances horizontally; heights
//!   do not change;
//! - **position** raises (or lowers) the run and its line grows by it.

use serde::{Deserialize, Serialize};

/// The furthest a run's characters can be moved apart, together, up or down
/// (Word's dialog: 1584 pt).
pub const MAX_CHAR_OFFSET_PT: f32 = 1584.0;

/// The widest character scale (`ST_TextScale`: 1..=600 percent).
pub const MAX_CHAR_SCALE_PCT: u16 = 600;

/// The character scale a file's `pct` percent stands for. Out of Word's range
/// it says nothing: 0, 601 and 1000 show the letters at their own width
/// (measured in Word for the web, issue #1039).
pub fn said_char_scale(pct: f64) -> Option<u16> {
    let pct = pct.round();
    let says = (1.0..=f64::from(MAX_CHAR_SCALE_PCT)).contains(&pct);
    says.then_some(pct as u16)
}

/// See the module docs. Every field folds like [`crate::SpanStyle::bold`]:
/// `None` leaves it to the level below, a set value replaces it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct CharAdvanced {
    /// `<w:spacing w:val>` — twentieths of a point; negative condenses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing_twips: Option<i32>,
    /// `<w:w w:val>` — percent of the glyphs' own width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale_pct: Option<u16>,
    /// `<w:position w:val>` — half-points; negative lowers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_half_pt: Option<i32>,
}

impl CharAdvanced {
    /// Nothing set (what serde skips, so older snapshots stay as they are).
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    /// `patch` laid over this level.
    pub fn merged_with(self, patch: Self) -> Self {
        Self {
            spacing_twips: patch.spacing_twips.or(self.spacing_twips),
            scale_pct: patch.scale_pct.or(self.scale_pct),
            position_half_pt: patch.position_half_pt.or(self.position_half_pt),
        }
    }

    /// What these values set beyond a style that gives `given`: a value the
    /// style gives too is not the run's own.
    pub(crate) fn beyond(self, given: Self) -> Self {
        fn own<T: PartialEq>(value: Option<T>, given: Option<T>) -> Option<T> {
            if value == given { None } else { value }
        }
        Self {
            spacing_twips: own(self.spacing_twips, given.spacing_twips),
            scale_pct: own(self.scale_pct, given.scale_pct),
            position_half_pt: own(self.position_half_pt, given.position_half_pt),
        }
    }

    /// Each value inside what Word accepts.
    pub fn clamped(self) -> Self {
        let max = MAX_CHAR_OFFSET_PT as i32;
        Self {
            spacing_twips: self.spacing_twips.map(|v| v.clamp(-max * 20, max * 20)),
            scale_pct: self.scale_pct.map(|v| v.clamp(1, MAX_CHAR_SCALE_PCT)),
            position_half_pt: self.position_half_pt.map(|v| v.clamp(-max * 2, max * 2)),
        }
    }

    /// The extra advance of every character, in points.
    pub fn spacing_pt(&self) -> f32 {
        self.clamped().spacing_twips.unwrap_or(0) as f32 / 20.0
    }

    /// The horizontal scale of the glyphs, 1 for their own width.
    pub fn scale(&self) -> f32 {
        f32::from(self.clamped().scale_pct.unwrap_or(100)) / 100.0
    }

    /// How far above the baseline the run stands, in points.
    pub fn raise_pt(&self) -> f32 {
        self.clamped().position_half_pt.unwrap_or(0) as f32 / 2.0
    }
}
