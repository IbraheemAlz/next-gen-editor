//! What a paragraph SHOWS: the one read behind the paragraph tools (the
//! alignment keys and buttons, the boxes of the ribbon, the paragraph dialog).

use std::borrow::Cow;

use crate::{
    BlockPath, ParaProperties, Paragraph, PathStep, StyleCascade, TableCellLayer, TextDirection,
};

/// A paragraph as it lays out.
pub(crate) struct ShownParagraph<'a> {
    /// Its cascade, with its table style's layer (issue #356).
    pub props: Cow<'a, ParaProperties>,
    /// Right to left (issue #731: its own direction, else its style's, else
    /// its table style's, else left to right).
    pub rtl: bool,
}

impl crate::DocumentTree {
    /// `para`, the paragraph at `path`, over `cascade` (this document's; a
    /// sweep builds one).
    pub(crate) fn shown_paragraph<'a>(
        &self,
        cascade: StyleCascade<'_>,
        path: &BlockPath,
        para: &'a Paragraph,
    ) -> ShownParagraph<'a> {
        let layer = self.cell_layer(path);
        let cascade = cascade.in_table_cell(layer.as_ref());
        let direction =
            (para.props.direction).or_else(|| cascade.direction(para.style_id.as_deref()));
        ShownParagraph {
            props: (cascade.cell_props(para, &self.style_defaults))
                .map_or(Cow::Borrowed(&para.props), Cow::Owned),
            rtl: direction == Some(TextDirection::Rtl),
        }
    }

    /// What the style of its table gives the paragraph at `path` (issue #356).
    pub(crate) fn cell_layer(&self, path: &BlockPath) -> Option<TableCellLayer> {
        let in_cell = (path.steps.iter()).any(|s| matches!(s, PathStep::Cell { .. }));
        (in_cell && !self.table_styles.is_empty())
            .then(|| self.table_layer_at(path))
            .flatten()
    }
}
