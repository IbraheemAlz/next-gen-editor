//! Issue #912 — which pairs of letters a run kerns and which of its letters
//! grow together, as the document says it.
//!
//! Word does neither by itself: it kerns a pair only in text whose `<w:kern>`
//! names a size the text reaches, and draws a ligature that no script needs
//! (the `ti` of Calibri) only where `<w14:ligatures>` asks for it. Measured on
//! Word's own PDF (`tools/layout-compare`, probe `kern`). So the lines of a
//! document that says neither break by the plain widths of its letters: the
//! readers put [`Typography::OF_SILENCE`] under its styles
//! ([`crate::word_defaults::complete_run_defaults`]). Text that no document
//! speaks for (a chart's labels, a tree made in code) has both.
//!
//! READ-ONLY, like [`crate::Lang`]: both elements ride the grab bag and are
//! saved as they were; this copy follows the cascade for layout. Latin text
//! only: what a complex script is read by is never switched off.

use serde::{Deserialize, Serialize};

/// What one level of the cascade says about kerning and ligatures.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct Typography {
    /// `<w:kern w:val>`: the smallest size, in half points, whose pairs are
    /// kerned. 0 says none is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kern_from_half_pt: Option<u16>,
    /// `<w14:ligatures>`: whether the standard ligatures form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ligatures: Option<bool>,
}

impl Typography {
    /// What a Word document means that says nothing of either.
    pub const OF_SILENCE: Self = Self {
        kern_from_half_pt: Some(0),
        ligatures: Some(false),
    };

    /// Nothing set (what serde skips, so older snapshots stay as they are).
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    /// `patch` laid over this level.
    pub fn merged_with(self, patch: Self) -> Self {
        Self {
            kern_from_half_pt: patch.kern_from_half_pt.or(self.kern_from_half_pt),
            ligatures: patch.ligatures.or(self.ligatures),
        }
    }

    /// Whether the pairs of text of `size_pt` are kerned.
    pub fn kerns(&self, size_pt: f32) -> bool {
        self.kern_from_half_pt
            .is_none_or(|from| from > 0 && size_pt * 2.0 >= f32::from(from))
    }

    /// Whether the standard ligatures form.
    pub fn joins(&self) -> bool {
        self.ligatures.unwrap_or(true)
    }

    /// The value of a `<w14:ligatures w14:val>`: the kinds it names, the
    /// standard ones first (`standardContextual`).
    pub fn ligatures_of(kinds: &str) -> bool {
        kinds == "all" || kinds.starts_with("standard")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_are_kerned_from_the_named_size_up() {
        let from = |half_pt| Typography {
            kern_from_half_pt: half_pt,
            ligatures: None,
        };
        assert!(from(None).kerns(8.0) && from(None).joins());
        assert!(!Typography::OF_SILENCE.kerns(36.0) && !Typography::OF_SILENCE.joins());
        assert!(from(Some(2)).kerns(11.0));
        assert!(!from(Some(28)).kerns(13.5));
        assert!(from(Some(28)).kerns(14.0));
        let over = from(Some(28)).merged_with(from(None));
        assert_eq!(over.kern_from_half_pt, Some(28));
        assert_eq!(over.merged_with(from(Some(0))).kern_from_half_pt, Some(0));
    }

    #[test]
    fn a_kind_of_ligature_is_named_by_its_value() {
        for (value, joins) in [
            ("standard", true),
            ("standardContextual", true),
            ("all", true),
            ("none", false),
            ("contextual", false),
            ("historicalDiscretional", false),
        ] {
            assert_eq!(Typography::ligatures_of(value), joins, "{value}");
        }
    }
}
