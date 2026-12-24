//! Issue #815 — setting and reading a paragraph's space before / after.
//!
//! The command stores what it is given as the paragraph's DIRECT
//! `<w:spacing>`, gap by gap (an untouched one keeps coming from where it
//! came from), an explicit zero included (issue #623: it holds the style's
//! gap off). An automatic gap (issue #818) that would still win over the
//! number is switched off beside it, as Word does.

use crate::{
    AlignTo, Alignment, BlockPath, DocumentTree, Indent, LineHeight, LogicalPos, ParaProperties,
    Paragraph, Spacing, StyleCascade, mutate_format_in_top, order_positions,
};

/// Issue #863 — what Word's paragraph boxes show of one paragraph, as it lays
/// out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParagraphMeasures {
    /// See [`DocumentTree::paragraph_gaps_at`].
    pub gaps: Spacing,
    /// The line spacing in 240ths of a single line; `None` for an exact or a
    /// least height.
    pub line: Option<i32>,
    pub indent: Indent,
    /// Issue #1200 — the side of the page its lines stand at.
    pub align: AlignTo,
    /// Issue #1200 — its indents from the left and the right margin: a side
    /// of the page is the start of one paragraph and the end of another.
    pub left: i32,
    pub right: i32,
}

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
        let changed = mutate_format_in_top(&mut blocks, &paths, |i, para| {
            let shown = self.gaps_of(cascade, &paths[i], para);
            if before.is_none_or(|v| v == shown.before_twips)
                && after.is_none_or(|v| v == shown.after_twips)
            {
                return;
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
        });
        changed.then(|| self.with_blocks(blocks))
    }

    /// The space before / after the paragraph at `path` as it lays out, in
    /// twips: its cascade, with its table cell's style layer (Word's "Table
    /// Grid" has none) and automatic gaps resolved. What its neighbours
    /// make of it (the larger gap wins, contextual spacing) is not counted:
    /// this is the number Word's Spacing boxes show.
    pub fn paragraph_gaps_at(&self, path: &BlockPath) -> Option<Spacing> {
        Some(self.gaps_of(self.style_cascade(), path, self.paragraph_at_path(path)?))
    }

    /// What the paragraph boxes show of the paragraphs at `paths`, each read
    /// once.
    pub fn paragraph_measures<'a>(
        &'a self,
        paths: &'a [BlockPath],
    ) -> impl Iterator<Item = ParagraphMeasures> + 'a {
        let cascade = self.style_cascade();
        paths.iter().filter_map(move |path| {
            let para = self.paragraph_at_path(path)?;
            let shown = self.shown_paragraph(cascade, path, para);
            let indent = para.shown_indent();
            let (left, right) = if shown.rtl {
                (indent.end_twips, indent.start_twips)
            } else {
                (indent.start_twips, indent.end_twips)
            };
            Some(ParagraphMeasures {
                gaps: (shown.props).gaps_twips(self.settings.no_html_auto_spacing),
                line: match shown.props.line_height {
                    None => Some(240),
                    Some(LineHeight::Auto { twips }) => Some(twips),
                    Some(LineHeight::Exact { .. } | LineHeight::AtLeast { .. }) => None,
                },
                indent,
                align: AlignTo::of(shown.props.alignment.unwrap_or(Alignment::Start), shown.rtl),
                left,
                right,
            })
        })
    }

    /// [`Self::paragraph_gaps_at`] for `para`, the paragraph at `path`.
    fn gaps_of(&self, cascade: StyleCascade<'_>, path: &BlockPath, para: &Paragraph) -> Spacing {
        (self.shown_paragraph(cascade, path, para).props)
            .gaps_twips(self.settings.no_html_auto_spacing)
    }
}

#[cfg(test)]
#[path = "paragraph_spacing_tests.rs"]
mod tests;
