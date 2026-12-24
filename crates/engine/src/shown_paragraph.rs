//! What a paragraph SHOWS: the one read behind the paragraph tools (the
//! alignment keys and buttons, the boxes of the ribbon, the paragraph dialog).

use std::borrow::Cow;

use crate::{ParaProperties, Paragraph, StyleCascade, TextDirection};

/// A paragraph as it lays out.
pub(crate) struct ShownParagraph<'a> {
    /// Its cascade, with its table style's layer (issue #356).
    pub props: Cow<'a, ParaProperties>,
    /// Right to left (issue #731: its own direction, else its style's, else
    /// its table style's, else left to right).
    pub rtl: bool,
}

impl<'a> ShownParagraph<'a> {
    /// `para` over the cascade of its place ([`crate::table_style::
    /// CellCascades`]).
    pub(crate) fn over(
        here: StyleCascade<'_>,
        style_defaults: &ParaProperties,
        para: &'a Paragraph,
    ) -> Self {
        let direction = (para.props.direction).or_else(|| here.direction(para.style_id.as_deref()));
        Self {
            props: (here.cell_props(para, style_defaults))
                .map_or(Cow::Borrowed(&para.props), Cow::Owned),
            rtl: direction == Some(TextDirection::Rtl),
        }
    }
}
