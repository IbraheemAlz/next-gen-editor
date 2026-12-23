//! Issue #815 — setting and reading a paragraph's space before / after.
//!
//! The command stores what it is given as the paragraph's DIRECT
//! `<w:spacing>`, gap by gap (an untouched one keeps coming from where it
//! came from), an explicit zero included (issue #623: it holds the style's
//! gap off). An automatic gap (issue #818) that would still win over the
//! number is switched off beside it, as Word does.

use crate::{
    BlockPath, DocumentTree, LogicalPos, ParaProperties, Paragraph, PathStep, Spacing,
    mutate_changed_paragraphs_in_top, order_positions,
};

/// Points to twips.
fn twips(pt: f32) -> i32 {
    (pt * 20.0).round() as i32
}

impl DocumentTree {
    /// Set the space before / after (points; `None` leaves that gap as it
    /// is) of every paragraph the range reaches. `None` when no paragraph
    /// changes: each already shows the asked gaps.
    pub fn try_set_paragraph_spacing(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        before_pt: Option<f32>,
        after_pt: Option<f32>,
    ) -> Option<Self> {
        let (start, end) = order_positions(start, end);
        let (before, after) = (before_pt.map(twips), after_pt.map(twips));
        let mut blocks = self.blocks.clone();
        let paths = self.range_paragraph_paths(&start, &end);
        let cascade = self.style_cascade();
        let changed = mutate_changed_paragraphs_in_top(&mut blocks, &paths, |i, para| {
            let shown = self.gaps_of(&paths[i], para);
            if before.is_none_or(|v| v == shown.before_twips)
                && after.is_none_or(|v| v == shown.after_twips)
            {
                return false;
            }
            let inherited = cascade.para(&self.style_defaults, para.style_id.as_deref());
            let direct = &mut para.direct_overrides;
            let off = |inherited: bool| inherited.then_some(false);
            if let Some(v) = before {
                direct.set_space_before(v);
                direct.auto_spacing.before = off(inherited.auto_spacing.before_on());
            }
            if let Some(v) = after {
                direct.set_space_after(v);
                direct.auto_spacing.after = off(inherited.auto_spacing.after_on());
            }
            let resolved = inherited.merged_with(ParaProperties {
                spacing: direct.spacing,
                spacing_zero: direct.spacing_zero,
                auto_spacing: direct.auto_spacing,
                ..Default::default()
            });
            para.props.spacing = resolved.spacing;
            para.props.spacing_zero = resolved.spacing_zero;
            para.props.auto_spacing = resolved.auto_spacing;
            true
        });
        changed.then(|| Self {
            blocks,
            ..self.clone()
        })
    }

    /// The space before / after the paragraph at `path` as it lays out, in
    /// twips: its cascade, with its table cell's style layer (Word's "Table
    /// Grid" has none) and automatic gaps resolved. What its neighbours
    /// make of it (the larger gap wins, contextual spacing) is not counted:
    /// this is the number Word's Spacing boxes show.
    pub fn paragraph_gaps_at(&self, path: &BlockPath) -> Option<Spacing> {
        Some(self.gaps_of(path, self.paragraph_at_path(path)?))
    }

    /// [`Self::paragraph_gaps_at`] for `para`, the paragraph at `path`.
    fn gaps_of(&self, path: &BlockPath, para: &Paragraph) -> Spacing {
        let fixed = self.settings.no_html_auto_spacing;
        let in_cell = path
            .steps
            .iter()
            .any(|s| matches!(s, PathStep::Cell { .. }));
        if in_cell
            && !self.table_styles.is_empty()
            && let Some(layer) = self.table_layer_at(path)
            && let Some(props) = self
                .style_cascade()
                .in_table_cell(Some(&layer))
                .cell_props(para, &self.style_defaults)
        {
            return props.gaps_twips(fixed);
        }
        para.props.gaps_twips(fixed)
    }
}

#[cfg(test)]
#[path = "paragraph_spacing_tests.rs"]
mod tests;
