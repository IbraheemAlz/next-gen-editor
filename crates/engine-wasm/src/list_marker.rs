//! The number (or bullet) of a list item as the layout takes it (issues #885 /
//! #886 / #916): what a reader sees of it, in its look, with what its level
//! puts behind it. Every [`ParagraphConfig`] of a paragraph (body, cells,
//! notes, text boxes, bands, the IME previews) takes it from here, and the
//! layout key hashes the same answers. The rules themselves are the model's
//! (`engine::list_look`), where it stands is the layout's (`layout::marker`).

use super::*;

impl<'a> StyleContext<'a> {
    /// The list level `para` is an item of.
    pub(crate) fn list_level(
        &self,
        para: &engine::Paragraph,
    ) -> Option<&'a engine::numbering::LvlDef> {
        self.lists?.level_of(para)
    }

    /// Issue #886 — how the number in front of `para` looks, over the run
    /// baseline of the paragraph ([`StyleContext::run_base`]).
    pub(crate) fn marker_look(
        &self,
        para: &engine::Paragraph,
        run_base: &engine::SpanStyle,
    ) -> engine::SpanStyle {
        self.cascade
            .marker_style(run_base, para, self.list_level(para))
    }
}

/// What the layout gets of the number of `para`. `None` in front of a
/// paragraph of no list, and for a number that is hidden (issue #916).
///
/// Its look is the paragraph mark's, so in a right-to-left item, whose mark
/// says `<w:rtl/>` (issue #852), its digits take the size, weight and face of
/// the Arabic letters beside them. It stands on the paragraph's shading:
/// without a colour of its own it takes the one that shows there (#1019).
pub(crate) fn list_marker(
    para: &engine::Paragraph,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
) -> Option<layout::ListMarker> {
    let text = sctx.hidden.marker(para)?.to_string();
    let run_base = sctx.run_base(para.style_id.as_deref());
    let look = sctx.marker_look(para, &run_base);
    let ground = sctx.on(para.props.shading);
    let end = text.len() as u32;
    let (span, base_px) = materialize_span(&text, &look, 0, end, ground, cfg.px_size, scale);
    let mut spans = Vec::new();
    push_caps_spans(&text, &look, &span, base_px, &mut spans);
    let level = sctx.list_level(para);
    Some(layout::ListMarker {
        text,
        spans,
        suffix: level.map(|l| l.suffix).unwrap_or_default(),
        align: level.map(|l| l.align).unwrap_or_default(),
    })
}

#[cfg(test)]
#[path = "list_marker_tests.rs"]
mod tests;
